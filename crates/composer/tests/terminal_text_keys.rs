//! Terminal lines taken into the message box: one pill, the words in full when
//! sent.

use std::cell::RefCell;
use std::rc::Rc;

use aurora_composer::{Composer, ComposerEvent};
use gpui_kit::{AppContext as _, TestAppContext};

#[gpui_kit::test]
fn an_unsent_pill_is_still_a_pill_after_the_program_is_closed(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let folder = std::env::temp_dir().join(format!("aurora-term-drafts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let keep = folder.clone();
    let (first, cx) = cx.add_window_view(move |window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.keep_drafts_in(Some(keep));
        composer.set_chat(Some("one".into()), None, None, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    cx.simulate_input("see ");
    cx.update(|window, cx| {
        first.update(cx, |c, cx| c.add_terminal_text("pwsh", "it broke", window, cx))
    });
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();

    // The next run: a new box reading the same folder.
    let again = cx.update(|window, cx| {
        cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.keep_drafts_in(Some(folder.clone()));
            composer
        })
    });
    cx.update(|window, cx| {
        again.update(cx, |c, cx| {
            c.set_chat(Some("one".into()), None, None, cx);
            c.type_in("", window, cx);
        })
    });
    let shown = again.read_with(cx, |c, cx| c.text(cx));
    assert_eq!(shown, "see @terminal-text:1 ", "the pill's place, not its lines");
    // A second one after it does not take its number.
    cx.update(|window, cx| again.update(cx, |c, cx| c.add_terminal_text("cmd", "more", window, cx)));
    assert!(again.read_with(cx, |c, cx| c.text(cx)).contains("@terminal-text:2"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui_kit::test]
fn a_terminal_pill_goes_out_as_a_block_and_backspace_removes_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    let sent = Rc::new(RefCell::new(Vec::new()));
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    let add = |cx: &mut gpui_kit::VisualTestContext, text: &str| {
        let composer = composer.clone();
        cx.update(|window, cx| composer.update(cx, |c, cx| c.add_terminal_text("pwsh", text, window, cx)))
    };
    cx.simulate_input("why does this fail");
    assert!(!add(cx, "  \n "), "nothing to add");
    assert!(add(cx, "error: no such file\nat line 3"));
    cx.run_until_parked();
    let shown = composer.read_with(cx, |c, cx| c.text(cx));
    assert_eq!(shown, "why does this fail @terminal-text:1 ", "the box holds a pill, not the lines");

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        sent.borrow()[0],
        "why does this fail \nFrom the terminal \"pwsh\":\n```text\nerror: no such file\nat line 3\n```"
    );

    assert!(add(cx, "second"));
    cx.simulate_keystrokes("backspace backspace");
    cx.run_until_parked();
    assert_eq!(composer.read_with(cx, |c, cx| c.text(cx)), "", "removed as one thing");

    // Words put in by the window (a starter row, a suggestion) are gone on
    // from their end.
    cx.update(|window, cx| composer.update(cx, |c, cx| c.set_text("Fix it", window, cx)));
    cx.simulate_input(" now");
    assert_eq!(composer.read_with(cx, |c, cx| c.text(cx)), "Fix it now");
}
