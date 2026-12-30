//! `/` with real key events, against made-up skills, rules and servers.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_composer::{Ask, Attached, Composer, ComposerEvent};
use aurora_host::{FakeHost, Host};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;

type Sent = Rc<RefCell<Vec<(String, Attached)>>>;

fn open(cx: &mut TestAppContext) -> (Entity<Composer>, Sent, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer(
        "native_prompt_catalog",
        json!({
            "rules": ["style.md"],
            "skills": [{"storageKey": "global:x/skill.md", "id": "review", "name": "Review",
                        "description": "Check work", "triggers": [], "source": "global"}],
        }),
    );
    host.answer(
        "mcp_get_servers",
        json!([{"config": {"id": "har", "name": "HAR"}, "status": "connected", "tools": [{"name": "load"}]},
               {"config": {"id": "off", "name": "Off"}, "status": "disconnected", "tools": []}]),
    );
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_commands(host as Arc<dyn Host>, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    let sent = Sent::default();
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |composer, event: &ComposerEvent, cx| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push((text.clone(), composer.read(cx).attached()));
            }
        })
        .detach();
    });
    (composer, sent, cx)
}

fn typed(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn actions_run_at_once_and_only_when_the_window_takes_them(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx);
    typed(cx, "/comp");
    assert!(composer.read_with(cx, |c, cx| c.text(cx) == "/comp"));
    keys(cx, "enter");
    assert_eq!(sent.borrow().len(), 1, "with nobody to run it there is no row, so Enter sends");

    let ran = Rc::new(RefCell::new(Vec::new()));
    let into = ran.clone();
    composer.update(cx, |c, cx| c.on_ask(move |ask, _, _| into.borrow_mut().push(ask), cx));
    cx.update(|window, cx| composer.update(cx, |c, cx| c.set_text("", window, cx)));
    typed(cx, "/rev");
    keys(cx, "enter");
    typed(cx, "keep /comp");
    keys(cx, "enter");
    assert_eq!(*ran.borrow(), [Ask::Compact]);
    assert_eq!(composer.read_with(cx, |c, cx| c.text(cx)), "/Review keep ", "only the /query goes");
    typed(cx, "/sugg");
    keys(cx, "enter");
    assert_eq!(*ran.borrow(), [Ask::Compact, Ask::Suggest]);
    keys(cx, "enter");
    assert_eq!(sent.borrow()[1].1.skill_keys, ["global:x/skill.md"], "the pill is still a pill");
}

#[gpui_kit::test]
fn a_skill_a_rule_and_a_server_ride_with_the_words(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx);
    typed(cx, "/rev");
    keys(cx, "enter");
    typed(cx, "/sty");
    keys(cx, "enter");
    typed(cx, "/har");
    keys(cx, "enter");
    assert!(sent.borrow().is_empty(), "Enter picks while the list is open");
    typed(cx, "go");
    keys(cx, "enter");
    let sent = sent.borrow();
    let (text, attached) = &sent[0];
    assert_eq!(text, "/Review /style /HAR go");
    assert_eq!(attached.skill_keys, ["global:x/skill.md"]);
    assert_eq!(attached.rule_files, ["style.md"]);
    assert_eq!(attached.chips[0], json!({"kind": "skill", "title": "Review"}));
    assert_eq!(attached.chips.len(), 3);
    assert_eq!(
        attached.context,
        Some(json!({"mcpServers": [{"name": "HAR", "prefix": "mcp_har_", "tools": ["mcp_har_load"]}],
                    "imageRequested": false}))
    );
}

#[gpui_kit::test]
fn pills_alone_do_not_send_and_plain_words_attach_nothing(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx);
    typed(cx, "/rev");
    keys(cx, "enter enter");
    assert!(sent.borrow().is_empty(), "a skill alone asks for nothing");
    typed(cx, "please");
    keys(cx, "enter");
    typed(cx, "plain");
    keys(cx, "enter");
    assert_eq!(sent.borrow()[1], ("plain".to_string(), Attached::default()));
}

#[gpui_kit::test]
fn escape_closes_and_a_path_does_not_open(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx);
    typed(cx, "see src/rev");
    keys(cx, "enter");
    assert_eq!(sent.borrow()[0].0, "see src/rev");
    typed(cx, "/rev");
    keys(cx, "escape enter");
    assert_eq!(sent.borrow()[1].0, "/rev", "after Escape the words are just words");
}

#[gpui_kit::test]
fn a_press_elsewhere_or_leaving_the_window_closes_the_list(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx);
    typed(cx, "/rev");
    cx.simulate_click(gpui_kit::point(gpui_kit::px(700.), gpui_kit::px(700.)), Default::default());
    cx.run_until_parked();
    // Enter now sends the words as typed: there was no row left to pick.
    cx.update(|window, cx| {
        let composer = _composer.clone();
        composer.update(cx, |c, cx| c.focus(window, cx));
    });
    keys(cx, "enter");
    assert_eq!(sent.borrow()[0].0, "/rev");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    typed(cx, "/rev");
    cx.deactivate_window();
    cx.run_until_parked();
    keys(cx, "enter");
    assert_eq!(sent.borrow()[1].0, "/rev", "leaving the window closed it");
}

#[gpui_kit::test]
fn a_catalog_that_cannot_be_read_says_so(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.fail("native_prompt_catalog", "access denied");
    host.answer("mcp_get_servers", json!([]));
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_commands(host as Arc<dyn Host>, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    typed(cx, "/x");
    let problem = composer.read_with(cx, |c, _| c.problem());
    assert!(problem.is_some_and(|p| p.contains("access denied")));
}
