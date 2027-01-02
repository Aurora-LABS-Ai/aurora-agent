//! The chat without work cards (Preferences → Transcript → Work cards off):
//! chapters that fold with their work scrolling inside them (`MessageBubble.tsx`,
//! `BoundedRows.tsx`), runs of three calls and more folding to one line
//! (`ToolGroup.tsx`), and the bars of a turn that has nothing to show yet.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use aurora_chat_model::Item;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{icon, Name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::TranscriptView;
use crate::work_log::entries::Entry;
use crate::work_log::follow::Scroll;
use crate::work_log::header::{is_arriving, now_doing, worked};
use crate::work_log::model::{Call, Row};
use crate::work_log::viewport::{Child, Viewport};

/// How long a finished run stays open after something lands under it
/// (`RUN_LINGER_MS`).
const RUN_LINGER: Duration = Duration::from_millis(600); // theme-exempt: a pause, not motion
/// A run this long folds to one line (`TOOL_GROUP_MIN`).
const GROUP_MIN: usize = 3;
/// Today's `.agw-tool-group-body`.
const RUN_MAX_HEIGHT: Pixels = px(400.0); // theme-exempt: today's run box, asked of theme in requests-2.md
/// Today's `.agw-wc-body`: this much of the window's height.
const CHAPTER_MAX_SHARE: f32 = 0.55;

/// When the chapter `item` names started, if it is a chapter (`id`: that one).
fn chapter_at(item: &Item, id: Option<&str>) -> Option<Option<i64>> {
    match item {
        Item::Tool { id: own, call, .. }
            if call.tool == "chapter" && id.is_none_or(|id| id == own) =>
        {
            Some(call.started_ms)
        }
        _ => None,
    }
}

impl TranscriptView {
    /// The line a chapter starts with. A click folds what is under it.
    pub(super) fn chapter_head(
        &self,
        id: &str,
        title: &str,
        closed: bool,
        took: Option<i64>,
        width: Pixels,
        click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let view = cx.entity().downgrade();
        div()
            .id(SharedString::from(format!("chapter-{id}")))
            .debug_selector({
                let id = id.to_string();
                move || format!("chapter-{id}")
            })
            .w(width)
            .flex()
            .items_center()
            .gap(t.space.s2)
            .py(t.space.half)
            .text_role(Role::Name, cx)
            .font_weight(t.roles.get(Role::Section).weight)
            .cursor_pointer()
            .hover({
                let hover = t.color.hover;
                move |s| s.bg(hover)
            })
            .child(
                aurora_ui::chevron(SharedString::from(format!("arrow:{id}")), !closed)
                    .text_color(t.color.text_subtle),
            )
            .child(title.to_string())
            .children(took.map(|ms| {
                let id = id.to_string();
                div()
                    .debug_selector(move || format!("chapter-took-{id}"))
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(worked(ms))
            }))
            .child(div().flex_1().h(theme::stroke::HAIRLINE).bg(t.color.border))
            .on_click(move |_, _, cx| {
                view.update(cx, |view, cx| click(view, cx)).ok();
            })
            .into_any_element()
    }

    /// A chapter and the work under it: open while it is the newest, folded by
    /// the next one; a click says otherwise until then.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn section(
        &mut self,
        id: &str,
        title: &str,
        rows: &[Row],
        newest: bool,
        live: bool,
        era: &str,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self
            .chapter_choice
            .get(id)
            .filter(|(_, when)| when == era)
            .map_or(newest, |(open, _)| *open);
        let took = self.chapter_took(id);
        let head = {
            let (key, era) = (id.to_string(), era.to_string());
            self.chapter_head(
                id,
                title,
                !open,
                took,
                width,
                move |view, cx| {
                    view.freeze();
                    view.chapter_choice
                        .insert(key.clone(), (!open, era.clone()));
                    view.remeasure();
                    cx.notify();
                },
                cx,
            )
        };
        let hide = self.options.hide_reasoning;
        let shown: Vec<&Row> = rows
            .iter()
            .filter(|row| !(hide && matches!(row, Row::Thinking { .. })))
            .collect();
        let body = (open && !shown.is_empty()).then(|| {
            let mut children = Vec::new();
            for (number, row) in shown.iter().enumerate() {
                let live = live && number + 1 == shown.len();
                for (id, element) in self.row_elements(row, None, live, width, window, cx) {
                    children.push(Child { id, element });
                }
            }
            let limit = window.viewport_size().height * CHAPTER_MAX_SHARE;
            self.bounded(format!("section:{id}"), children, live, limit, width, cx)
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::get(cx).space.s1h)
            .child(head)
            .children(body)
            .into_any_element()
    }

    /// How long the work under a chapter took: until the next chapter, or the
    /// end of its reply (`buildSections`). Nothing while it is being worked
    /// on, or where a time was not saved.
    fn chapter_took(&self, id: &str) -> Option<i64> {
        let at = self.chat.items.iter().position(|item| chapter_at(item, Some(id)).is_some())?;
        let started = chapter_at(&self.chat.items[at], Some(id))??;
        let mut end = None;
        for item in &self.chat.items[at + 1..] {
            if let Some(next) = chapter_at(item, None) {
                end = next;
                break;
            }
            // The next message of the person's that began a reply of its own.
            if matches!(item, Item::User { ended_at: Some(_), .. }) {
                break;
            }
        }
        let end = end.or_else(|| {
            let last = !self.chat.items[at + 1..]
                .iter()
                .any(|item| matches!(item, Item::User { ended_at: Some(_), .. }));
            if last && self.chat.running {
                return None;
            }
            self.chat.items[..at].iter().rev().find_map(|item| match item {
                Item::User { ended_at: Some(end), .. } => Some(*end),
                _ => None,
            })
        })?;
        // Two clocks that disagree report nothing.
        (end >= started).then_some(end - started)
    }

    /// Rows in a box of a limited height that scrolls inside itself, following
    /// the newest one while its work is under way.
    fn bounded(
        &mut self,
        key: String,
        children: Vec<Child>,
        follow: bool,
        limit: Pixels,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scroll = self
            .results
            .entry(key.clone())
            .or_insert_with(|| {
                Rc::new(RefCell::new(if follow {
                    Scroll::following()
                } else {
                    Scroll::default()
                }))
            })
            .clone();
        let take_over = self.take_over(cx);
        let t = theme::get(cx);
        let color = t.color;
        let own = children.len();
        div()
            .debug_selector(move || format!("bounded-{key}"))
            .child(Viewport {
                children,
                own,
                line: color.border_strong,
                both_sides: false,
                scroll,
                width,
                limit,
                padding: Edges {
                    top: px(0.),
                    right: t.space.s3,
                    bottom: px(0.),
                    left: px(0.),
                },
                gap: t.space.s1h,
                wheel: true,
                fold: None,
                closed: false,
                backdrop: color.conversation,
                take_over: Some(take_over),
            })
            .into_any_element()
    }

    /// A run of calls under one line, when it has three rows or more. `rows`
    /// are what the run draws; fewer are left as they are.
    pub(super) fn run_group(
        &mut self,
        run: &str,
        calls: &[Call],
        rows: Vec<(String, AnyElement)>,
        live: bool,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<(String, AnyElement)> {
        let running = self.chat.running;
        let line = self.options.live_line;
        let edge = self.live_edge(run, live, cx);
        let rows = self.arriving_steps(calls, rows, running && edge, cx);
        // The line showed the run as one row while it was live: two rows fold
        // to one header too, so the reply does not move when it hands over.
        if rows.len() < if line { 2 } else { GROUP_MIN } {
            return match (line && edge, rows.len()) {
                (true, 2..) => vec![(run.to_string(), self.one_line(run, calls, rows, width, cx))],
                _ => rows,
            };
        }
        let choice = self
            .run_choice
            .get(run)
            .filter(|(_, when)| *when == running)
            .map(|(open, _)| *open);
        if line && running && edge && choice.is_none() {
            return vec![(run.to_string(), self.one_line(run, calls, rows, width, cx))];
        }
        // With the live line a run never opens by itself: it would burst every
        // row out at once.
        let open = choice.unwrap_or(!line && (self.options.runs_open || edge));
        let failed = calls.iter().filter(|c| c.failed).count();
        let done = calls.iter().filter(|c| !c.failed && !c.running).count();
        let took: i64 = calls
            .iter()
            .filter_map(|c| c.ended_ms.zip(c.started_ms).map(|(to, from)| to - from))
            .sum();
        let noun = if calls.len() == 1 { "call" } else { "calls" };
        let mut words = format!("{} {noun} \u{00b7} {done} done", calls.len());
        if took >= 1000 {
            words = format!("{words} \u{00b7} {}", worked(took));
        }
        let children: Vec<Child> = rows
            .into_iter()
            .map(|(id, element)| Child { id, element })
            .collect();
        let body = open.then(|| {
            self.bounded(format!("run:{run}"), children, live, RUN_MAX_HEIGHT, width, cx)
        });
        let t = theme::get(cx);
        let (color, space, control, radius) = (t.color, t.space, t.control, t.radius);
        let view = cx.entity().downgrade();
        let key = run.to_string();
        let head = div()
            .id(SharedString::from(format!("run-head:{run}")))
            .debug_selector({
                let run = run.to_string();
                move || format!("run-head-{run}")
            })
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
            .child(
                aurora_ui::chevron(SharedString::from(format!("arrow:{run}")), open)
                    .text_color(color.text_subtle),
            )
            .child(
                icon(Name::Layers)
                    .size(theme::icon::SM)
                    .flex_none()
                    .text_color(color.text_subtle),
            )
            .child(div().flex_none().child(words))
            .when(failed > 0, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.half)
                        .text_color(color.removed)
                        .child(
                            icon(Name::CloseBold)
                                .size(theme::icon::SM)
                                .text_color(color.removed),
                        )
                        .children((failed > 1).then(|| failed.to_string())),
                )
            })
            .child(div().flex_1().h(theme::stroke::HAIRLINE).bg(color.border))
            .on_click(move |_, _, cx| {
                view.update(cx, |view, cx| {
                    view.freeze();
                    let running = view.chat.running;
                    view.run_choice.insert(key.clone(), (!open, running));
                    view.remeasure();
                    cx.notify();
                })
                .ok();
            });
        let element = div()
            .w(width)
            .flex()
            .flex_col()
            .gap(space.s1h)
            .child(head)
            .children(body)
            .into_any_element();
        vec![(run.to_string(), element)]
    }

    /// Whether this run is being worked on, or was until a moment ago
    /// (`RUN_LINGER`): it must not fold the instant words appear under it.
    fn live_edge(&mut self, run: &str, live: bool, cx: &mut Context<Self>) -> bool {
        if live {
            self.lingering.insert(run.to_string(), None);
            return true;
        }
        match self.lingering.get(run) {
            Some(Some(until)) => Instant::now() < *until,
            Some(None) if self.options.smooth_tools && self.chat.running => {
                self.lingering
                    .insert(run.to_string(), Some(Instant::now() + RUN_LINGER));
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(RUN_LINGER).await;
                    // Fails only once the chat is gone.
                    view.update(cx, |view, cx| {
                        view.remeasure();
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
                true
            }
            _ => false,
        }
    }

    /// New steps of a turn at work open their own room and slide in from the
    /// spine, instead of landing at full height.
    fn arriving_steps(
        &self,
        calls: &[Call],
        rows: Vec<(String, AnyElement)>,
        at_work: bool,
        cx: &App,
    ) -> Vec<(String, AnyElement)> {
        let t = theme::get(cx);
        let arrives = at_work && self.options.smooth_tools && !t.reduce_motion;
        // Taller than a closed step is, so the room is never cut.
        let room = t.control.lg.height * 2.0;
        let slide = t.space.s2;
        let now = self.now_ms;
        rows.into_iter()
            .map(|(id, element)| {
                let new = arrives
                    && calls
                        .iter()
                        .find(|call| call.id == id)
                        .is_some_and(|call| is_arriving(call.started_ms, true, now));
                // Under one name from first to last, or the tick inside starts
                // its fade over when the row has arrived.
                let name = SharedString::from(format!("grow:{id}"));
                if !new {
                    return (id, div().id(name).relative().child(element).into_any_element());
                }
                let element = div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("arriving-{id}")
                    })
                    .relative()
                    .child(element)
                    .with_animation(
                        name,
                        Animation::new(theme::motion::GLIDE)
                            .with_easing(|t| theme::motion::ENTER.at(t)),
                        move |this, t| {
                            if t >= 1.0 {
                                this
                            } else {
                                this.overflow_hidden()
                                    .max_h(room * t)
                                    .left(slide * (t - 1.0))
                                    .opacity(t)
                            }
                        },
                    )
                    .into_any_element();
                (id, element)
            })
            .collect()
    }

    /// The whole run as its newest step, which changes in place, and how many
    /// calls stand behind it.
    fn one_line(
        &mut self,
        run: &str,
        calls: &[Call],
        mut rows: Vec<(String, AnyElement)>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((newest, element)) = rows.pop() else {
            return Empty.into_any_element();
        };
        let t = theme::get(cx);
        let (space, control, reduce) = (t.space, t.control, t.reduce_motion);
        let element = div().flex_1().min_w_0().relative().child(element);
        let rolled = if reduce {
            element.into_any_element()
        } else {
            let from = space.s3;
            element
                .with_animation(
                    SharedString::from(format!("roll:{newest}")),
                    Animation::new(theme::motion::BASE),
                    move |this, t| this.top(from * (1.0 - t)).opacity(t),
                )
                .into_any_element()
        };
        let view = cx.entity().downgrade();
        let key = run.to_string();
        let count = aurora_ui::button(
            SharedString::from(format!("run-count:{run}")),
            format!("{} calls", calls.len()),
            aurora_ui::ButtonKind::Ghost,
            cx,
        )
        .h(control.sm.height)
        .on_click(move |_, _, cx| {
            view.update(cx, |view, cx| {
                view.freeze();
                let running = view.chat.running;
                view.run_choice.insert(key.clone(), (true, running));
                view.remeasure();
                cx.notify();
            })
            .ok();
        });
        let run = run.to_string();
        div()
            .debug_selector(move || format!("live-line-{run}"))
            .w(width)
            .flex()
            .items_start()
            .gap(space.s2)
            .overflow_hidden()
            .child(rolled)
            .child(div().flex_none().child(count))
            .into_any_element()
    }

    /// Today's skeleton: two still bars until the first row of a turn arrives.
    pub(super) fn waiting_bars(&self, width: Pixels, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let bar = |share: f32| {
            div()
                .h(t.space.s2h)
                .w(width * share)
                .rounded(t.radius.sm)
                .bg(t.color.skeleton)
        };
        div()
            .debug_selector(|| "waiting-bars".into())
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .py(t.space.s1)
            .child(bar(0.36))
            .child(bar(0.24))
            .into_any_element()
    }

    /// What the running turn is doing, where no card holds its rows.
    pub(super) fn doing_without_cards(&self) -> Option<String> {
        let from = self
            .entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::User { .. }))
            .map_or(0, |at| at + 1);
        let mut rows = Vec::new();
        for entry in &self.entries[from..] {
            match entry {
                Entry::Row(row) => rows.push(row.clone()),
                Entry::Section { rows: inside, .. } => rows.extend(inside.iter().cloned()),
                _ => {}
            }
        }
        let all: Vec<usize> = (0..rows.len()).collect();
        Some(now_doing(&rows, &all)).filter(|words| !words.is_empty())
    }
}
