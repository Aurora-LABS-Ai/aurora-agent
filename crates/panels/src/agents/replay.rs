//! The bar Graph, Timeline and Messages share: the moment being shown, playing
//! the run back, and stepping from message to message.
use aurora_theme::{Role, TextRole};
use super::model::{clock, moment, now};
use super::swarm::{self, Msg};
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Sizable as _;
use gpui_kit::*;

/// One arrow-key press moves this far through the run.
const KEY_STEP: i64 = 5_000;

#[derive(Default)]
pub(super) struct Replay {
    pub play: Option<Task<()>>,
    /// The moment shown; `None` follows the end of the run.
    pub at: Option<i64>,
    pub speed: Option<i64>,
    pub filter: usize,
    pub pick: Option<usize>,
    pub chosen: Option<String>,
    /// The newest message seen the last time Messages was open.
    pub seen: Option<i64>,
    /// Measured after layout: the bar for dragging, the graph for its ring.
    pub bar: Bounds<Pixels>,
    pub stage: Pixels,
}

impl Replay {
    pub fn speed(&self) -> i64 {
        self.speed.unwrap_or(4)
    }
}

/// What a view draws: the whole run and the moment in it.
pub(super) struct Moment {
    pub start: i64,
    pub end: i64,
    pub at: i64,
    pub live: bool,
    /// Every message with the index of its agent, oldest first.
    pub messages: Vec<(usize, Msg)>,
}

impl Moment {
    /// Where `at` falls in the run, 0 to 1.
    pub fn share(&self, at: i64) -> f32 {
        ((at - self.start) as f32 / (self.end - self.start) as f32).clamp(0., 1.)
    }

    pub fn sent(&self) -> impl Iterator<Item = (usize, &(usize, Msg))> {
        self.messages
            .iter()
            .enumerate()
            .filter(|(_, (_, m))| m.at <= self.at)
    }
}

impl Agents {
    pub(super) fn all_messages(&self) -> Vec<(usize, Msg)> {
        let mut all = Vec::new();
        for (i, a) in self.rows.iter().enumerate() {
            if let Some(child) = self.children.get(&a.agent_id) {
                all.extend(child.talk.all(a).into_iter().map(|m| (i, m)));
            }
        }
        all.sort_by_key(|(_, m)| m.at);
        all
    }

    pub(super) fn moment(&self) -> Moment {
        let (start, end, live) = swarm::span(&self.rows, now());
        let at = self.replay.at.map_or(end, |at| at.clamp(start, end));
        Moment {
            start,
            end,
            at,
            live,
            messages: self.all_messages(),
        }
    }

    pub fn seek(&mut self, at: i64, cx: &mut Context<Self>) {
        self.replay.play = None;
        let (start, end, _) = swarm::span(&self.rows, now());
        self.replay.at = (at < end).then(|| at.max(start));
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if self.replay.play.take().is_some() {
            cx.notify();
            return;
        }
        let (start, _, _) = swarm::span(&self.rows, now());
        // From the end, a replay starts over.
        self.replay.at.get_or_insert(start);
        self.replay.play = Some(cx.spawn(async move |this, cx| {
            let mut tick = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(theme::motion::SWEEP_DELAY)
                    .await;
                let elapsed = tick.elapsed().as_millis() as i64;
                tick = std::time::Instant::now();
                let going = this.update(cx, |s, cx| {
                    let (start, end, _) = swarm::span(&s.rows, now());
                    let next = s.replay.at.unwrap_or(start) + elapsed * s.replay.speed();
                    if next >= end {
                        s.seek(next, cx);
                        return false;
                    }
                    s.replay.at = Some(next);
                    cx.notify();
                    true
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn pointer_seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bar = self.replay.bar;
        if bar.size.width <= px(0.) {
            return;
        }
        let share = ((x - bar.left()) / bar.size.width).clamp(0., 1.);
        let (start, end, _) = swarm::span(&self.rows, now());
        self.seek(
            start + ((end - start) as f64 * f64::from(share)).round() as i64,
            cx,
        );
    }

    fn track(&self, m: &Moment, cx: &Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let c = t.color;
        let weak = cx.weak_entity();
        let previous = self.replay.bar;
        let measure = canvas(
            move |bounds, _, cx| {
                if bounds != previous {
                    let weak = weak.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |s, _| s.replay.bar = bounds);
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let ticks = m.messages.iter().map(|(_, message)| {
            div()
                .absolute()
                .top(t.space.s2)
                .h(t.space.s2)
                .w(theme::stroke::THICK)
                .left(relative(m.share(message.at)))
                .bg(c.text_subtle)
        });
        div()
            .id("replay-track")
            .debug_selector(|| "replay-track".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h(t.control.sm.height)
            .cursor_pointer()
            .focusable()
            .focus_visible(|s| s.bg(c.hover))
            .child(measure)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(t.space.s2h)
                    .h(t.space.s1)
                    .rounded(t.radius.pill)
                    .bg(c.field_on),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w(relative(m.share(m.at)))
                    .top(t.space.s2h)
                    .h(t.space.s1)
                    .rounded(t.radius.pill)
                    .bg(c.accent),
            )
            .children(ticks)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| s.pointer_seek(e.position.x, cx)),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    s.pointer_seek(e.position.x, cx);
                }
            }))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                let m = s.moment();
                let to = match e.keystroke.key.as_str() {
                    "right" => m.at + KEY_STEP,
                    "left" => m.at - KEY_STEP,
                    "home" => m.start,
                    "end" => m.end,
                    _ => return,
                };
                s.seek(to, cx);
                cx.stop_propagation();
            }))
    }

    pub(super) fn replay_view(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let m = self.moment();
        let previous = m
            .messages
            .iter()
            .rev()
            .find(|(_, x)| x.at < m.at)
            .map_or(m.start, |(_, x)| x.at);
        let next = m
            .messages
            .iter()
            .find(|(_, x)| x.at > m.at)
            .map_or(m.end, |(_, x)| x.at);
        let playing = self.replay.play.is_some();
        let speed = self.replay.speed();
        let button = |name: &'static str, icon: ui::Name| {
            ui::icon_button(name, icon, name, t.control.sm, cx)
        };
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.half)
            .child(
                button("Back to the start", ui::Name::ChevronsLeft).on_click(cx.listener({
                    let start = m.start;
                    move |s, _, _, cx| s.seek(start, cx)
                })),
            )
            .child(
                button("Previous message", ui::Name::ChevronLeft)
                    .on_click(cx.listener(move |s, _, _, cx| s.seek(previous, cx))),
            )
            .child(
                button(
                    if playing {
                        "Pause"
                    } else {
                        "Play the run back"
                    },
                    if playing {
                        ui::Name::Pause
                    } else {
                        ui::Name::Play
                    },
                )
                .on_click(cx.listener(|s, _, _, cx| s.play(cx))),
            )
            .child(
                button("Next message", ui::Name::ChevronRight)
                    .on_click(cx.listener(move |s, _, _, cx| s.seek(next, cx))),
            )
            .child(div().flex_1())
            .child(
                ui::button(
                    "to-end",
                    if m.live { "Live" } else { "End" },
                    ui::ButtonKind::Ghost,
                    cx,
                )
                .xsmall()
                .tooltip(if m.live {
                    "Follow the run as it happens"
                } else {
                    "Go to the end"
                })
                .on_click(cx.listener(|s, _, _, cx| s.seek(i64::MAX, cx))),
            );
        let weak = cx.weak_entity();
        let rate = ui::segmented(
            "rate",
            "Replay speed",
            [("1", "1×"), ("4", "4×"), ("16", "16×")],
            speed.to_string(),
        )
        .on_change(move |v, _, cx| {
            let _ = weak.update(cx, |s, cx| {
                s.replay.speed = v.parse().ok();
                cx.notify();
            });
        });
        let count = m.sent().count();
        let place = match (self.replay.at.is_some(), m.live) {
            (true, _) => format!(
                "replaying {} of {}",
                moment(m.start, m.at),
                moment(m.start, m.end)
            ),
            (false, true) => "following the run".into(),
            (false, false) => "the whole run".into(),
        };
        let meta = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(t.space.s2)
            .text_role(Role::Quiet, cx)
            .child(div().child(format!(
                "{count} message{} over {}",
                if count == 1 { "" } else { "s" },
                clock(m.at - m.start)
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(c.text_muted)
                    .child(place),
            )
            .child(rate);
        let mut body = div()
            .id("replay-body")
            .debug_selector(|| "replay-body".into())
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .min_h_0()
            .flex_1()
            .pr(theme::SCROLLBAR_WIDTH)
            .pb(t.space.s3);
        for a in &self.rows {
            if let Some(e) = self
                .children
                .get(&a.agent_id)
                .and_then(|c| c.error.as_ref())
            {
                body = body.child(
                    div()
                        .flex_none()
                        .child(ui::inline_error(format!("{}: {e}", a.label()), cx)),
                );
            }
        }
        body = match self.view {
            1 => body.children(self.graph(&m, cx)),
            2 => body.children(self.timeline(&m, cx)),
            _ => body.children(self.messages(&m, cx)),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(t.space.s2)
            .px(t.space.s2)
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .child(self.track(&m, cx))
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Quiet, cx)
                            .text_color(c.text_muted)
                            .child(moment(m.start, m.at)),
                    ),
            )
            .child(meta)
            .child(crate::fill("replay-bar", body, &self.scroll))
            .into_any_element()
    }
}
