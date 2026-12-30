//! Terminal lines taken into the message box, through the whole window on a
//! made-up shell.

use std::sync::Arc;
use std::time::Instant;

use aurora_host::{FakeHost, Host};
use aurora_panels::{Kind, Tab};
use gpui_kit::component::Root;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, MouseButton, TestAppContext,
    VisualTestContext,
};
use serde_json::{json, Value};

use crate::{command, options::Options, shell::Shell};

fn engine() -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    host.answer("shell_profiles_get", json!({ "profiles": [] }))
        .answer("terminal_pty_open_events", json!({ "id": 1, "exe": "demo" }))
        .answer("terminal_pty_resize", Value::Null)
        .answer("terminal_pty_write", Value::Null);
    let weak = Arc::downgrade(&host);
    host.answer_with("terminal_pty_attach_events", move |_| {
        if let Some(host) = weak.upgrade() {
            host.emit(
                "terminal-pty-1",
                json!({ "kind": "data", "data": "error: linker not found\r\nPS> " }),
            );
        }
        Ok(Value::Null)
    });
    host
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    }
    cx.run_until_parked();
}

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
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
        shell.update(cx, |shell, _| {
            let host: Arc<dyn Host> = engine();
            shell.panel_sample = Some(host);
        });
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(1600.), px(900.)));
    draw(cx);
    let shell = made.expect("made");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tab_in_panel(Tab::panel(Kind::Terminal), window, cx)
        })
    });
    draw(cx);
    (shell, cx)
}

fn select(cx: &mut VisualTestContext) {
    let area = cx.debug_bounds("vt").expect("the terminal");
    let from = area.origin + point(px(2.), px(2.));
    let to = from + point(px(120.), px(0.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
}

fn boxed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, cx| shell.composer.read(cx).text(cx))
}

#[gpui_kit::test]
fn selected_lines_become_a_pill_and_the_box_takes_the_keyboard(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    select(cx);
    cx.simulate_keystrokes("ctrl-shift-l");
    draw(cx);
    assert_eq!(boxed(&shell, cx), "@terminal-text:1 ");
    cx.simulate_input("why");
    draw(cx);
    assert_eq!(boxed(&shell, cx), "@terminal-text:1 why", "typing goes on in the box");

    // From the right-click menu: Copy, Paste, Add to message.
    select(cx);
    let at = cx.debug_bounds("vt").expect("the terminal").center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    draw(cx);
    cx.simulate_keystrokes("down down down enter");
    draw(cx);
    cx.simulate_input(" now");
    draw(cx);
    assert_eq!(boxed(&shell, cx), "@terminal-text:1 why @terminal-text:2  now");
}
