//! What this window added to today's pages: the Claude Code row, the checks of
//! Voice input and Read aloud, Play, "Copy as image" and the locked line.

use std::sync::{Arc, Mutex};

use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open, open_on, Db, Fixture};
use crate::{PageId, SettingsEvent};

const PREFS: PageId = PageId::Preferences;
const READ_PREFS: &str = "aurora-agent-window-read-aloud";

/// The row's hint and problem, as search and the page show them.
fn words(f: &mut Fixture, page: PageId, label: &str) -> (String, Option<String>) {
    let view = f.page.clone();
    f.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            let found = view
                .page_blocks(page, cx)
                .into_iter()
                .find_map(|b| {
                    let words = b.words();
                    b.lines
                        .into_iter()
                        .find(|l| l.label.as_ref() == label)
                        .map(|l| (words, l.problem))
                });
            found.unwrap_or_else(|| panic!("no row {label}"))
        })
    })
}

fn claude(installed: bool, on: bool) -> Value {
    json!({
        "claudeFound": true, "claudeVersion": "2.1.333", "pluginInstalled": installed,
        "pluginEnabled": on, "pluginVersion": "0.2.0", "bundledVersion": "0.2.0",
        "updateAvailable": false, "devCopies": 0,
    })
}

fn bridged(cx: &mut TestAppContext) -> Fixture<'_> {
    let mut db = database();
    db.app.insert("mcpBridgeEnabled".into(), json!(true));
    let (host, db) = engine(db);
    host.answer("aurora_mcp_client_config", json!({ "snippet": "{}" }));
    host.answer("aurora_mcp_clients", json!([]));
    host.answer("claude_link_status", claude(true, true));
    host.answer("claude_link_set_enabled", claude(true, false));
    host.answer("claude_link_uninstall", claude(false, false));
    let mut f = open_on(host, db, None, cx);
    f.show(PageId::Agent, "general");
    f
}

#[gpui_kit::test]
fn claude_code_can_be_switched_off_and_removed_after_asking(cx: &mut TestAppContext) {
    let mut f = bridged(cx);
    f.click("claude-link-switch");
    assert_eq!(f.calls("claude_link_set_enabled"), [json!({ "enabled": false })]);
    f.click("claude-link-remove");
    assert!(f.calls("claude_link_uninstall").is_empty(), "asked first");
    f.click("confirm-action");
    assert_eq!(f.calls("claude_link_uninstall").len(), 1);
    let (words, _) = words(&mut f, PageId::Agent, "Claude Code 2.1.333");
    assert!(words.contains("not installed"), "{words}");
}

#[gpui_kit::test]
fn claude_code_gets_the_mod_only_after_asking(cx: &mut TestAppContext) {
    let mut f = bridged(cx);
    f.host.answer("claude_link_install", claude(true, true));
    f.click("claude-link-remove");
    f.click("confirm-action");
    f.click("claude-link-install");
    assert!(f.calls("claude_link_install").is_empty(), "asked first");
    f.click("confirm-action");
    assert_eq!(f.calls("claude_link_install").len(), 1);
    let (words, _) = words(&mut f, PageId::Agent, "Claude Code 2.1.333");
    assert!(words.contains("is on"), "{words}");
}

#[gpui_kit::test]
fn the_command_and_the_menu_are_installed_after_asking_and_removed(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    let at = |state: &str| json!({ "state": state, "program": "C:/made-up/aurora.exe", "folder": "C:/made-up/bin" });
    for what in ["command", "menu"] {
        host.answer(&format!("native_{what}_status"), at("none"));
        host.answer(&format!("native_{what}_install"), at("ours"));
        host.answer(&format!("native_{what}_remove"), at("none"));
    }
    let mut f = open_on(host, db, None, cx);
    f.show(PREFS, "general");
    f.click("system-command-install");
    assert!(f.calls("native_command_install").is_empty(), "asked first");
    f.click("confirm-action");
    assert_eq!(f.calls("native_command_install").len(), 1);
    f.click("system-command-remove");
    assert_eq!(f.calls("native_command_remove").len(), 1);
    f.click("system-menu-install");
    f.click("confirm-action");
    assert_eq!(f.calls("native_menu_install").len(), 1);
    let (_, problem) = words(&mut f, PREFS, "Explorer's right-click menu");
    assert_eq!(problem, None);
}

#[gpui_kit::test]
fn a_refused_claude_change_says_why(cx: &mut TestAppContext) {
    let mut f = bridged(cx);
    f.host.fail("claude_link_set_enabled", "Close the other Aurora.");
    f.click("claude-link-switch");
    let (_, problem) = words(&mut f, PageId::Agent, "Claude Code 2.1.333");
    assert_eq!(problem.as_deref(), Some("Could not change this: Close the other Aurora."));
}

fn spoken(mut db: Db) -> (Arc<aurora_host::FakeHost>, Arc<Mutex<Db>>) {
    db.app.insert("speechEnabled".into(), json!(true));
    db.app.insert("speechMode".into(), json!("live"));
    db.app.insert("speechRuntimePath".into(), json!("C:/made-up/crisp"));
    db.app.insert("speechLive".into(), json!({ "phononModelPath": "C:/made-up/p.gguf" }));
    db.prefs.insert(
        READ_PREFS.into(),
        json!(json!({ "state": { "enabled": true, "voiceFolder": "C:/made-up/kokoro", "voice": "gone" }, "version": 0 }).to_string()),
    );
    engine(db)
}

#[gpui_kit::test]
fn voice_input_is_checked_on_a_press_only(cx: &mut TestAppContext) {
    let (host, db) = spoken(database());
    host.answer("speech_stream_validate", json!({ "ready": false, "message": "No model there." }));
    let mut f = open_on(host, db, None, cx);
    f.show(PREFS, "composer");
    assert!(f.calls("speech_stream_validate").is_empty(), "opening starts nothing");
    f.click("check-speech");
    let asked = f.calls("speech_stream_validate");
    assert_eq!(asked[0]["config"]["engine"], "phonon");
    assert_eq!(asked[0]["config"]["runtimePath"], "C:/made-up/crisp");
    let (words, _) = words(&mut f, PREFS, "Status");
    assert!(words.contains("No model there."), "{words}");
}

#[gpui_kit::test]
fn a_checked_voice_folder_lists_its_voices_and_picks_one_it_has(cx: &mut TestAppContext) {
    let (host, db) = spoken(database());
    host.answer(
        "read_aloud_validate",
        json!({ "ready": true, "message": "", "voices": ["bella", "emma"] }),
    );
    let mut f = open_on(host, db, None, cx);
    f.show(PREFS, "composer");
    assert!(f.row(PREFS, "Voice").is_none(), "no voices known yet");
    f.click("check-voice");
    assert_eq!(
        f.calls("read_aloud_validate"),
        [json!({ "config": { "runtimePath": "C:/made-up/crisp", "voiceFolder": "C:/made-up/kokoro" } })]
    );
    assert!(f.row(PREFS, "Voice").is_some());
    assert_eq!(f.blob(READ_PREFS)["state"]["voice"], "bella");
}

#[gpui_kit::test]
fn play_asks_the_window_for_the_saved_tone_and_volume(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert(
        "notifications".into(),
        json!({ "question": { "tone": "soft", "volume": 35 } }),
    );
    let mut f = open(db, None, cx);
    f.show(PREFS, "notifications");
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (into, page) = (heard.clone(), f.page.clone());
    f.cx.update(|_, cx| {
        cx.subscribe(&page, move |_, event: &SettingsEvent, _| {
            into.lock().unwrap().push(*event);
        })
        .detach();
    });
    f.click("question-play");
    assert_eq!(
        *heard.lock().unwrap(),
        [SettingsEvent::PlayTone { tone: "soft", volume: 35 }]
    );
    assert_eq!(f.writes(), Vec::<String>::new(), "listening saves nothing");
}

#[gpui_kit::test]
fn the_profile_is_copied_as_a_picture(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    host.answer(
        "usage_stats_get",
        json!({ "userName": "Made Up", "totalRequests": 3,
            "days": [{ "date": "2026-12-20", "inputTokens": 900, "outputTokens": 100 }] }),
    );
    let mut f = open_on(host, db, None, cx);
    f.show(PageId::Profile, "");
    f.click("copy-image");
    let copied = f.cx.update(|_, cx| cx.read_from_clipboard());
    let picture = copied
        .as_ref()
        .and_then(|item| item.entries().iter().find_map(|entry| match entry {
            gpui_kit::ClipboardEntry::Image(image) => Some(image.bytes.clone()),
            _ => None,
        }))
        .expect("a picture on the clipboard");
    assert_eq!(&picture[1..4], b"PNG");
}

/// Tools and Profile are not searched row by row, so their page must answer to
/// the names of what is on them.
#[test]
fn the_rows_of_tools_and_profile_find_their_page() {
    let found = |page: PageId, typed: &str| {
        crate::catalog::entry(page).matches(&crate::search::normalize(typed))
    };
    for typed in ["PowerShell", "git bash", "scan for shells", "syntax validation"] {
        assert!(found(PageId::Tools, typed), "{typed}");
    }
    for typed in ["copy as image", "share", "cost", "cache reads"] {
        assert!(found(PageId::Profile, typed), "{typed}");
    }
}

#[gpui_kit::test]
fn the_locked_line_stays_put_over_every_page_but_look(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    let page = f.page.clone();
    f.cx.update(|_, cx| {
        page.update(cx, |page, cx| page.set_look_only(Some("Close the other.".into()), cx))
    });
    let shown = |f: &mut Fixture| {
        f.cx.run_until_parked();
        f.cx.debug_bounds("settings-look-only").is_some()
    };
    f.show(PREFS, "chat");
    assert!(shown(&mut f));
    let view = f.page.clone();
    f.cx.update(|window, cx| view.update(cx, |view, cx| view.set_query("chapters", window, cx)));
    assert!(shown(&mut f), "also over search results");
    f.show(PageId::Look, "");
    assert!(!shown(&mut f), "the look saves its own file");
}
