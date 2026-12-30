use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open, open_on};
use crate::PageId;

const PAGE: PageId = PageId::Preferences;
const THEME: &str = "aurora-agent-window-theme";

#[gpui_kit::test]
fn opening_reads_and_writes_nothing(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    for tab in ["general", "composer", "chat", "notifications"] {
        f.show(PAGE, tab);
    }
    for command in [
        "get_app_settings",
        "client_prefs_get",
        "lights_feature_get",
        "get_all_providers",
        "list_provider_models",
    ] {
        assert!(!f.calls(command).is_empty(), "{command} was not read");
    }
    assert_eq!(f.writes(), Vec::<String>::new());
}

#[gpui_kit::test]
fn an_app_switch_writes_only_its_own_key(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("fontSize".into(), json!(19));
    let mut f = open(db, None, cx);
    f.show(PAGE, "chat");
    f.click("chapters");
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [json!({ "entries": [["transcriptChapters", true]] })]
    );
}

#[gpui_kit::test]
fn a_theme_preference_keeps_the_others_and_the_version(cx: &mut TestAppContext) {
    let mut db = database();
    db.prefs.insert(
        THEME.into(),
        json!(json!({ "state": { "activeThemeId": "codex-dark", "contrast": 61 }, "version": 3 }).to_string()),
    );
    let mut f = open(db, None, cx);
    f.show(PAGE, "chat");
    f.click("spine");
    assert_eq!(
        f.blob(THEME),
        json!({
            "state": { "activeThemeId": "codex-dark", "contrast": 61, "transcriptSpine": true },
            "version": 3,
        })
    );
    assert_eq!(f.writes(), ["client_prefs_save"]);
}

#[gpui_kit::test]
fn a_preference_saved_elsewhere_meanwhile_is_not_written_over(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PAGE, "chat");
    // Today's window saves a choice after this page was read.
    f.db.lock().unwrap().prefs.insert(
        THEME.into(),
        json!(json!({ "state": { "contrast": 70 }, "version": 3 }).to_string()),
    );
    f.click("spine");
    assert_eq!(f.blob(THEME)["state"], json!({ "contrast": 70, "transcriptSpine": true }));
}

#[gpui_kit::test]
fn a_refused_save_puts_the_switch_back_and_says_why(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    host.fail("save_app_settings_entries", "the disk is full");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "chat");
    f.click("chapters");
    let (problem, _) = f.row(PAGE, "Chapters").unwrap();
    assert_eq!(problem.as_deref(), Some("Could not save this: the disk is full"));
    // Back to off: pressing again asks for "on" a second time.
    f.click("chapters");
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [
            json!({ "entries": [["transcriptChapters", true]] }),
            json!({ "entries": [["transcriptChapters", true]] }),
        ]
    );
}

#[gpui_kit::test]
fn an_engine_never_given_preferences_is_not_written_to(cx: &mut TestAppContext) {
    let mut db = database();
    db.seeded = false;
    let mut f = open(db, None, cx);
    f.show(PAGE, "chat");
    f.click("spine");
    let (_, locked) = f.row(PAGE, "Timeline spine").unwrap();
    assert!(locked.unwrap().starts_with("Open Aurora once first"));
    assert_eq!(f.writes(), Vec::<String>::new());
}

#[gpui_kit::test]
fn typing_help_and_starter_rows_are_saved_under_todays_names(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PAGE, "composer");
    f.click("autocorrect");
    f.click("learn-words");
    // With no model picked the starter switch cannot be turned on.
    f.click("starters");
    assert_eq!(
        f.blob("aurora-agent-window-typing")["state"],
        json!({ "autocorrect": true, "learn": false }),
        "learning starts on, the rest off"
    );
    assert_eq!(f.blob("aurora-agent-window-starters"), Value::Null);
}

#[gpui_kit::test]
fn hear_it_asks_the_voice_once_and_stop_lets_it_go(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("speechRuntimePath".into(), json!("C:/made-up/crisp"));
    db.prefs.insert(
        "aurora-agent-window-read-aloud".into(),
        json!(json!({ "state": { "enabled": true, "voiceFolder": "C:/made-up/kokoro", "voice": "emma" }, "version": 0 }).to_string()),
    );
    let (host, db) = engine(db);
    host.answer("read_aloud_validate", json!({ "ready": true, "message": "", "voices": ["emma"] }));
    // Two bytes of silence.
    host.answer("read_aloud_speak", json!({ "pcm": "AAA=" }));
    host.answer("read_aloud_release", json!(null));
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "composer");
    f.click("check-voice");
    f.click("hear");
    let said = f.calls("read_aloud_speak");
    assert_eq!(said.len(), 1);
    assert_eq!(said[0]["voice"], "emma");
    assert_eq!(said[0]["text"], "Hi, I'm Emma. This is how I sound when I read a reply to you.");
    assert_eq!(said[0]["config"]["voiceFolder"], "C:/made-up/kokoro");
    assert!(f.calls("read_aloud_release").is_empty());
    f.click("hear");
    assert_eq!(f.calls("read_aloud_release").len(), 1, "the second press is Stop");
    assert_eq!(f.calls("read_aloud_speak").len(), 1);
}

#[gpui_kit::test]
fn a_notification_keeps_its_neighbours(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert(
        "notifications".into(),
        json!({ "finished": { "volume": 20 }, "question": { "tone": "soft" } }),
    );
    let mut f = open(db, None, cx);
    f.show(PAGE, "notifications");
    f.click("question-taskbar");
    assert_eq!(
        f.db.lock().unwrap().app["notifications"],
        json!({ "finished": { "volume": 20 }, "question": { "tone": "soft", "taskbar": false } })
    );
}

/// Alvan, 2026-12-28: the side panel saved files by itself and nothing here
/// said so or could change it.
#[gpui_kit::test]
fn auto_save_shows_and_changes_the_saved_choice(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("autoSave".into(), json!("afterDelay"));
    let mut f = open(db, None, cx);
    f.show(PAGE, "general");
    f.pick("auto-save", 0);
    f.pick("auto-save", 2);
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [
            json!({ "entries": [["autoSave", "off"]] }),
            json!({ "entries": [["autoSave", "onFocusChange"]] }),
        ]
    );
}

#[gpui_kit::test]
fn the_live_status_keeps_its_older_switch_in_step(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("showActivityInTitle".into(), json!(false));
    let mut f = open(db, None, cx);
    f.show(PAGE, "chat");
    f.pick("live-status", 1);
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [json!({ "entries": [["liveStatusPlace", "composer"]] })],
        "the old switch is already off, so only the place changes"
    );
    f.pick("live-status", 0);
    assert_eq!(f.db.lock().unwrap().app["showActivityInTitle"], json!(true));
}

#[gpui_kit::test]
fn title_source_writes_the_mode_and_the_old_flag(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PAGE, "chat");
    f.pick("title-mode", 2);
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [json!({ "entries": [["titleMakerMode", "cloud"], ["titleMakerEnabled", true]] })]
    );
    assert!(f.row(PAGE, "API key").is_some());
}

#[gpui_kit::test]
fn a_speech_choice_is_merged_into_what_is_saved(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("speechEnabled".into(), json!(true));
    db.app.insert("speechMode".into(), json!("live"));
    db.app.insert("speechLive".into(), json!({ "engine": "phonon", "chunkMs": 400 }));
    let mut f = open(db, None, cx);
    f.show(PAGE, "composer");
    f.pick("speech-device", 1);
    assert_eq!(
        f.db.lock().unwrap().app["speechLive"],
        json!({ "engine": "phonon", "chunkMs": 400, "backend": "cuda" })
    );
}

#[gpui_kit::test]
fn the_lights_switch_goes_through_its_own_command(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.click("lights-feature");
    assert_eq!(f.calls("lights_feature_set"), [json!({ "enabled": true })]);
    assert!(f.calls("save_app_settings_entries").is_empty());
}

#[gpui_kit::test]
fn a_failed_read_is_said_and_no_row_shows_a_guess(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    host.fail("get_app_settings", "the database is locked");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "chat");
    assert_eq!(f.row(PAGE, "Chapters"), None);
    let errors = f.cx.update(|_, cx| {
        f.page.read(cx).store.read(cx).load_errors.clone()
    });
    assert_eq!(errors["settings"], "the database is locked");
    assert_eq!(f.writes(), Vec::<String>::new());
}

#[gpui_kit::test]
fn typing_in_a_field_saves_what_was_typed(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let mut db = database();
    db.app.insert("titleMakerMode".into(), json!("cloud"));
    let mut f = open(db, None, cx);
    f.show(PAGE, "chat");
    let view = f.page.clone();
    // The model ID field has the keyboard; type into it.
    f.cx.update(|window, cx| {
        view.update(cx, |view, cx| view.focus_model_id(window, cx));
        window.render_frame(cx);
    });
    f.cx.simulate_input("tiny-1");
    f.cx.run_until_parked();
    assert_eq!(f.db.lock().unwrap().app["titleMakerModel"], Value::from("tiny-1"));
}
