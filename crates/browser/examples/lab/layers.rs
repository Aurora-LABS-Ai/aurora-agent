//! The Kit's own menu, tooltip and dialog over the page (`--layers`), one
//! state at a time so each can be captured; `state.txt` names the current one.
use super::driver::{sleep, Driver};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::path::Path;

async fn hold(data: &Path, name: &str, cx: &mut AsyncApp) {
    sleep(cx, 900).await;
    let _ = std::fs::write(data.join("state.txt"), name);
    sleep(cx, 1500).await;
}

pub async fn run(d: &mut Driver, data: &Path, cx: &mut AsyncApp) {
    hold(data, "plain", cx).await;

    let link = d.at(cx, "link", 0.5).await;
    d.mouse(cx, MouseButton::Right, link, 1).await;
    hold(data, "menu", cx).await;
    let rows = cx.update(|cx| d.surface.read(cx).menu_rows());
    d.check("menu over the page", !rows.is_empty(), format!("{rows:?}"));
    d.key(cx, "escape").await;

    // The tooltip's button is in the header, at the window's left.
    let trigger = point(px(40.), px(26.)); // theme-exempt: where the test hovers, nothing drawn
    d.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position: trigger, pressed_button: None, modifiers: Modifiers::default() }));
    hold(data, "tooltip", cx).await;
    d.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position: link, pressed_button: None, modifiers: Modifiers::default() }));

    let _ = cx.update_window(d.window, |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("A real Kit dialog").centered().child("It dims the page and sits on top of it.")
        });
    });
    hold(data, "dialog", cx).await;
    let open = cx.update_window(d.window, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false);
    d.check("dialog over the page", open, open);
    let _ = std::fs::write(data.join("state.txt"), "done");
}
