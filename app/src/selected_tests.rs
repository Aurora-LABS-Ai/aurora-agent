//! Words selected in a chat, in a headless window over the made-up chats: the
//! key and the right-click menu copy them, and the menu takes them into the
//! message box, as they are or as a quote.

use std::time::Instant;

use gpui_kit::base::TextSelection;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, VisualTestContext,
};

use crate::{command, options::Options, shell::Shell};

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    }
    cx.run_until_parked();
}

/// Drag over some words of the question, or from there to the end of the
/// chat. Where the press began, and the words.
fn select(cx: &mut VisualTestContext, all: bool) -> (Point<Pixels>, String) {
    let question = cx.debug_bounds("user-u1").expect("the question");
    let from = point(question.left() + px(40.), question.center().y);
    let to = if all {
        let list = cx.debug_bounds("chat-list").expect("the chat");
        list.bottom_right() - point(px(40.), px(10.))
    } else {
        from + point(px(160.), px(0.))
    };
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    let words = cx.update(|window, cx| TextSelection::selected_text(window, cx));
    assert!(!words.trim().is_empty(), "nothing was selected");
    (from, words.trim().to_string())
}

fn pick(cx: &mut VisualTestContext, at: Point<Pixels>, keys: &str) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    draw(cx);
    cx.simulate_keystrokes(keys);
    draw(cx);
}

fn boxed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, cx| shell.composer.read(cx).text(cx))
}

fn copied(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| cx.read_from_clipboard())
        .and_then(|item| item.text())
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[gpui_kit::test]
fn selected_words_are_copied_or_go_to_the_message_box(cx: &mut TestAppContext) {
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
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    draw(cx);
    let shell = made.expect("made");

    // The key, and then the menu's first row, over more than one message.
    let (at, words) = select(cx, true);
    assert!(words.contains("loses focus") && words.contains("every keystroke"), "{words}");
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    assert_eq!(copied(cx), words, "Ctrl+C");
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
    pick(cx, at, "down enter");
    assert_eq!(copied(cx), words, "Copy");
    assert_eq!(boxed(&shell, cx), "");

    // Into the box, which takes the keyboard.
    let (at, words) = select(cx, false);
    pick(cx, at, "down down enter");
    cx.simulate_input(" why");
    draw(cx);
    assert_eq!(boxed(&shell, cx), format!("{words} why"));

    let (at, words) = select(cx, false);
    pick(cx, at, "down down down enter");
    cx.simulate_input("and this");
    draw(cx);
    assert_eq!(boxed(&shell, cx), format!("{words} why\n> {words}\n\nand this"));

    // Nothing is selected now: no menu, so the keys stay the box's.
    let selected = cx.update(|window, cx| TextSelection::selected_text(window, cx));
    assert_eq!(selected.trim(), "");
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("old".into())));
    pick(cx, at, "down enter");
    assert_eq!(copied(cx), "old", "no menu without a selection");
}
