//! The `+` menu and files dragged in from inside the window.

use std::path::PathBuf;
use std::sync::Arc;

use aurora_composer::{Composer, ComposerEvent};
use aurora_host::{FakeHost, Host};
use gpui_kit::{size, px, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;

fn open(cx: &mut TestAppContext) -> (gpui_kit::Entity<Composer>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer(
        "explorer_list_files",
        json!({ "files": ["docs/notes.md"], "truncated": false }),
    );
    let mut composer = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = gpui_kit::AppContext::new(cx, |cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_project(host as Arc<dyn Host>, Some("E:/demo".into()), cx);
            composer.set_state(true, false, cx);
            composer
        });
        composer = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.run_until_parked();
    (composer.expect("a composer"), cx)
}

fn sent(
    composer: &gpui_kit::Entity<Composer>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    sent
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn mention_types_the_sign_after_a_space_and_opens_the_list(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    cx.update(|window, cx| composer.update(cx, |c, cx| c.type_in("read", window, cx)));
    let plus = cx.debug_bounds("composer-plus").expect("the + button");
    cx.simulate_click(plus.center(), Modifiers::default());
    cx.run_until_parked();
    // Rows: Files & images, Mention.
    keys(cx, "down down enter");
    cx.simulate_input("notes");
    cx.run_until_parked();
    keys(cx, "enter");
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["read @docs/notes.md"]);
}

#[gpui_kit::test]
fn a_dragged_row_becomes_the_same_pill_as_a_mention(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    cx.update(|window, cx| {
        composer.update(cx, |c, cx| {
            c.drop_dragged(
                &aurora_ui::DragPaths::new([PathBuf::from("E:/demo/docs/notes.md")]),
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["@docs/notes.md"]);
}

#[gpui_kit::test]
fn files_from_the_dialog_become_pills(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    let plus = cx.debug_bounds("composer-plus").expect("the + button");
    cx.simulate_click(plus.center(), Modifiers::default());
    cx.run_until_parked();
    keys(cx, "down enter");
    assert!(cx.did_prompt_for_paths(), "the file dialog was asked for");
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("E:/demo/docs/notes.md")]));
    cx.run_until_parked();
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["@docs/notes.md"]);
}
