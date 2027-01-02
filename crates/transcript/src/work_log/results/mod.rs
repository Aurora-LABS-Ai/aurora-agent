//! What an opened step shows, by tool. One file per kind; each returns a fixed
//! head (never scrolled) and the body that goes into the step's scrolling box,
//! so no view changes how the card moves. A result a view cannot read is shown
//! as its text.

mod answers;
mod arriving;
mod checklist;
mod command;
mod edit;
mod plain;
mod read;
mod search;
mod tree;
mod video;
mod web;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use aurora_theme as theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::model::Call;
use crate::diff::Heights;

/// The two parts of an opened result.
pub(crate) struct Shown {
    pub head: Option<AnyElement>,
    pub body: AnyElement,
}

/// Where an opened result stands in its scrolling box, for a view that makes
/// only what is near.
#[derive(Default)]
pub(crate) struct Place {
    /// The heights of the lines drawn before, file by file.
    pub files: Rc<RefCell<Vec<Heights>>>,
    /// The part in view, from the top of the result.
    pub seen: Range<f32>,
    /// The step's own width.
    pub width: Pixels,
}

/// What every view needs to draw with.
pub(crate) struct Draw<'a> {
    /// The id its selectable texts are made unique with.
    pub id: &'a str,
    pub place: &'a Place,
    pub cx: &'a App,
}

impl Draw<'_> {
    /// Selectable text under an id of its own.
    pub fn text(&self, part: impl std::fmt::Display, text: impl Into<SharedString>) -> AnyElement {
        let color = theme::get(self.cx).color;
        gpui_kit::base::SelectableText::new(
            SharedString::from(format!("result-{}-{part}", self.id)),
            text,
        )
        .selection_color(color.selection)
        .into_any_element()
    }

    /// The frame of a body: code face, the small size.
    pub fn block(&self) -> Div {
        let t = theme::get(self.cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .font_family(t.code_font.clone())
            .text_size(t.roles.get(theme::Role::Quiet).size)
            .line_height(relative(theme::LINE_BODY))
            .text_color(t.color.text_muted)
    }

    /// A small muted line: a count, a note.
    pub fn note(&self, text: impl Into<SharedString>) -> Div {
        let t = theme::get(self.cx);
        div()
            .text_size(t.roles.get(theme::Role::Label).size)
            .text_color(t.color.text_subtle)
            .child(text.into())
    }
}

/// At most this many lines of one result are drawn.
pub(crate) const MAX_LINES: usize = 600;

/// The last lines of a long text, and how many were left out.
pub(crate) fn tail(text: &str) -> (&str, usize) {
    let count = text.lines().count();
    if count <= MAX_LINES {
        return (text, 0);
    }
    let skip = count - MAX_LINES;
    let at = text
        .match_indices('\n')
        .nth(skip - 1)
        .map_or(0, |(at, _)| at + 1);
    (&text[at..], skip)
}

/// The first lines of a long text, and how many were left out.
pub(crate) fn head_of(text: &str) -> (&str, usize) {
    match text.match_indices('\n').nth(MAX_LINES - 1) {
        Some((at, _)) => (&text[..at], text[at + 1..].lines().count()),
        None => (text, 0),
    }
}

pub(crate) fn json(text: Option<&str>) -> Option<Value> {
    serde_json::from_str(text?.trim()).ok()
}

pub(crate) fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|s| !s.is_empty())
}

/// The lines a call added and removed, as its diff shows them.
pub(crate) fn line_counts(call: &Call) -> (usize, usize) {
    edit::line_counts(call)
}

/// What stands in the corner over a result and does not scroll with it.
pub(crate) fn corner(call: &Call) -> Option<AnyElement> {
    match call.tool.as_str() {
        "shell_execute" | "shell_spawn" | "shell_read_output" => {
            command::copy_output(call).map(IntoElement::into_any_element)
        }
        _ => None,
    }
}

/// The view for a call, or its plain text.
pub(crate) fn show(call: &Call, place: &Place, cx: &App) -> Shown {
    let draw = Draw { id: &call.id, place, cx };
    let shown = match call.tool.as_str() {
        "shell_execute" | "shell_spawn" | "shell_read_output" => command::show(call, &draw),
        "file_edit" | "file_write" | "file_patch" | "search_replace" | "multi_search_replace" => {
            edit::show(call, &draw)
        }
        "file_read" | "multi_file_read" => read::show(call, &draw),
        "grep" | "glob" => search::show(call, &draw),
        "TaskCreate" | "TaskUpdate" | "TaskList" => checklist::show(call, &draw),
        "auroro_websearch" => web::show(call, &draw),
        "generate_video" => video::show(call, &draw),
        "workspace_tree" => tree::show(call, &draw),
        _ => None,
    };
    let shown = shown.unwrap_or_else(|| plain::show(call, &draw));
    // A failure keeps its own words above whatever the view could draw.
    let t = theme::get(cx);
    let failure = call.error.as_deref().filter(|e| !e.is_empty()).map(|error| {
        draw.block()
            .text_color(t.color.removed)
            .child(draw.text("error", error.to_string()))
    });
    Shown {
        head: shown.head,
        body: div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space.s1)
            .when_some(failure, |this, failure| this.child(failure))
            .child(shown.body)
            .into_any_element(),
    }
}
