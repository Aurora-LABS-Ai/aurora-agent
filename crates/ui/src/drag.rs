//! Files being dragged inside the window: a row of the Files tree onto the
//! message box. (Files dragged from Explorer arrive as GPUI's `ExternalPaths`.)
//!
//! ```ignore
//! // the source
//! row.on_drag(ui::DragPaths::new([path]), |drag, _, _, cx| drag.preview(cx))
//! // the target
//! target.on_drop(cx.listener(|this, drag: &ui::DragPaths, window, cx| ..))
//! ```

use std::path::PathBuf;

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::*;

#[derive(Clone, Debug)]
pub struct DragPaths {
    pub paths: Vec<PathBuf>,
}

impl DragPaths {
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            paths: paths.into_iter().collect(),
        }
    }

    /// What follows the pointer: the first name, and how many more.
    pub fn preview(&self, cx: &mut App) -> Entity<DragPreview> {
        let first = self
            .paths
            .first()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let words = match self.paths.len() {
            0 | 1 => first,
            count => format!("{first} + {}", count - 1),
        };
        cx.new(|_| DragPreview(words.into()))
    }
}

pub struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .px(t.space.s2)
            .py(t.space.s1)
            .rounded(t.radius.md)
            .bg(t.color.popover)
            .shadow(t.shadow.float.clone())
            .text_role(Role::Name, cx)
            .font_features(theme::font_features())
            .text_color(t.color.text)
            .child(crate::label(self.0.clone()))
    }
}
