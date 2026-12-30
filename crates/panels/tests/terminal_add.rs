//! "Add to message": the selected terminal lines handed to the window.

#[path = "../examples/support/mod.rs"]
mod support;

use std::cell::RefCell;
use std::rc::Rc;

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::{
    point, px, size, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use serde_json::json;
use std::sync::Arc;

type Taken = Rc<RefCell<Vec<(String, String)>>>;

fn setup<'a>(
    cx: &'a mut TestAppContext,
    side: Surface,
) -> (Arc<FakeHost>, Entity<Dock>, Taken, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = support::host();
    let taken = Taken::default();
    let (into, engine) = (taken.clone(), host.clone());
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default()
            .with_terminal(Some("D:\\demo".into()))
            .with_add_to_message(move |title, text, _, _| {
                into.borrow_mut().push((title.into(), text.into()));
            });
        let mut dock = Dock::new(engine, registry, Surface::Build, cx);
        dock.set_surface(side, window, cx);
        dock.open(Tab::panel(Kind::Terminal), window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    draw(cx);
    (host, dock, taken, cx)
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    }
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

/// Drag over the start of the first row.
fn select(cx: &mut VisualTestContext) {
    let area = cx.debug_bounds("vt").expect("the terminal");
    let from = area.origin + point(px(2.), px(2.));
    let to = from + point(px(90.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
}

fn written(host: &FakeHost) -> String {
    host.calls()
        .iter()
        .filter(|c| c.command == "terminal_pty_write")
        .map(|c| c.args["data"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[gpui_kit::test]
fn the_selection_goes_to_the_message_by_key_and_by_button(cx: &mut TestAppContext) {
    let (host, _, taken, cx) = setup(cx, Surface::Build);
    assert!(cx.debug_bounds("term-add").is_none(), "nothing selected, nothing offered");
    keys(cx, "ctrl-shift-l");
    assert!(taken.borrow().is_empty());

    select(cx);
    let button = cx.debug_bounds("term-add").expect("beside the selection");
    let area = cx.debug_bounds("vt").expect("the terminal");
    assert!(button.left() > area.left() + px(90.), "clear of the selected words: {button:?}");
    assert!(button.right() <= area.right() && button.bottom() <= area.bottom());
    let typed = written(&host);
    keys(cx, "ctrl-shift-l");
    assert_eq!(taken.borrow().len(), 1);
    assert_eq!(taken.borrow()[0].0, "PowerShell");
    assert!(taken.borrow()[0].1.starts_with("PS D:"), "{:?}", taken.borrow()[0]);
    assert!(cx.debug_bounds("term-add").is_none(), "taken, so the selection ends");
    assert_eq!(written(&host), typed, "the key is not the shell's then");

    select(cx);
    let at = cx.debug_bounds("term-add").expect("the button").center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    assert_eq!(taken.borrow().len(), 2);
    assert_eq!(taken.borrow()[0], taken.borrow()[1]);

    // Ctrl+C with a selection still copies.
    select(cx);
    keys(cx, "ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(copied.starts_with("PS D:"), "{copied:?}");
    assert_eq!(written(&host), typed);
}

#[gpui_kit::test]
fn aurora_chat_has_no_terminal_to_take_from(cx: &mut TestAppContext) {
    let (_, dock, taken, cx) = setup(cx, Surface::Build);
    select(cx);
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            dock.set_surface(Surface::Chat, window, cx);
            dock.open(Tab::panel(Kind::Terminal), window, cx);
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("vt").is_none(), "Chat's panel shows no terminal");
    keys(cx, "ctrl-shift-l");
    assert!(cx.debug_bounds("term-add").is_none());
    assert!(taken.borrow().is_empty());
}

#[gpui_kit::test]
fn a_program_that_uses_the_mouse_keeps_its_right_click(cx: &mut TestAppContext) {
    let (host, _, _, cx) = setup(cx, Surface::Build);
    let area = cx.debug_bounds("vt").expect("the terminal");
    let at = area.origin + point(px(2.), px(2.));
    let right = |cx: &mut VisualTestContext, shift: bool| {
        let held = Modifiers { shift, ..Default::default() };
        cx.simulate_mouse_down(at, MouseButton::Right, held);
        cx.simulate_mouse_up(at, MouseButton::Right, held);
        draw(cx);
    };
    // A plain shell: the menu, and nothing is typed.
    right(cx, false);
    assert!(written(&host).is_empty());
    keys(cx, "escape");

    // The program asks for the mouse (as an editor does).
    host.emit("terminal-pty-1", json!({ "kind": "data", "data": "\x1b[?1000h\x1b[?1006h" }));
    draw(cx);
    let before = written(&host);
    right(cx, false);
    assert_eq!(written(&host)[before.len()..], *"\x1b[<2;1;1M\x1b[<2;1;1m");
    // With Shift it is the menu's, and the program hears nothing.
    let before = written(&host);
    right(cx, true);
    assert_eq!(written(&host), before);
}
