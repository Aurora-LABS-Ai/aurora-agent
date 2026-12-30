//! Today's file and folder marks beside a path in the chat (`FileIcons.tsx`).

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

/// The mark for `path`, at the size of a row's words. `folder` says it is one,
/// and whether it is drawn open. It takes no more room than the words do.
pub(crate) fn file_mark(path: &str, folder: Option<bool>) -> Div {
    let icon = match folder {
        Some(open) => ui::folder_icon(path.to_string(), open),
        None => ui::file_icon(path.to_string()),
    };
    let name = path.to_string();
    div()
        .flex_none()
        .debug_selector(move || format!("file-mark-{name}"))
        .child(icon.size(theme::icon::SM))
}

/// A path on a line of its own, its mark before it.
pub(crate) fn file_line(path: &str, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme::get(cx).space.s1h)
        .min_w_0()
        .child(file_mark(path, None))
        .child(div().min_w_0().truncate().child(path.to_string()))
}
