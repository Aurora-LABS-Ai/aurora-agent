//! The card: a header and, under it, the turn's work.
//!
//! Four states, changed only by a click or by the turn ending: running and
//! closed (a window on the newest steps, a click opens it), running and open,
//! finished and closed (the header alone), finished and open.
//!
//! As today's `WorkLog.tsx`: while it runs, open and closed are the SAME box in
//! the same place on the newest step. Opening only hands the rows to the reader
//! (they can be clicked and scrolled); no height changes and nothing jumps. The
//! fold is the one height change: a click on a finished card, or a turn ending.
//!
//! The rows' text stands on the reply's own left edge and has its width, with
//! the spine in the margin to the left and the line and the scroll thumb in the
//! margin to the right. So a line written under the card, taken into it, or
//! left as the answer never moves sideways or wraps again.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::component::shimmer::{ShimmerStyle, ShimmerText};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;

use super::follow::Scroll;
use super::header::{worked, Speed};
use super::viewport::{Child, Fold, TakeOver, Viewport};

/// A click this soon after a card ended was aimed at the card as it ran.
const JUST_ENDED: std::time::Duration = theme::motion::SLOW.saturating_add(theme::motion::GLIDE);

/// What the view keeps for one card.
pub(crate) struct CardState {
    pub scroll: Rc<RefCell<Scroll>>,
    pub open: bool,
    /// Whether the card was running when last drawn.
    running: bool,
    /// The body that ran keeps its running height limit until it is closed.
    tall: bool,
    /// What is written under it is no longer its to draw; the card keeps the
    /// room it showed, so nothing on screen moves.
    pub detached: bool,
    held: Option<f32>,
    /// What stands around the running body in a full view: the card's title,
    /// its row's air and the air over the message box. `None` before the card
    /// was drawn once.
    pub around: Option<Pixels>,
    ended: Option<Instant>,
    /// The height change under way: what was on screen when it began, and when.
    fold: Option<(f32, f32, Instant)>,
}

impl CardState {
    pub fn new(running: bool, open: bool) -> Self {
        Self {
            scroll: Rc::new(RefCell::new(if running {
                Scroll::following()
            } else {
                Scroll::default()
            })),
            open,
            running,
            tall: running,
            detached: false,
            held: None,
            around: None,
            ended: None,
            fold: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    fn wanted(&self) -> bool {
        self.running || self.open
    }

    /// The height on screen now.
    fn drawn(&self) -> f32 {
        if self.wanted() || self.fold.is_some() {
            self.scroll.borrow().drawn
        } else {
            0.0
        }
    }

    /// Whether it is opening or closing now.
    pub fn is_folding(&self) -> bool {
        self.fold
            .is_some_and(|(_, _, since)| since.elapsed() < theme::motion::GLIDE)
    }

    /// How far the card has come in closing, eased; `None` when it is not.
    pub fn closing(&self) -> Option<f32> {
        let (_, _, since) = self.fold?;
        let along = since.elapsed().as_secs_f32() / theme::motion::GLIDE.as_secs_f32();
        (!self.open && along < 1.0).then(|| theme::motion::STANDARD.at(along))
    }

    fn start_fold(&mut self, height: f32) {
        let offset = self.scroll.borrow().drawn_offset;
        self.fold = Some((height, offset, Instant::now()));
    }

    /// What was written under the running card goes to the chat.
    pub fn detach(&mut self) {
        if self.detached {
            return;
        }
        let scroll = self.scroll.borrow();
        if scroll.below > 0.0 {
            self.detached = true;
            self.held = scroll.is_full().then(|| scroll.own_height());
        }
    }

    /// The turn (or a question) ended the card: a closed one folds, an open one
    /// stays exactly as the reader was watching it.
    pub fn settle(&mut self, running: bool, scale: f32, reduce_motion: bool) {
        if self.running == running {
            return;
        }
        if running {
            self.running = true;
            self.held = None;
            self.detached = false;
            self.ended = None;
            return;
        }
        self.detach();
        // What was written under it is the chat's now: the fold starts from
        // the card's own rows, or the page would hold those lines twice.
        let from = if self.detached {
            self.scroll.borrow().own_height()
        } else {
            self.drawn()
        };
        self.running = false;
        self.ended = Some(Instant::now());
        self.scroll.borrow_mut().set_following(false, scale);
        if !self.open && !reduce_motion {
            self.start_fold(from);
        }
    }

    /// A click on the title. It means what was on screen: a card that ended by
    /// itself a moment ago was still running when the reader pressed, so their
    /// click closes it and it stays closed.
    pub fn toggle(&mut self, running: bool, scale: f32, reduce_motion: bool) {
        self.settle(running, scale, reduce_motion);
        let just_ended = self.ended.is_some_and(|at| at.elapsed() < JUST_ENDED);
        self.ended = None;
        if just_ended && !self.open {
            return;
        }
        if self.running {
            // The same box either way: nothing folds and nothing jumps.
            self.open = !self.open;
            if !self.open {
                // Closed, it is a window on the newest steps again.
                self.scroll.borrow_mut().set_following(true, scale);
            }
            return;
        }
        let from = self.drawn();
        self.open = !self.open;
        if !self.open {
            self.held = None;
        }
        if !reduce_motion {
            self.start_fold(from);
        }
    }

    /// How far the height change has come, eased.
    fn folding(&mut self, window: &mut Window) -> Option<Fold> {
        let (height, offset, since) = self.fold?;
        let along = since.elapsed().as_secs_f32() / theme::motion::GLIDE.as_secs_f32();
        if along >= 1.0 {
            self.fold = None;
            return None;
        }
        window.request_animation_frame();
        Some(Fold {
            height,
            offset,
            along: theme::motion::STANDARD.at(along),
        })
    }
}

/// The header's words.
pub(crate) struct Header {
    pub running: bool,
    /// What it is doing now.
    pub doing: String,
    pub tally: String,
    /// The running clock or the finished span.
    pub spent_ms: Option<i64>,
    pub speed: Option<Speed>,
    pub steps: u32,
}

pub(crate) struct Card<'a> {
    pub key: &'a str,
    pub header: Header,
    pub state: &'a mut CardState,
    pub rows: Vec<Child>,
    /// What is written under the running card: it shares the card's room.
    pub below: Vec<Child>,
    pub width: Pixels,
    /// The chat view's height: a running card may fill it.
    pub view_height: Pixels,
    pub window_height: Pixels,
    pub take_over: TakeOver,
    pub toggle: Rc<dyn Fn(&mut Window, &mut App)>,
}

fn head(key: &str, header: &Header, open: bool, toggle: Rc<dyn Fn(&mut Window, &mut App)>, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    let (color, space, control, radius) = (t.color, t.space, t.control, t.radius);

    let lead = div()
        .size(theme::icon::LG)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .map(|this| {
            if header.running {
                this.child(Spinner::new().xsmall().color(color.accent))
            } else {
                this.child(
                    div()
                        .size(space.s1h)
                        .rounded(radius.pill)
                        .bg(color.added_quiet),
                )
            }
        });

    let what: AnyElement = if header.running {
        ShimmerText::new("Working")
            .id(SharedString::from(format!("working:{key}")))
            .with_shimmer_style(
                ShimmerStyle::new()
                    .duration(theme::motion::SHIMMER)
                    .highlight_color(color.text),
            )
            .into_any_element()
    } else {
        match header.spent_ms.filter(|&ms| ms >= 1000) {
            Some(ms) => format!("Worked {}", worked(ms)).into_any_element(),
            None => "Worked".into_any_element(),
        }
    };

    let speed = header.speed.map(Speed::words);
    let figures: Vec<String> = if header.running {
        [
            speed,
            (!header.tally.is_empty()).then(|| header.tally.clone()),
            header.spent_ms.map(worked),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        speed.into_iter().collect()
    };
    let middle = if header.running {
        header.doing.clone()
    } else {
        std::iter::once(header.tally.clone())
            .chain(figures.iter().cloned())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };

    div()
        .id(SharedString::from(format!("card-head:{key}")))
        .debug_selector({
            let key = key.to_string();
            move || format!("card-head-{key}")
        })
        .flex()
        .items_center()
        .gap(space.s2)
        .w_full()
        .h(control.md.height)
        .px(space.s1)
        .rounded(radius.sm)
        .text_role(Role::Name, cx)
        .cursor_pointer()
        .hover(|this| this.bg(color.hover))
        .active(|this| this.bg(color.press))
        .child(lead)
        .child(
            div()
                .flex_none()
                .font_weight(t.roles.get(Role::Section).weight)
                .child(what),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color.text_muted)
                .child(middle),
        )
        .when(header.running, |this| {
            this.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_role(Role::Label, cx)
                    .text_color(color.text_subtle)
                    .child(figures.join(" · ")),
            )
        })
        .child(
            aurora_ui::chevron(SharedString::from(format!("arrow:{key}")), open).text_color(color.text_subtle),
        )
        .on_click(move |_, window, cx| toggle(window, cx))
}

/// The same place without the spine: a line under the card, or no spine at all.
pub(crate) fn off_spine(element: AnyElement, width: Pixels, cx: &App) -> AnyElement {
    div()
        .w(gutter(cx) + width)
        .pl(gutter(cx))
        .child(element)
        .into_any_element()
}

/// The margin left of the rows' text, where the spine stands.
pub(crate) fn gutter(cx: &App) -> Pixels {
    theme::get(cx).space.s5
}

/// One row of a card on the spine: the line, the branch to it and its marker.
/// `width` is the text's; the spine stands in the margin before it.
pub(crate) fn on_spine(element: AnyElement, width: Pixels, last: bool, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let (space, color, radius) = (t.space, t.color, t.radius);
    let rail = space.s2;
    let line = div()
        .absolute()
        .top_0()
        .left(rail)
        .w(theme::stroke::HAIRLINE)
        .bg(color.border);
    let branch = div()
        .absolute()
        .left(rail)
        .top(space.s2)
        .w(space.s3)
        .h(space.s2)
        .border_l(theme::stroke::HAIRLINE)
        .border_b(theme::stroke::HAIRLINE)
        .border_color(color.border)
        .rounded_bl(radius.md);
    let marker = div()
        .absolute()
        .left(rail - space.s1h / 2.0)
        .top(space.s2h)
        .size(space.s1h)
        .rounded(radius.pill)
        .bg(color.border_strong);
    div()
        .relative()
        .w(gutter(cx) + width)
        .pl(gutter(cx))
        // The line runs on across the gap to the next row; the last one stops
        // at its own marker.
        .child(if last {
            line.h(space.s2)
        } else {
            line.bottom(-space.s1h)
        })
        .child(branch)
        .child(element)
        .child(marker)
        .into_any_element()
}

pub(crate) fn card(card: Card<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
    let Card {
        key,
        header,
        state,
        mut rows,
        below,
        width,
        view_height,
        window_height,
        take_over,
        toggle,
    } = card;
    let fold = state.folding(window);
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    let running = state.running;
    let open = state.open;
    let gone = !running && !open;
    if gone && fold.is_none() {
        // A closed card's body is gone: opened again it starts at its first
        // step, with its ordinary height.
        state.tall = false;
        state.held = None;
        *state.scroll.borrow_mut() = Scroll::default();
    }
    let limit = if let Some(held) = state.held {
        px(held)
    } else if running || state.tall {
        // The card fills the view, so the page goes on down until the question
        // above it is past the edge and can slide away. Any lower and the
        // question stays partly in view, which keeps it pinned over the card.
        let around = state.around.unwrap_or(t.control.xl.height * 2.0);
        (view_height - around + theme::stroke::HAIRLINE).max(theme::BLOCK_MAX_HEIGHT)
    } else {
        window_height * 0.55
    };
    // Text in the chat under the card starts where it stood inside it.
    let bottom = if state.detached { px(0.) } else { space.s3 };
    let own = rows.len();
    let has_below = !below.is_empty();
    rows.extend(below);
    let window_mode = running && !open;
    let steps = header.steps;
    let head = head(key, &header, open, toggle.clone(), cx);

    let body = (!gone || fold.is_some()).then(|| {
        // The spine's margin on the left, the line's and the thumb's on the right.
        let left = gutter(cx);
        let right = space.s3 + space.s1h;
        let across = left + width + right;
        let viewport = Viewport {
            children: rows,
            own,
            line: color.border_strong,
            both_sides: false,
            scroll: state.scroll.clone(),
            width: across,
            limit,
            padding: Edges {
                top: space.s2h,
                right,
                bottom,
                left: px(0.),
            },
            gap: space.s1h,
            // With a reply under the card the reader must be able to read back.
            wheel: !window_mode || has_below,
            fold,
            closed: gone,
            backdrop: color.conversation,
            take_over: Some(take_over),
        };
        // How much of the box is the card's own; a line under it is the reply's.
        let own_height = {
            let scroll = state.scroll.borrow();
            if scroll.below > 0.0 { scroll.own_height() } else { scroll.drawn }
        };
        div()
            .id(SharedString::from(format!("card-body:{key}")))
            .debug_selector({
                let key = key.to_string();
                move || format!("card-body-{key}")
            })
            .mt(space.s1h)
            .ml(-left)
            .relative()
            .flex_none()
            .w(across)
            .aria_label(format!("{steps} steps"))
            .child(viewport)
            // Running and closed, the whole window opens the card and its rows
            // are not controls yet: this sheet over them takes the click, with
            // the ordinary arrow. The wheel goes on to the chat.
            .when(window_mode, |this| {
                this.child(
                    div()
                        .id(SharedString::from(format!("card-window:{key}")))
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(own_height))
                        .cursor_default()
                        .block_mouse_except_scroll()
                        .on_click(move |_, window, cx| toggle(window, cx)),
                )
            })
    });

    div()
        .flex()
        .flex_col()
        .w(width)
        .child(head)
        .children(body)
        .into_any_element()
}
