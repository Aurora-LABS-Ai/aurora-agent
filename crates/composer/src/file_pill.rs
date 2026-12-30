//! A pill in the box, drawn as Aurora's own (`ui::pill_with`) and not as the
//! input's token, which can take neither a file icon nor a coloured tag.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::InlineTokenContext;
use gpui_kit::{div, AnyElement, App, Div, InteractiveElement as _, IntoElement as _, ParentElement as _};

/// The path a `file:` or `dir:` pill stands for, and whether it is a folder.
pub(crate) fn path_of(id: &str) -> Option<(&str, bool)> {
    id.strip_prefix("file:")
        .map(|path| (path, false))
        .or_else(|| id.strip_prefix("dir:").map(|path| (path, true)))
}

/// One line tall, as wide as its label: the pill a sent message shows too.
pub(crate) fn render(context: &InlineTokenContext, icon: AnyElement, cx: &App) -> Div {
    ui::pill_with(
        icon,
        context.token().label(),
        context.line_height(),
        context.available_width(),
        context.is_selected(),
        cx,
    )
}

/// The file icon of a `file:` or `dir:` pill.
pub(crate) fn icon(path: &str, folder: bool) -> AnyElement {
    let icon = if folder { ui::folder_icon(path.to_string(), false) } else { ui::file_icon(path.to_string()) };
    let selector = format!("pill-icon-{path}");
    div().debug_selector(move || selector).child(icon.size(theme::icon::SM)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::path_of;

    #[test]
    fn only_file_and_folder_pills_are_paths() {
        assert_eq!(path_of("file:.aurora/style.md"), Some((".aurora/style.md", false)));
        assert_eq!(path_of("dir:C:/made-up/src"), Some(("C:/made-up/src", true)));
        for other in ["cmd:rule:style.md", "el:1", "term:3"] {
            assert_eq!(path_of(other), None, "{other}");
        }
    }
}
