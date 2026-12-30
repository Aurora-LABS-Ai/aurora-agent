//! One step of a card. Every step has the same parts, whatever the tool: mark,
//! icon, title, short detail, and its result under it when the reader opens it.

use std::cell::RefCell;
use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{icon, Name};
use gpui_kit::component::shimmer::{ShimmerStyle, ShimmerText};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::follow::Scroll;
use super::file_mark::file_mark;
use super::header::{argument, names, title, worked};
use super::model::Call;
use super::outcome::{said, Outcome};
use super::tool_marks::tool_icon;
use crate::motion::{InRoom, Unfold, Whole};
use super::viewport::{note_row, Child, TakeOver, Viewport};

/// A step quicker than this does not say how long it took.
const WORTH_SAYING_MS: i64 = 1_000;

/// Opens or closes the step or thought with this id.
pub(crate) type Toggle = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[derive(Clone)]
pub(crate) enum Mark {
    Running,
    Done,
    Failed,
    /// Its command goes on in the background: a ring, open where a tick would
    /// say that it is over.
    Away,
    None,
}

/// What one line of a step shows.
pub(crate) struct Line {
    pub id: String,
    pub mark: Mark,
    pub icon: Name,
    pub title: SharedString,
    /// Being written now.
    pub live: bool,
    pub detail: String,
    /// The one file a read or an edit is about: its mark stands before the name.
    pub file: Option<String>,
    /// The files of an edit of several: each is named, its mark before it.
    pub files: Vec<String>,
    /// What it came to: "+42 −3", "31 matches · 4 files".
    pub outcome: Option<Outcome>,
    /// How long it has run, or took: "14s".
    pub time: Option<String>,
    /// It ended a moment ago: what it came to arrives softly.
    pub fresh: bool,
    /// A control of its own at the end of the line ("Run in background").
    pub action: Option<AnyElement>,
    /// Drawn where the icon is: the server's mark on an MCP call.
    pub tile: Option<AnyElement>,
}

/// The result of an opened step.
pub(crate) struct Opened {
    /// Drawn above the scrolling box, so it stays. A long one (a command that
    /// writes a whole script) scrolls inside a box of its own.
    pub head: Option<AnyElement>,
    pub head_scroll: Rc<RefCell<Scroll>>,
    pub body: AnyElement,
    /// Over the body's top right corner; the body scrolls under it.
    pub corner: Option<AnyElement>,
    pub scroll: Rc<RefCell<Scroll>>,
    pub take_over: Option<TakeOver>,
    /// Stands on the conversation without a box: a picture has edges of its own,
    /// and a box as wide as the row is mostly empty around it.
    pub bare: bool,
    /// While it opens or folds.
    pub unfold: Option<Rc<RefCell<Unfold>>>,
}

impl Opened {
    /// Folding away it is still drawn, but the row is closed.
    pub fn is_open(&self) -> bool {
        self.unfold.as_ref().is_none_or(|unfold| unfold.borrow().is_open())
    }
}

/// What stands under a row, in the room it has as it opens or folds.
pub(crate) fn unfolding(
    under: impl IntoElement,
    unfold: Option<Rc<RefCell<Unfold>>>,
    width: Pixels,
    cx: &App,
) -> AnyElement {
    // Its own air is part of what opens.
    let child = div().w(width).child(under).into_any_element();
    let still = theme::get(cx).reduce_motion;
    match unfold {
        Some(room) => InRoom { child, room, width, still }.into_any_element(),
        None => InRoom { child, room: Rc::new(RefCell::new(Whole)), width, still }.into_any_element(),
    }
}

/// `element` comes up out of nothing, once, when what it says is new.
fn arriving(element: Div, name: String, fresh: bool, cx: &App) -> AnyElement {
    if !fresh || theme::get(cx).reduce_motion {
        return element.into_any_element();
    }
    element
        .with_animation(
            SharedString::from(name),
            Animation::new(theme::motion::SLOW).with_easing(|t| theme::motion::OUT.at(t)),
            |element, t| element.opacity(t),
        )
        .into_any_element()
}

pub(crate) fn call_line(call: &Call) -> Line {
    let said = said(call);
    Line {
        id: call.id.clone(),
        mark: if call.running {
            Mark::Running
        } else if call.failed {
            Mark::Failed
        } else {
            Mark::Done
        },
        icon: tool_icon(&call.tool),
        title: title(call).into(),
        live: false,
        detail: said.detail,
        file: one_file(call).filter(|_| said.files.is_empty()),
        files: said.files,
        outcome: said.outcome,
        // An MCP call says it among its own words (`TranscriptView::lane`).
        time: call
            .started_ms
            .zip(call.ended_ms)
            .map(|(from, to)| to - from)
            .filter(|took| *took >= WORTH_SAYING_MS && !call.tool.starts_with("mcp_"))
            .map(worked),
        fresh: false,
        action: None,
        tile: None,
    }
}

/// The path a read or an edit row names.
fn one_file(call: &Call) -> Option<String> {
    let reads_or_writes = matches!(
        call.tool.as_str(),
        "file_read" | "file_write" | "file_create" | "file_edit" | "file_patch" | "search_replace"
    );
    reads_or_writes
        .then(|| argument(&call.args, "path").or_else(|| argument(&call.args, "file_path")))
        .flatten()
        .filter(|path| !path.is_empty())
}

/// Up to three names stand on the row; of more, two and how many are left.
fn named(files: usize) -> usize {
    if files <= 3 { files } else { 2 }
}

/// The files of one edit, side by side. In a narrow window each gives up some
/// of its name, and none leaves the row.
fn file_names(files: &[String], cx: &App) -> Div {
    let t = theme::get(cx);
    let shown = named(files.len());
    let more = files.len() - shown;
    div()
        .flex()
        .items_center()
        .min_w_0()
        .gap(t.space.s2)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_muted)
        .children(files.iter().zip(names(files)).take(shown).map(|(path, name)| {
            div()
                .debug_selector({
                    let name = name.clone();
                    move || format!("step-file-{name}")
                })
                .flex()
                .flex_initial()
                .items_center()
                .min_w_0()
                .gap(t.space.s1h)
                .child(file_mark(path, None))
                .child(div().min_w_0().truncate().child(name))
        }))
        .children((more > 0).then(|| {
            div().flex_none().text_color(t.color.text_subtle).child(format!("+{more} more"))
        }))
}

/// Words with the light passing over them, while something is being written.
pub(crate) fn live_words(id: &str, words: SharedString, cx: &App) -> impl IntoElement {
    ShimmerText::new(words)
        .id(SharedString::from(format!("shimmer:{id}")))
        .with_shimmer_style(
            ShimmerStyle::new()
                .duration(theme::motion::SHIMMER)
                .highlight_color(theme::get(cx).color.text),
        )
}

/// The line, and under it the opened result. `width` is the step's own width.
pub(crate) fn step(
    line: Line,
    opened: Option<Opened>,
    width: Pixels,
    toggle: Toggle,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let (color, space, control, radius) = (t.color, t.space, t.control, t.radius);
    let failed = matches!(line.mark, Mark::Failed);
    let open = opened.as_ref().is_some_and(Opened::is_open);
    let id = line.id.clone();
    let fresh = line.fresh;

    let mark = div()
        .size(theme::icon::LG)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .map(|this| match line.mark {
            Mark::Running => this.child(Spinner::new().xsmall().color(color.accent)),
            Mark::Done => this.child(
                icon(Name::CheckBold)
                    .size(theme::icon::MD)
                    .text_color(color.added_quiet),
            ),
            Mark::Failed => this.child(
                icon(Name::CloseBold)
                    .size(theme::icon::MD)
                    .text_color(color.removed),
            ),
            Mark::Away => this.child(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("step-away-{id}")
                    })
                    .size(theme::icon::SM * 0.7)
                    .rounded(radius.pill)
                    .border(theme::stroke::HAIRLINE * 1.5)
                    .border_color(color.accent),
            ),
            Mark::None => this,
        });
    let mark = arriving(mark, format!("mark:{id}"), fresh, cx);

    let head = div()
        .id(SharedString::from(format!("step:{id}")))
        .debug_selector({
            let id = id.clone();
            move || format!("step-{id}")
        })
        .relative()
        .children(opened.as_ref().map(|opened| note_row(&opened.scroll)))
        .flex()
        .items_center()
        .gap(space.s2)
        .w(width)
        .h(control.md.height)
        .px(space.s1)
        .rounded(radius.sm)
        .text_role(Role::Name, cx)
        .text_color(color.text_muted)
        .cursor_pointer()
        .hover(|this| this.bg(color.hover))
        .active(|this| this.bg(color.press))
        .child(mark)
        .child(line.tile.unwrap_or_else(|| {
            aurora_ui::tool_mark(line.icon, cx)
                .size(theme::icon::LG)
                .text_color(color.text_muted)
                .into_any_element()
        }))
        // A tool's name is short and keeps its room (the detail takes what is
        // left of it), but a background command's ending is named by the whole
        // command and has to end where the row does.
        .child(
            div()
                .debug_selector({
                    let id = id.clone();
                    move || format!("step-title-{id}")
                })
                .flex_initial()
                .min_w_0()
                .truncate()
                .font_weight(t.roles.get(Role::Name).weight)
                .text_color(if failed { color.text_muted } else { color.text })
                .map(|this| {
                    if line.live {
                        this.child(live_words(&id, line.title.clone(), cx))
                    } else {
                        this.child(line.title.clone())
                    }
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(space.s1h)
                .children(line.file.as_deref().map(|path| file_mark(path, None)))
                .children((!line.files.is_empty()).then(|| file_names(&line.files, cx)))
                .children((!line.detail.is_empty()).then(|| {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_role(Role::Quiet, cx)
                        .text_color(color.text_muted)
                        .child(line.detail)
                }))
                .children(line.outcome.map(|outcome| {
                    let words = div()
                        .debug_selector({
                            let id = id.clone();
                            move || format!("step-outcome-{id}")
                        })
                        .flex_none()
                        .flex()
                        .gap(space.s1)
                        .text_role(Role::Quiet, cx);
                    let words = match outcome {
                        Outcome::Lines(added, removed) => words
                            .when(added > 0, |this| {
                                this.child(div().text_color(color.added).child(format!("+{added}")))
                            })
                            .when(removed > 0, |this| {
                                this.child(div().text_color(color.removed).child(format!("\u{2212}{removed}")))
                            }),
                        Outcome::Words(text) => words.text_color(color.text_subtle).child(text),
                    };
                    arriving(words, format!("outcome:{id}"), fresh, cx)
                })),
        )
        .children(line.time.map(|time| {
            let words = div()
                .debug_selector({
                    let id = id.clone();
                    move || format!("step-time-{id}")
                })
                .flex_none()
                .text_role(Role::Label, cx)
                .text_color(color.text_subtle)
                .child(time);
            arriving(words, format!("time:{id}"), fresh, cx)
        }))
        .children(line.action)
        .child(
            aurora_ui::chevron(SharedString::from(format!("arrow:{id}")), open).text_color(color.text_subtle),
        )
        .on_click({
            let id = id.clone();
            move |_, window, cx| toggle(&id, window, cx)
        });

    div()
        .flex()
        .flex_col()
        .w(width)
        .child(head)
        .when_some(opened, |this, opened| {
            let border = theme::stroke::HAIRLINE;
            let bare = opened.bare;
            let inner = width - space.s6 - if bare { px(0.0) } else { border * 2.0 };
            let body = div()
                .debug_selector({
                    let id = id.clone();
                    move || format!("result-text-{id}")
                })
                .w_full()
                .child(opened.body)
                .into_any_element();
            let unfold = opened.unfold.clone();
            this.child(unfolding(
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("result-{id}")
                    })
                    .ml(space.s6)
                    .mt(space.s1)
                    .when(!bare, |this| {
                        this.border(border)
                            .border_color(color.card_line)
                            .rounded(radius.md)
                            .bg(color.card)
                    })
                    .overflow_hidden()
                    .when_some(opened.head, |this, head| {
                        let words = div()
                            .debug_selector({
                                let id = id.clone();
                                move || format!("result-head-text-{id}")
                            })
                            .w_full()
                            .child(head)
                            .into_any_element();
                        this.child(
                            div()
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("result-head-{id}")
                                })
                                .border_b(border)
                                .border_color(color.card_line)
                                .child(Viewport {
                                    children: vec![Child {
                                        id: id.clone(),
                                        element: words,
                                    }],
                                    own: 1,
                                    line: color.transparent,
                                    both_sides: false,
                                    scroll: opened.head_scroll,
                                    width: inner,
                                    limit: theme::BLOCK_HEAD_MAX_HEIGHT,
                                    padding: Edges {
                                        top: space.s1,
                                        right: space.s2,
                                        bottom: space.s1,
                                        left: space.s2,
                                    },
                                    gap: px(0.0),
                                    wheel: true,
                                    fold: None,
                                    closed: false,
                                    backdrop: color.card,
                                    take_over: opened.take_over.clone(),
                                }),
                        )
                    })
                    .child(div().relative().w_full().child(Viewport {
                        children: vec![Child {
                            id: id.clone(),
                            element: body,
                        }],
                        own: 1,
                        line: color.transparent,
                        both_sides: false,
                        scroll: opened.scroll,
                        width: inner,
                        limit: theme::BLOCK_MAX_HEIGHT,
                        padding: if bare {
                            Edges { bottom: space.s2, ..Edges::all(px(0.0)) }
                        } else {
                            Edges::all(space.s2)
                        },
                        gap: px(0.0),
                        wheel: true,
                        fold: None,
                        closed: false,
                        backdrop: if bare { color.conversation } else { color.card },
                        take_over: opened.take_over,
                    })
                    // Opaque: no line shows through it as it passes under.
                    .children(opened.corner.map(|corner| {
                        div()
                            .absolute()
                            .top(space.s1)
                            .right(space.s2)
                            .rounded(radius.sm)
                            .bg(color.card)
                            .child(corner)
                    }))),
                unfold,
                width,
                cx,
            ))
        })
        .into_any_element()
}
