//! The store against a fake engine that keeps what is written.

use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use serde_json::{json, Value};

use crate::sample::{self, block_on, Db};
use crate::{Change, Model, Models, NotReady, Provider};

fn store() -> (Arc<Models>, Arc<FakeHost>, Arc<Mutex<Db>>) {
    let mut db = Db {
        providers: vec![
            sample::provider("deepseek", "DeepSeek", "made-up-key", false),
            sample::provider("mine", "Mine", "made-up-key", true),
            sample::provider("atlascloud", "Atlas Cloud", "", false),
        ],
        models: vec![sample::model("deepseek", "a", 0), sample::model("mine", "b", 0)],
        ..Db::default()
    };
    db.settings.insert("selectedModel".into(), json!("deepseek:a"));
    let (host, db) = sample::host(db);
    let models = Models::new(host.clone());
    block_on(models.load()).expect("load");
    (models, host, db)
}

fn commands(host: &FakeHost) -> Vec<String> {
    host.calls().into_iter().map(|c| c.command).collect()
}

const WRITES: [&str; 9] = [
    "save_provider",
    "save_all_providers",
    "delete_provider",
    "upsert_provider_model",
    "delete_provider_model",
    "replace_provider_models",
    "save_app_settings_entries",
    "client_prefs_save",
    "thread_set_model",
];

fn writes(host: &FakeHost) -> Vec<String> {
    commands(host).into_iter().filter(|c| WRITES.contains(&c.as_str())).collect()
}

fn refuses(host: &FakeHost, command: &str) {
    host.answer_with(command, |_| Err("Close the other Aurora to change settings here.".to_string()));
}

/// A change made of two writes leaves nothing behind when the second is refused.
#[test]
fn a_second_write_that_fails_takes_the_first_one_back() {
    // Removing a shipped provider: the list is marked first, then it is deleted.
    let (models, host, db) = store();
    refuses(&host, "delete_provider");
    let error = block_on(models.remove_provider("deepseek")).expect_err("refused");
    assert!(error.starts_with("Nothing was changed:"), "{error}");
    let removed = db.lock().expect("db").settings.get("removedProviderIds").cloned();
    assert_eq!(removed, Some(json!([])));

    // Deleting a shipped model: the row goes first, then it is marked.
    let (models, host, db) = store();
    refuses(&host, "save_app_settings_entries");
    let error = block_on(models.delete_model("deepseek::a")).expect_err("refused");
    assert!(error.starts_with("Nothing was changed:"), "{error}");
    assert_eq!(db.lock().expect("db").models.len(), 2, "the row is back");

    // A new provider of one's own: the provider, then its first model.
    let (models, host, db) = store();
    refuses(&host, "upsert_provider_model");
    let mut row: Provider = serde_json::from_value(sample::provider("x", "New", "k", true)).expect("row");
    row.model = "first".into();
    let error = block_on(models.add_custom_provider(row)).expect_err("refused");
    assert!(error.starts_with("Nothing was changed:"), "{error}");
    assert_eq!(db.lock().expect("db").providers.len(), 3);
}

#[test]
fn loading_a_filled_database_writes_nothing() {
    let (models, host, db) = store();
    assert_eq!(writes(&host), Vec::<String>::new());
    assert_eq!(db.lock().unwrap().providers.len(), 3);
    models.read(|s| {
        assert!(s.loaded);
        assert_eq!(s.selected_model, "deepseek:a");
        // Shipped rows never saved are listed, the retired one is not.
        assert!(s.provider("verda").is_some());
        assert!(s.provider("atlascloud").is_none());
        assert!(s.models.iter().any(|m| m.id == "verda::kimi-k3-1-pro"));
    });
}

#[test]
fn an_empty_database_is_seeded() {
    let (host, db) = sample::host(Db::default());
    let models = Models::new(host.clone());
    block_on(models.load()).expect("load");
    let db = db.lock().unwrap();
    assert!(db.providers.iter().any(|p| p["id"] == "verda"));
    assert!(db.models.iter().any(|m| m["id"] == "verda::kimi-k3-1-pro"));
    assert_eq!(db.settings["seededImageProviderIds"], json!(["img-apikl"]));
}

/// The native window's message box may not write providers. On a new data
/// folder that must not empty its list or put a refusal on screen.
#[test]
fn a_refused_first_seeding_still_loads_the_list() {
    let (host, _) = sample::host(Db::default());
    refuses(&host, "save_provider");
    let models = Models::new(host.clone());
    block_on(models.load()).expect("the list still loads");
    models.read(|s| {
        assert!(s.loaded && s.provider("verda").is_some());
        assert!(s.warnings.iter().any(|w| w.contains("were not saved")), "{:?}", s.warnings);
    });
}

#[test]
fn a_failed_read_is_an_error_and_writes_nothing() {
    for command in ["provider_catalog_get_presets", "get_app_settings", "has_providers", "get_all_providers", "list_provider_models"] {
        let (host, _) = sample::host(Db {
            providers: vec![sample::provider("mine", "Mine", "made-up-key", true)],
            ..Db::default()
        });
        host.fail(command, "database is locked");
        let models = Models::new(host.clone());
        assert_eq!(block_on(models.load()), Err("database is locked".to_string()), "{command}");
        assert_eq!(writes(&host), Vec::<String>::new(), "{command}");
        models.read(|s| assert!(!s.loaded));
    }
}

#[test]
fn an_edit_of_a_shipped_row_does_not_write_back_a_wire_changed_elsewhere() {
    let (models, _, db) = store();
    db.lock().unwrap().providers.iter_mut().find(|p| p["id"] == "deepseek").unwrap()["providerType"] =
        json!("deepseek-messages");
    block_on(models.edit_provider("deepseek", |p| p.enabled = false)).unwrap();
    let db = db.lock().unwrap();
    let row = db.providers.iter().find(|p| p["id"] == "deepseek").unwrap();
    assert_eq!(row["providerType"], "deepseek-messages");
}

#[test]
fn an_edit_keeps_what_the_other_window_changed_meanwhile() {
    let (models, _, db) = store();
    // Today's window renames the key while this one has the old row.
    db.lock().unwrap().providers.iter_mut().find(|p| p["id"] == "mine").unwrap()["apiKey"] = json!("newer");
    block_on(models.edit_provider("mine", |p| p.nickname = Some("  Short ".into()))).unwrap();
    let db = db.lock().unwrap();
    let row = db.providers.iter().find(|p| p["id"] == "mine").unwrap();
    assert_eq!(row["apiKey"], "newer");
    assert_eq!(row["nickname"], "Short");
}

#[test]
fn only_the_changed_setting_is_written() {
    let (models, host, db) = store();
    db.lock().unwrap().settings.insert("chatModelShortlist".into(), json!(["mine:b"]));
    let before = host.calls().len();
    block_on(models.toggle_shortlist("deepseek:a")).unwrap();
    let calls = &host.calls()[before..];
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].args, json!({"entries": [["chatModelShortlist", ["mine:b", "deepseek:a"]]]}));
}

#[test]
fn deleting_a_shipped_model_keeps_it_deleted_and_moves_the_pick() {
    let (models, _, db) = store();
    let changes = models.subscribe();
    block_on(models.delete_model("deepseek::a")).unwrap();
    assert_eq!(changes.try_recv(), Ok(Change::Models));
    assert_eq!(db.lock().unwrap().settings["removedPresetModelIds"], json!(["deepseek::a"]));
    models.read(|s| assert_ne!(s.selected_model, "deepseek:a"));
}

#[test]
fn nothing_chosen_is_not_replaced_by_a_shipped_model() {
    let db = Db {
        providers: vec![sample::provider("mine", "Mine", "made-up-key", true)],
        models: vec![sample::model("mine", "b", 0)],
        ..Db::default()
    };
    let (host, _) = sample::host(db);
    let models = Models::new(host);
    block_on(models.load()).expect("load");
    models.read(|s| {
        assert_eq!(s.selected_model, "");
        assert_eq!(s.chat_model(None, false), "");
        assert_eq!(s.send_problem(""), Some("Choose a model before sending."));
    });
}

#[test]
fn only_a_listed_model_of_a_ready_provider_may_be_sent() {
    let mut off = sample::provider("off", "Off", "made-up-key", true);
    off["enabled"] = json!(false);
    let db = Db {
        providers: vec![
            sample::provider("mine", "Mine", "made-up-key", true),
            sample::provider("bare", "Bare", "", true),
            off,
        ],
        models: vec![
            sample::model("mine", "b", 0),
            sample::model("bare", "b", 0),
            sample::model("off", "b", 0),
        ],
        ..Db::default()
    };
    let (host, _) = sample::host(db);
    let models = Models::new(host);
    block_on(models.load()).expect("load");
    models.read(|s| {
        assert_eq!(s.send_problem("mine:b"), None);
        assert_eq!(s.send_problem("bare:b"), Some("This model's provider has no key."));
        assert_eq!(s.send_problem("off:b"), Some("This model's provider is switched off."));
        for pick in ["mine:gone", "nobody:b"] {
            assert!(s.send_problem(pick).is_some(), "{pick}");
        }
        assert!(s.send_problem("Select model").is_some());
    });
}

#[test]
fn a_pick_for_a_chat_not_written_yet_is_held() {
    let (models, host, _) = store();
    host.fail("thread_set_model", "io error: conversation new does not exist");
    block_on(models.set_chat_model("new", "mine:b")).expect("held, not an error");
    assert_eq!(models.draft_model("new").as_deref(), Some("mine:b"));
    assert_eq!(models.draft_model("other"), None);
    block_on(models.load()).expect("reload");
    assert_eq!(models.draft_model("new").as_deref(), Some("mine:b"));
}

#[test]
fn removing_a_shipped_provider_is_remembered() {
    let (models, _, db) = store();
    block_on(models.remove_provider("deepseek")).unwrap();
    assert_eq!(db.lock().unwrap().settings["removedProviderIds"], json!(["deepseek"]));
    block_on(models.load()).unwrap();
    models.read(|s| assert!(s.provider("deepseek").is_none()));
}

#[test]
fn a_failed_write_is_reported_and_changes_nothing() {
    let (models, host, _) = store();
    host.fail("save_provider", "disk is full");
    let error = block_on(models.edit_provider("mine", |p| p.enabled = false));
    assert_eq!(error, Err("disk is full".to_string()));
    models.read(|s| assert!(s.provider("mine").unwrap().enabled));
}

#[test]
fn use_is_recorded_on_top_of_the_stored_count() {
    let (models, host, db) = store();
    db.lock().unwrap().prefs.insert("agw:model-recent".into(), Value::String(r#"{"mine:b": 5}"#.into()));
    block_on(models.record_use("deepseek:a", 1_000)).unwrap();
    models.read(|s| assert_eq!(s.usage.len(), 2));
    assert!(commands(&host).contains(&"client_prefs_save".to_string()));
}

/// The lead's report: a shipped `openai` row in the sample listed nothing.
#[test]
fn every_saved_openai_row_keeps_its_models() {
    let typed = |id: &str, kind: &str, custom: bool| {
        let mut row = sample::provider(id, id, "made-up-key", custom);
        row["providerType"] = json!(kind);
        row
    };
    let (host, _) = sample::host(Db {
        providers: vec![
            // As a real database holds it, and in its older wire type.
            typed("openai-responses", "openai-responses", false),
            typed("mine-chat", "openai", true),
            typed("mine-api", "openai-api", true),
            typed("mine-responses", "openai-responses", true),
            // Sample data only: the engine has no shipped `openai` row.
            typed("openai", "openai", false),
        ],
        models: ["openai-responses", "mine-chat", "mine-api", "mine-responses", "openai"]
            .iter()
            .map(|id| sample::model(id, "saved-model", 0))
            .collect(),
        ..Db::default()
    });
    let models = Models::new(host);
    block_on(models.load()).unwrap();
    models.read(|s| {
        let rows = s.picker_models(false);
        for id in ["openai-responses", "mine-chat", "mine-api", "mine-responses", "openai"] {
            assert!(rows.iter().any(|r| r.provider_id == id && r.model_key == "saved-model"), "{id}");
        }
        assert_eq!(s.provider("openai-responses").unwrap().provider_type.as_deref(), Some("openai-api"));
    });
}

/// Today's picker offers a provider that needs no key, signed in or not, and
/// leaves out one that is off or has no key.
#[test]
fn a_provider_that_is_not_ready_is_left_out_and_says_why() {
    let mut off = sample::provider("off", "Off", "made-up-key", true);
    off["enabled"] = json!(false);
    let (host, _) = sample::host(Db {
        providers: vec![off, sample::provider("nokey", "No key", "", true)],
        models: vec![sample::model("off", "a", 0), sample::model("nokey", "b", 0)],
        ..Db::default()
    });
    let models = Models::new(host);
    block_on(models.load()).unwrap();
    models.read(|s| {
        let rows = s.picker_models(false);
        assert!(!rows.iter().any(|r| r.provider_id == "off" || r.provider_id == "nokey"));
        assert!(rows.iter().any(|r| r.provider_id == "claude-code"));
        assert_eq!(s.why_not_ready("off:a"), Some(NotReady::Disabled));
        assert_eq!(s.why_not_ready("nokey:b"), Some(NotReady::NoKey));
        assert_eq!(s.why_not_ready("gone:x"), Some(NotReady::NoProvider));
        assert_eq!(s.why_not_ready("claude-code:claude-sonnet-5"), None);
    });
}

/// The row with every field but `keep` set to null, as the engine writes a
/// value it does not have.
fn all_null(row: Value, keep: &[&str]) -> Value {
    let mut row = row;
    for (name, value) in row.as_object_mut().expect("a row").iter_mut() {
        if !keep.contains(&name.as_str()) {
            *value = Value::Null;
        }
    }
    row
}

#[test]
fn a_null_in_every_optional_field_reads_as_not_there() {
    let preset = json!({
        "id": "nulls", "name": null, "nickname": null, "baseUrl": null, "model": "m",
        "contextWindow": null, "maxOutputTokens": null, "supportsThinking": null,
        "supportsToolStream": null, "supportsVision": null, "customModels": [null, "m"],
        "modelAliases": {"m": null}, "providerType": null, "defaultTemperature": null,
        "defaultMaxTokens": null, "requiresApiKey": null,
        "modelPricing": {"m": {"cacheHitPerMtok": null, "cacheMissPerMtok": 1.0, "outputPerMtok": null, "cacheWritePerMtok": null}},
        "modelContextWindows": {"m": null}, "modelReasoning": {"m": null}, "modelVision": {"m": null},
        "customHeaders": null
    });
    let custom = serde_json::to_value(Provider { is_custom: true, ..Provider::default() }).unwrap();
    let mut custom = all_null(custom, &["isCustom"]);
    custom["id"] = json!("mine");
    let mut model = all_null(serde_json::to_value(Model::default()).unwrap(), &[]);
    model["id"] = json!("mine::x");
    model["providerId"] = json!("mine");
    model["modelKey"] = json!("x");

    let (host, _) = sample::host(Db { providers: vec![custom], models: vec![model], ..Db::default() });
    host.answer("provider_catalog_get_presets", json!([preset]))
        .answer("cursor_models_list", json!({"models": null}))
        .answer("client_prefs_get", json!({"values": null}));
    let models = Models::new(host.clone() as Arc<dyn aurora_host::Host>);
    block_on(models.load()).expect("load");
    models.read(|s| {
        assert_eq!(s.warnings, Vec::<String>::new());
        assert!(s.provider("mine").is_some() && s.provider("nulls").is_some());
        assert_eq!(s.models_of("mine").len(), 1);
        let shipped = s.models_of("nulls");
        assert_eq!(shipped.len(), 1);
        assert_eq!(shipped[0].price_cache_miss_per_mtok, Some(1.0));
        assert_eq!(shipped[0].price_output_per_mtok, None);
    });
}

#[test]
fn nulls_inside_a_persons_own_parameters_are_kept() {
    let row = crate::rows::without_nulls(json!({"name": null, "customParams": {"stop": null}, "extraBody": {"a": null}}));
    assert_eq!(row, json!({"customParams": {"stop": null}, "extraBody": {"a": null}}));
}

#[test]
fn one_unreadable_row_is_named_and_the_rest_are_listed_and_left_alone() {
    let mut bad = sample::provider("deepseek", "DeepSeek", "made-up-secret", false);
    bad["contextWindow"] = json!("made-up-secret");
    let mut bad_model = sample::model("mine", "broken", 1);
    bad_model["sortOrder"] = json!("first");
    let (host, db) = sample::host(Db {
        providers: vec![bad, sample::provider("mine", "Mine", "made-up-key", true)],
        models: vec![sample::model("mine", "good", 0), bad_model],
        ..Db::default()
    });
    let models = Models::new(host.clone() as Arc<dyn aurora_host::Host>);
    block_on(models.load()).expect("load");
    models.read(|s| {
        // Not listed from its preset either, which would look unsaved.
        assert!(s.provider("deepseek").is_none() && s.provider("mine").is_some());
        assert_eq!(s.models_of("mine").iter().map(|m| m.model_key.as_str()).collect::<Vec<_>>(), ["good"]);
        assert_eq!(s.unreadable, ["deepseek", "mine::broken"]);
        assert!(s.warnings[0].contains("`contextWindow`"), "{}", s.warnings[0]);
        assert!(!s.warnings.join(" ").contains("made-up-secret"));
    });
    let before = db.lock().unwrap().models.len();
    assert!(block_on(models.replace_models("mine", Vec::new(), &Default::default())).is_err());
    assert_eq!(db.lock().unwrap().models.len(), before);
}
