//! Written starter rows on the home screen, against a made-up engine. No model
//! is reached.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aurora_host::FakeHost;
use gpui_kit::component::Root;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use crate::{command, options::Options, shell::Shell};

fn engine(enabled: bool) -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    let state = json!({ "state": { "enabled": enabled, "model": "made-up:small" }, "version": 0 });
    host.answer("client_prefs_get", json!({ "values": { super::PREFS: state.to_string() } }));
    host.answer("starter_prompts_cached", json!({ "rows": [], "fresh": false }));
    host.answer(
        "native_starters_write",
        json!({ "runId": "r1", "rows": [{ "kind": "fix", "title": "Fix the made-up bug", "prompt": "Fix it", "why": "" }] }),
    );
    host.answer("starter_prompts_outcome", json!(null));
    host
}

fn open(cx: &mut TestAppContext, host: Arc<FakeHost>) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        command::bind_keys(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let options = Options { sample: true, ..Options::default() };
        let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
        shell.update(cx, |shell, cx| {
            shell.home.written.host = Some(host);
            shell.read_starter_settings(cx);
        });
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-n");
    wait(cx);
    (made.expect("made"), cx)
}

fn wait(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_click(at, Modifiers::default());
    wait(cx);
}

fn asked(host: &FakeHost, command: &str) -> Vec<Value> {
    host.calls().into_iter().filter(|c| c.command == command).map(|c| c.args).collect()
}

#[gpui_kit::test]
fn a_project_with_no_saved_rows_is_written_once_and_again_only_on_refresh(cx: &mut TestAppContext) {
    let host = engine(true);
    let (shell, cx) = open(cx, host.clone());
    let writes = asked(&host, "native_starters_write");
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0]["selection"], "made-up:small");
    assert!(cx.debug_bounds("starter-3").is_some(), "always four rows");

    press(cx, "starter-0");
    let typed = shell.read_with(cx, |shell, cx| shell.composer.read(cx).text(cx));
    assert_eq!(typed, "Fix it", "the written row is first");
    let outcome = asked(&host, "starter_prompts_outcome").pop().expect("recorded");
    assert_eq!(outcome["outcome"]["action"], "clicked");
    assert_eq!(outcome["outcome"]["runId"], "r1");
    assert_eq!(asked(&host, "native_starters_write").len(), 1, "coming back writes nothing");

    // At the window's usual height the button is in view under the rows.
    let button = cx.debug_bounds("starters-refresh").expect("the refresh button");
    assert!(button.bottom() <= px(800.), "{button:?}");
    press(cx, "starters-refresh");
    assert_eq!(asked(&host, "native_starters_write").len(), 2);
}

#[gpui_kit::test]
fn switched_off_nothing_is_read_or_written(cx: &mut TestAppContext) {
    let host = engine(false);
    let (_, cx) = open(cx, host.clone());
    assert!(cx.debug_bounds("starter-3").is_some(), "the fixed rows stay");
    assert!(cx.debug_bounds("starters-refresh").is_none());
    assert!(asked(&host, "starter_prompts_cached").is_empty());
    assert!(asked(&host, "native_starters_write").is_empty());
}
