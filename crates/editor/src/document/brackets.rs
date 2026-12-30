//! Bracket pair colours, taken from the code colours of the theme.

use std::time::Duration;

use gpui_kit::component::input::TextDecorationCollection;
use gpui_kit::component::input::TextDecoration;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use super::{Content, Document};
use crate::{brackets, paths};

/// Past this size brackets stay the colour of the text.
const LARGE: usize = 1024 * 1024;
const SETTLE: Duration = Duration::from_millis(150); // theme-exempt: not motion
/// The code colours used in turn, as the names of the theme's syntax styles.
const COLORS: [&str; 3] = ["number", "keyword", "function"];

#[derive(Default)]
pub struct Brackets {
    colored: Option<TextDecorationCollection>,
    task: Option<Task<()>>,
}

impl Document {
    pub(super) fn color_brackets(&mut self, after: bool, cx: &mut Context<Self>) {
        let wait = if after { SETTLE } else { Duration::ZERO };
        self.brackets.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| this.color_brackets_now(cx));
        }));
    }

    fn color_brackets_now(&mut self, cx: &mut Context<Self>) {
        let Content::Text(text) = &self.content else {
            return;
        };
        let rope = text.editor.read(cx).text().clone();
        let (language, _) = paths::language(&self.path);
        let found = if rope.len() <= LARGE {
            brackets::pairs(&rope.to_string(), &language)
        } else {
            Vec::new()
        };
        let styles: Vec<HighlightStyle> = COLORS
            .iter()
            .filter_map(|name| cx.theme().highlight_theme.style.syntax.style(name))
            .collect();
        if styles.is_empty() {
            return;
        }
        let colored: Vec<TextDecoration> = found
            .into_iter()
            .map(|(at, depth)| TextDecoration::new(at..at + 1, styles[depth % styles.len()]))
            .collect();
        match &self.brackets.colored {
            Some(collection) => collection.set(colored, cx),
            None => {
                self.brackets.colored = Some(text.editor.clone().update(cx, |state, cx| {
                    state.create_decorations_collection(colored, cx)
                }));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn colored_brackets(&self, cx: &App) -> usize {
        self.brackets
            .colored
            .as_ref()
            .map_or(0, |c| c.get_ranges(cx).len())
    }
}
