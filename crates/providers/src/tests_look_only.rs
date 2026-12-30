//! The page as the joined window runs it: reads work, every change is refused,
//! and the person sees that nothing was saved.

use std::sync::{Arc, Mutex};

use aurora_host::{async_trait, FakeHost, Host, Value};
use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, Entity, SharedString, TestAppContext, VisualTestContext};
use serde_json::json;

use crate::ProvidersPage;

const REFUSED: &str = "Changes are switched off in this window.";

const READS: &[&str] = &[
    "provider_catalog_get_presets",
    "get_app_settings",
    "has_providers",
    "get_all_providers",
    "get_provider",
    "list_provider_models",
    "list_provider_models_for",
    "client_prefs_get",
    "cursor_models_list",
    "models_dev_catalog",
    "deepseek_balance_get",
];

/// Refuses whatever is not a read, and keeps the names of what it refused.
struct LookOnly {
    engine: Arc<FakeHost>,
    refused: Mutex<Vec<String>>,
}

#[async_trait]
impl Host for LookOnly {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        if READS.contains(&command) {
            return self.engine.call(command, args).await;
        }
        self.refused.lock().unwrap().push(command.to_string());
        Err(REFUSED.into())
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.engine.events(name)
    }
}

fn page(
    cx: &mut TestAppContext,
) -> (
    Entity<ProvidersPage>,
    Arc<LookOnly>,
    Arc<Models>,
    &mut VisualTestContext,
) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (engine, _) = sample::host(Db {
        providers: vec![
            sample::provider("deepseek", "DeepSeek", "made-up-key", false),
            sample::provider("mine", "My gateway", "made-up-key", true),
            sample::provider("modal", "Modal", "wk-made.ws-up", false),
        ],
        models: vec![
            sample::model("mine", "made-up-model", 0),
            sample::model("modal", "maya--ep-made-up.us-west.modal.direct", 0),
        ],
        ..Db::default()
    });
    // A list with prices for the blank row, which an open page would fill in.
    engine.answer(
        "models_dev_catalog",
        json!({"x": {"id": "x", "name": "X", "models": {"m": {"id": "made-up-model",
            "name": "M", "limit": {"context": 100000, "output": 1000},
            "cost": {"input": 1.0, "output": 2.0}}}}}),
    );
    engine.answer("deepseek_balance_get", json!({"balances": []}));
    let host = Arc::new(LookOnly {
        engine,
        refused: Mutex::default(),
    });
    let models = Models::new(host.clone() as Arc<dyn Host>);
    let shared = models.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| {
            let mut page = ProvidersPage::new(shared, window, cx);
            page.set_accounts_off(cx);
            page.set_look_only(REFUSED, cx);
            page
        });
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    (made.unwrap(), host, models, cx)
}

#[gpui_kit::test]
fn opening_the_page_changes_nothing_by_itself(cx: &mut TestAppContext) {
    let (page, host, _, cx) = page(cx);
    cx.update(|window, cx| page.update(cx, |page, cx| page.open("mine", window, cx)));
    cx.run_until_parked();
    assert_eq!(*host.refused.lock().unwrap(), Vec::<String>::new());
    cx.update(|_, cx| assert_eq!(page.read(cx).error_shown(), None));
}

/// The joined window once it may save: rows change, no account is read.
#[gpui_kit::test]
fn with_accounts_off_a_row_saves_and_no_account_is_read(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (engine, _) = sample::host(Db {
        providers: vec![sample::provider("deepseek", "DeepSeek", "made-up-key", false)],
        ..Db::default()
    });
    engine.answer("deepseek_balance_get", json!({"balances": []}));
    let models = Models::new(engine.clone() as Arc<dyn Host>);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| {
            let mut page = ProvidersPage::new(models.clone(), window, cx);
            page.set_accounts_off(cx);
            page
        });
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    let page = made.unwrap();
    cx.update(|window, cx| page.update(cx, |page, cx| page.open("deepseek", window, cx)));
    cx.run_until_parked();
    cx.update(|_, cx| page.update(cx, |page, cx| page.set_enabled("deepseek".into(), true, cx)));
    cx.run_until_parked();
    let calls = engine.calls();
    assert!(!calls.iter().any(|c| c.command == "deepseek_balance_get"));
    assert!(calls.iter().any(|c| c.command == "save_provider"));
    assert!(models.read(|s| s.provider("deepseek").is_some_and(|p| p.enabled)));
}

#[gpui_kit::test]
fn a_change_is_refused_in_words_and_nothing_moves(cx: &mut TestAppContext) {
    let (page, host, models, cx) = page(cx);
    cx.update(|_, cx| {
        page.update(cx, |page, cx| page.set_enabled("mine".into(), false, cx));
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(page.read(cx).error_shown(), Some(REFUSED.to_string())));
    assert!(models.read(|s| s.provider("mine").unwrap().enabled));
    assert!(host
        .refused
        .lock()
        .unwrap()
        .contains(&"save_provider".to_string()));
}

#[gpui_kit::test]
fn typed_text_goes_back_to_what_is_saved(cx: &mut TestAppContext) {
    let (page, _, models, cx) = page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.open("mine", window, cx);
            page.show_tab("connection", cx);
        })
    });
    cx.run_until_parked();
    let tab = cx.update(|_, cx| page.read(cx).connection_tab().expect("fields"));
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.type_name("Renamed", window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert_eq!(tab.read(cx).shown_error(), Some(REFUSED.to_string()));
        assert_eq!(tab.read(cx).shown_name(cx), "My gateway");
    });
    assert_eq!(
        models.read(|s| s.provider("mine").unwrap().name.clone()),
        "My gateway"
    );
}

#[gpui_kit::test]
fn a_look_only_window_reads_no_account(cx: &mut TestAppContext) {
    let (page, host, _, cx) = page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.open("deepseek", window, cx);
            page.show_tab("connection", cx);
        })
    });
    cx.run_until_parked();
    let calls = host.engine.calls();
    assert!(!calls.iter().any(|c| c.command == "deepseek_balance_get"));
    assert!(host.refused.lock().unwrap().is_empty());
}

fn signed_in_page(
    cx: &mut TestAppContext,
) -> (Entity<ProvidersPage>, Arc<FakeHost>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let mut claude = sample::provider("claude-code", "Claude Code", "", false);
    claude["providerType"] = json!("claude-code");
    claude["requiresApiKey"] = json!(false);
    let (engine, _) = sample::host(Db {
        providers: vec![claude],
        ..Db::default()
    });
    engine
        .answer("claude_code_auth_status", json!({"signedIn": true, "canInfer": true, "email": "a@example.test"}))
        .answer("claude_code_usage_get", json!({"plan": "max", "fiveHour": {"usedPercent": 10}, "fetchedAtMs": 0}))
        .answer("claude_code_accounts_list", json!([
            {"id": "one", "source": "signIn", "isMain": true, "status": {"email": "a@example.test"}},
            {"id": "two", "source": "signIn", "isMain": false, "status": {"email": "b@example.test"}}
        ]))
        .answer("claude_code_account_set_main", json!(null));
    let models = Models::new(engine.clone() as Arc<dyn Host>);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| ProvidersPage::new(models.clone(), window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    (made.unwrap(), engine, cx)
}

/// Today's Aurora is open, so nothing can be saved: the card still shows the
/// account ("why cards cant show", Alvan, 2026-12-29).
#[gpui_kit::test]
fn an_account_shows_while_the_rows_can_only_be_read(cx: &mut TestAppContext) {
    let (page, engine, cx) = signed_in_page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.set_look_only(REFUSED, cx);
            page.open("claude-code", window, cx);
            page.show_tab("connection", cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    let calls = engine.calls();
    for read in ["claude_code_auth_status", "claude_code_accounts_list", "claude_code_usage_get"] {
        assert!(calls.iter().any(|c| c.command == read), "{read}");
    }
    cx.update(|window, _| {
        assert!(gpui_kit::test::TestWindowExt::try_find(window, "accounts-fold").is_some());
    });
}

#[gpui_kit::test]
fn a_signed_in_card_reads_and_switches_the_account(cx: &mut TestAppContext) {
    let (page, engine, cx) = signed_in_page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.open("claude-code", window, cx);
            page.show_tab("connection", cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "accounts-fold", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        gpui_kit::test::TestWindowExt::click(window, ("use", 1usize), cx)
    });
    cx.run_until_parked();
    let calls = engine.calls();
    let set = calls
        .iter()
        .find(|c| c.command == "claude_code_account_set_main")
        .expect("switched");
    assert_eq!(set.args, json!({"id": "two"}));
}

#[gpui_kit::test]
fn model_lists_and_picture_pages_offer_no_change(cx: &mut TestAppContext) {
    let (page, host, models, cx) = page(cx);
    let on_screen =
        |page: &Entity<ProvidersPage>, opened: &str, id: &str, cx: &mut VisualTestContext| {
            cx.update(|window, cx| page.update(cx, |page, cx| page.open(opened, window, cx)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                gpui_kit::test::TestWindowExt::render_frame(window, cx);
                gpui_kit::test::TestWindowExt::try_find(window, SharedString::from(id.to_string()))
                    .is_some()
            })
        };
    let controls = [
        ("modal", "edit-modal::maya--ep-made-up.us-west.modal.direct"),
        ("img-openai", "image-enable"),
        ("img-openai", "image-test"),
        ("img-openai", "image-find"),
    ];
    for (opened, id) in controls {
        assert!(
            !on_screen(&page, opened, id, cx),
            "{opened} still offers {id}"
        );
    }
    assert_eq!(*host.refused.lock().unwrap(), Vec::<String>::new());

    // The same ids are there where changes are allowed, so the check means something.
    let mut made = None;
    let (_, open) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| ProvidersPage::new(models, window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    let free = made.unwrap();
    open.run_until_parked();
    for (opened, id) in controls {
        assert!(
            on_screen(&free, opened, id, open),
            "{opened} should offer {id}"
        );
    }
}

#[gpui_kit::test]
fn a_look_only_window_does_not_read_the_verda_accounts(cx: &mut TestAppContext) {
    let (page, host, _, cx) = page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.open("verda", window, cx);
            page.show_tab("connection", cx);
        })
    });
    cx.run_until_parked();
    let calls = host.engine.calls();
    assert!(!calls.iter().any(|c| c.command.starts_with("verda_")));
    assert!(host.refused.lock().unwrap().is_empty());
}

#[gpui_kit::test]
fn a_look_only_window_offers_no_model_test(cx: &mut TestAppContext) {
    let (page, host, _, cx) = page(cx);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.open("mine", window, cx);
            page.show_tab("models", cx);
        })
    });
    cx.run_until_parked();
    let calls = host.engine.calls();
    assert!(!calls.iter().any(|c| c.command == "provider_test_pick"));
}

/// Worker 3's test command, against a made-up engine: one request per click,
/// and none by opening the page.
#[gpui_kit::test]
fn a_model_test_asks_the_engine_once_per_click(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (engine, _) = sample::host(Db {
        providers: vec![sample::provider("mine", "My gateway", "made-up-key", true)],
        models: vec![sample::model("mine", "made-up-model", 0)],
        ..Db::default()
    });
    engine
        .answer("provider_test_pick", json!({"ok": true, "wireShape": "chat", "url": "http://made.up/v1", "snippet": "hello", "latencyMs": 12, "inputTokens": 3, "outputTokens": 2}));
    let models = Models::new(engine.clone() as Arc<dyn Host>);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| ProvidersPage::new(models.clone(), window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.simulate_resize(gpui_kit::size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let page = made.unwrap();
    let called = |name: &str| engine.calls().iter().filter(|c| c.command == name).count();
    cx.update(|window, cx| page.update(cx, |p, cx| p.open("mine", window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    assert_eq!(called("provider_test_pick"), 0, "opening the page tests nothing");
    let button = engine_row_button(cx);
    cx.simulate_click(button, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(called("provider_test_pick"), 1);
    assert!(cx.debug_bounds("test-result").is_some());
    let asked = engine.calls().into_iter().find(|c| c.command == "provider_test_pick").unwrap();
    assert_eq!(asked.args, json!({"selection": "mine:made-up-model"}));
    // With an answer showing, the next click only puts it away.
    cx.simulate_click(button, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(called("provider_test_pick"), 1);
    assert!(cx.debug_bounds("test-result").is_none());
}

fn engine_row_button(cx: &mut VisualTestContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    cx.debug_bounds("model-test").expect("the row's test button").center()
}

#[test]
fn a_test_report_reads_line_by_line() {
    let said = crate::models_tab::test_lines(&json!({"ok": false, "wireShape": "chat", "url": "u", "latencyMs": 40, "error": "HTTP 401"}));
    assert_eq!(said, ["chat · u", "Failed after 40 ms: HTTP 401"]);
}

#[gpui_kit::test]
fn cursors_saved_list_shows_to_read_and_a_local_row_needs_no_key(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let mut cursor = sample::provider("cursor", "Cursor", "", false);
    cursor["requiresApiKey"] = json!(false);
    let mut local = sample::provider("lmstudio", "LM Studio", "", false);
    local["requiresApiKey"] = json!(false);
    let (engine, _) = sample::host(Db {
        providers: vec![cursor, local],
        models: vec![sample::model("lmstudio", "made-up-local", 0)],
        ..Db::default()
    });
    let model = |id: &str, name: &str, on: bool| {
        json!({"model": {"modelId": id, "displayName": name, "enabled": on}})
    };
    engine.answer(
        "cursor_models_list",
        json!({"models": [model("made-up-1", "Made-up One", true), model("made-up-2", "Made-up Two", false)]}),
    );
    let host = Arc::new(LookOnly {
        engine,
        refused: Mutex::default(),
    });
    let models = Models::new(host.clone() as Arc<dyn Host>);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| {
            let mut page = ProvidersPage::new(models.clone(), window, cx);
            page.set_accounts_off(cx);
            page.set_look_only(REFUSED, cx);
            page
        });
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    let page = made.unwrap();
    cx.run_until_parked();
    // A local row is ready without a key.
    assert!(models.read(|s| s.provider("lmstudio").is_some_and(|p| p.is_ready())));
    let open = |id: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| page.update(cx, |page, cx| page.open(id, window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    };
    let on_screen = |id: &str, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            gpui_kit::test::TestWindowExt::try_find(window, SharedString::from(id.to_string())).is_some()
        })
    };
    open("cursor", cx);
    // The list is read from what is saved, and offers nothing to press.
    assert!(host.engine.calls().iter().any(|c| c.command == "cursor_models_list"));
    for control in ["cursor-made-up-1", "cursor-reload", "window-made-up-1"] {
        assert!(!on_screen(control, cx), "{control}");
    }
    open("lmstudio", cx);
    cx.update(|_, cx| assert_eq!(page.read(cx).error_shown(), None));
    assert!(!host.engine.calls().iter().any(|c| c.command.ends_with("_auth_status")));
    assert!(host.refused.lock().unwrap().is_empty(), "{:?}", host.refused.lock().unwrap());
}
