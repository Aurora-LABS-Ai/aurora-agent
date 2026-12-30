//! The drawn parts, and the one call the transcript makes.

mod blocks;
mod controls;
mod diagram;
mod parts;
mod plot;
mod report;
mod steps;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashMap;
use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use crate::lang::model::{NodeAt, Page, Part};
use crate::{fallback, lang, Kind};

/// Draws one short run of inline Markdown. Its colour is set around it.
pub type Inline = Rc<dyn Fn(&str, &mut Window, &mut App) -> AnyElement>;

/// What the reader has done to one block. Kept while the block is on screen.
#[derive(Default)]
pub(crate) struct State {
    /// Live inputs that were moved, by name.
    pub values: HashMap<String, f64>,
    /// The chosen tab, by part.
    pub tabs: HashMap<String, usize>,
    /// Sections opened or closed, by part.
    pub open: HashMap<String, bool>,
    /// The diagram node picked, by part.
    pub node: Option<(String, NodeAt)>,
    /// The grid row picked, by part.
    pub row: Option<(String, usize)>,
    /// The plot sample pointed at, by part.
    pub at: Option<(String, usize)>,
    /// What was set on an `aurora-report`.
    pub report: report::ReportState,
    /// The page last read, and what it was read from.
    read: Option<(Source, Rc<Page>)>,
}

#[derive(PartialEq)]
struct Source {
    text: String,
    closed: bool,
    values: Vec<(String, u64)>,
}

impl State {
    fn page(&mut self, source: &str, closed: bool) -> Rc<Page> {
        let mut values: Vec<(String, u64)> = self
            .values
            .iter()
            .map(|(k, v)| (k.clone(), v.to_bits()))
            .collect();
        values.sort();
        let asked = Source {
            text: source.to_string(),
            closed,
            values,
        };
        if let Some((from, page)) = &self.read {
            if *from == asked {
                return page.clone();
            }
        }
        let page = Rc::new(lang::parse_ui(source, closed, &self.values));
        self.read = Some((asked, page.clone()));
        page
    }
}

/// Every block's state, so a block scrolled out of a long chat and back is as
/// the reader left it.
#[derive(Default)]
struct Kept(HashMap<ElementId, Entity<State>>);

impl Global for Kept {}

fn state_of(id: &ElementId, cx: &mut App) -> Entity<State> {
    if let Some(state) = cx.default_global::<Kept>().0.get(id) {
        return state.clone();
    }
    let state = cx.new(|_| State::default());
    cx.default_global::<Kept>()
        .0
        .insert(id.clone(), state.clone());
    state
}

/// What every part is drawn with.
#[derive(Clone)]
pub(crate) struct Draw {
    pub state: Entity<State>,
    pub inline: Inline,
    /// The room this part has.
    pub width: Pixels,
}

impl Draw {
    /// Too little room to sit things side by side.
    pub fn narrow(&self) -> bool {
        self.width < theme::COLUMN_WIDTH * 0.65
    }

    pub fn with_width(&self, width: Pixels) -> Self {
        Draw {
            width,
            ..self.clone()
        }
    }

    /// Change what the reader has done, and draw again.
    pub fn change(&self, cx: &mut App, change: impl FnOnce(&mut State)) {
        self.state.update(cx, |state, _| change(state));
        cx.refresh_windows();
    }
}

/// One part of a page.
pub(crate) fn part(draw: &Draw, part: &Part, window: &mut Window, cx: &mut App) -> AnyElement {
    parts::part(draw, part, window, cx)
}

/// Draw one fenced block. `id` names this block among all chats and must not
/// change: what the reader sets (sliders, tabs, open sections) is kept under it
/// until Aurora closes.
#[allow(clippy::too_many_arguments)]
pub fn view(
    id: impl Into<ElementId>,
    language: &str,
    source: &str,
    streaming: bool,
    width: Pixels,
    inline: &Inline,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let state = state_of(&id, cx);
    let draw = Draw {
        state: state.clone(),
        inline: inline.clone(),
        width,
    };
    let closed = !streaming;
    let t = theme::get(cx).clone();
    let body = div()
        .id(id)
        .flex()
        .flex_col()
        .w_full()
        .gap(t.space.s4)
        .text_role(Role::Name, cx)
        .text_color(t.color.text);

    let (content, problems, nothing) = if language == lang::LANGUAGE {
        let page = state.update(cx, |state, _| state.page(source, closed));
        let content: Vec<AnyElement> = page
            .parts
            .iter()
            .map(|p| part(&draw, p, window, cx))
            .collect();
        (content, page.problems.clone(), page.parts.is_empty())
    } else if Kind::of_language(language) == Some(Kind::Report) {
        // A report may be large: read once per change, not once per frame.
        let read = state.update(cx, |state, _| state.report.read(source, closed));
        let content: Vec<AnyElement> = read
            .report
            .iter()
            .map(|r| report::report(&draw, r, window, cx))
            .collect();
        (content, read.problems.clone(), read.report.is_none())
    } else {
        let Some(kind) = Kind::of_language(language) else {
            return ui::inline_error(format!("\"{language}\" is not a layout."), cx)
                .into_any_element();
        };
        let block = crate::parse_kind(kind, source, closed);
        let empty = block.is_empty();
        let content = if empty {
            Vec::new()
        } else {
            vec![blocks::block(&draw, "block", &block, window, cx)]
        };
        (content, block.problems, empty)
    };

    let note = |text: String, cx: &App| {
        div()
            .text_role(Role::Help, cx)
            .text_color(t.color.text_subtle)
            .child(text)
    };
    let mut body = body.children(content);
    // A finished report that is not JSON keeps its text on screen.
    if nothing && !streaming && Kind::of_language(language) == Some(Kind::Report) {
        body = body.child(
            div()
                .debug_selector(|| "report-source".into())
                .flex()
                .flex_col()
                .text_role(Role::Quiet, cx)
                .font_family(t.code_font.clone())
                .text_color(t.color.text_muted)
                .children(source.lines().map(|line| div().child(line.to_string()))),
        );
    }
    if nothing && streaming {
        body = body.child(note("Laying out…".into(), cx));
    } else if nothing && problems.is_empty() {
        // Never the raw fence: say there was nothing to lay out.
        body = body.child(note("This layout is empty.".into(), cx));
    }
    if !problems.is_empty() && !streaming {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(t.space.half)
                .child(note("Part of this layout could not be read:".into(), cx))
                .children(problems.into_iter().map(|p| note(fallback::plain(&p), cx))),
        );
    }
    body.into_any_element()
}
