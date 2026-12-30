//! What an open file shows while the agent edits it. The coming text is drawn
//! in a second, read-only editor over the file's own, so nothing half-written
//! is ever in the text that gets saved, the cursor and undo history are not
//! touched, and a failed edit is taken back by dropping it. Afterwards the
//! lines the agent changed are marked.

use gpui_kit::component::input::{
    EditorState, GutterDecoration, GutterDecorationCollection, Rope, RopeExt as _,
};
use gpui_kit::*;

use super::{Content, Document};
use crate::changes::{self, Kind};
use crate::{apply, partial};
use aurora_theme as theme;

/// One bar beside each run of changed lines.
pub(super) fn gutter(
    rope: &Rope,
    changed: Vec<(std::ops::Range<usize>, Kind)>,
    cx: &App,
) -> Vec<GutterDecoration> {
    let colors = theme::get(cx).color;
    changed
        .into_iter()
        .map(|(rows, kind)| {
            let start = rope.line_start_offset(rows.start);
            let (range, color) = match kind {
                Kind::Added => (start..rope.line_end_offset(rows.end - 1), colors.added),
                Kind::Changed => (start..rope.line_end_offset(rows.end - 1), colors.warning),
                Kind::Removed => (start..start, colors.removed),
            };
            GutterDecoration::new(range).with_color(color)
        })
        .collect()
}

pub struct Preview {
    pub tool: String,
    pub turn: String,
    pub editor: Entity<EditorState>,
}

#[derive(Default)]
pub struct Agent {
    pub preview: Option<Preview>,
    /// The text before the edit now running, until its marks are drawn.
    before: Option<(String, Rope)>,
    marks: Option<GutterDecorationCollection>,
}

impl Document {
    /// A `file_write` or `file_edit` call of this file, with as much of its
    /// arguments as has arrived. A file with unsaved changes is left alone.
    pub(crate) fn agent_writing(
        &mut self,
        turn: &str,
        tool: &str,
        name: &str,
        arguments: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dirty = self.dirty;
        let Content::Text(text) = &self.content else {
            return;
        };
        if dirty {
            return;
        }
        if self.agent.before.as_ref().is_none_or(|(id, _)| id != tool) {
            self.agent.before = Some((tool.to_string(), text.saved.clone()));
        }
        let Some((_, before)) = &self.agent.before else {
            return;
        };
        let original = before.to_string();
        let Some(coming) = partial::result(name, arguments, &original) else {
            return;
        };
        // Show the end of what is being written.
        let end = apply::difference(&original, &coming).map_or(0, |(_, new)| new.end);
        let editor = match &self.agent.preview {
            Some(preview) if preview.tool == tool => {
                let editor = preview.editor.clone();
                editor.update(cx, |state, cx| apply::replace_text(state, &coming, window, cx));
                editor
            }
            _ => {
                let indent = text.indent;
                self.new_editor(coming, indent, window, cx)
            }
        };
        editor.update(cx, |state, cx| {
            let at = state.text().offset_to_position(end.min(state.text().len()));
            state.set_cursor_position(at, window, cx);
        });
        self.agent.preview = Some(Preview {
            tool: tool.to_string(),
            turn: turn.to_string(),
            editor,
        });
        cx.notify();
    }

    /// The call ended. A failed one is forgotten with everything shown for it.
    pub(crate) fn agent_finished(&mut self, tool: &str, failed: bool, cx: &mut Context<Self>) {
        if self.agent.preview.as_ref().is_some_and(|p| p.tool == tool) {
            self.agent.preview = None;
            cx.notify();
        }
        if failed && self.agent.before.as_ref().is_some_and(|(id, _)| id == tool) {
            self.agent.before = None;
        }
    }

    /// The turn ended or its reply was thrown away: no preview outlives it.
    pub(crate) fn agent_stopped(&mut self, turn: &str, cx: &mut Context<Self>) {
        if self.agent.preview.as_ref().is_some_and(|p| p.turn == turn) {
            self.agent.preview = None;
            self.agent.before = None;
            cx.notify();
        }
    }

    /// The tool wrote the file.
    pub(crate) fn agent_wrote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.preview = None;
        self.check_disk(window, cx);
        self.mark_agent(cx);
        cx.notify();
    }

    /// Mark the lines that differ from the text before the agent's edit, once
    /// that edit has reached the editor.
    pub(super) fn mark_agent(&mut self, cx: &mut Context<Self>) {
        if self.dirty {
            return;
        }
        let (Content::Text(text), Some((_, before))) = (&self.content, &self.agent.before) else {
            return;
        };
        let rope = text.editor.read(cx).text().clone();
        let changed = changes::lines(&before.to_string(), &rope.to_string());
        if changed.is_empty() {
            return;
        }
        let marks = gutter(&rope, changed, cx);
        match &self.agent.marks {
            Some(collection) => collection.set(marks, cx),
            None => {
                self.agent.marks = Some(text.editor.clone().update(cx, |state, cx| {
                    state.create_gutter_decorations_collection(marks, cx)
                }));
            }
        }
        self.agent.before = None;
    }

    /// The rows marked as the agent's, for tests.
    #[cfg(test)]
    pub(crate) fn marked_rows(&self, cx: &App) -> Vec<usize> {
        let (Content::Text(text), Some(marks)) = (&self.content, &self.agent.marks) else {
            return Vec::new();
        };
        let rope = text.editor.read(cx).text().clone();
        marks
            .get_ranges(cx)
            .into_iter()
            .map(|r| rope.offset_to_position(r.start).line as usize)
            .collect()
    }
}
