//! The context ring: how full the chat's context is, with today's card on
//! hover: tokens, what it cost, and the plan limits of the chat's provider
//! (`quota.rs`). The window puts it in the chat header; the composer keeps it
//! on the open chat and its model.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aurora_host::Host;
use aurora_models::Models;
use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::{
    deferred, div, relative, Animation, AnimationExt as _, App, Context, Entity, Hsla,
    InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window,
};
use serde_json::{json, Value};

use crate::quota::{self, Account, Cost, Plan};
use crate::ring_face::face;
use crate::ModelPicker;

/// A plan figure is good for this long, as today: a hover is not a request.
const PLAN_STAYS: Duration = Duration::from_secs(60); // theme-exempt: how often a provider is asked

/// What today's window assumes for a model that names no size.
const DEFAULT_CONTEXT_WINDOW: u64 = 262_000;

#[derive(Clone, Default)]
struct Reading {
    used: u64,
    estimated: bool,
    /// Read, written, new: as the last request reported them.
    cache: Option<(u64, u64, u64)>,
}

fn reading(found: &Value) -> Option<Reading> {
    let used = found["used"].as_u64()?;
    let count = |name: &str| found[name].as_u64().unwrap_or(0);
    let cache = (count("cacheRead"), count("cacheWrite"));
    Some(Reading {
        used,
        estimated: found["estimated"] == true,
        cache: (cache != (0, 0) || (found["cacheRead"].is_number() && count("input") > 0))
            .then(|| (cache.0, cache.1, count("input"))),
    })
}

/// Tokens of the last turn and of the whole chat: in (all of it), out, requests.
#[derive(Clone, Copy, Default, PartialEq)]
struct Total {
    input: u64,
    output: u64,
    requests: u64,
}

fn total(groups: &Value) -> Total {
    let mut total = Total::default();
    for group in groups.as_array().into_iter().flatten() {
        let count = |name: &str| group[name].as_u64().unwrap_or(0);
        total.input += count("inputTokens") + count("cacheReadTokens") + count("cacheWriteTokens");
        total.output += count("outputTokens");
        total.requests += count("requests");
    }
    total
}

pub struct ContextRing {
    host: Arc<dyn Host>,
    models: Arc<Models>,
    picker: Entity<ModelPicker>,
    chat: Option<String>,
    readings: HashMap<String, Reading>,
    /// The open chat's last turn and all of it, read when the card opens.
    spent: Option<(Total, Total)>,
    /// What those cost, at the saved prices.
    cost: Option<(Cost, Cost)>,
    /// Each provider's plan as last read, and when.
    plans: HashMap<String, (Instant, Option<Plan>)>,
    /// The number the ring shows, and the one it is running from.
    shown: Option<(Option<String>, u64, u64)>,
    over_ring: bool,
    over_card: bool,
    _events: Task<()>,
    _picker: Subscription,
    running: bool,
    turn_measured: bool,
    turns: u64,
    pending: Option<Task<()>>,
}

impl ContextRing {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        models: Arc<Models>,
        picker: Entity<ModelPicker>,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = host.events("native_usage");
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(found) = events.recv().await {
                let applied = this.update(cx, |this, cx| {
                    let (Some(chat), Some(mut now)) = (found["threadId"].as_str(), reading(&found)) else {
                        return;
                    };
                    // A summary says only the size; the cache split is gone.
                    if found["cacheRead"].is_null() {
                        now.cache = None;
                    }
                    this.readings.insert(chat.to_string(), now);
                    if this.chat.as_deref() == Some(chat) {
                        if !this.turn_measured && found["input"].is_number() {
                            // The first request replaces the previous turn, never relabel it.
                            this.turn_measured = true;
                            if let Some((turn, _)) = &mut this.cost { *turn = Cost::default(); }
                            if let Some((turn, _)) = &mut this.spent { *turn = Total::default(); }
                        }
                        if this.over_card || this.over_ring { this.read_spent(cx); }
                    }
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        });
        let running = picker.read(cx).running;
        let watch = cx.observe(&picker, |this, picker, cx| {
            let running = picker.read(cx).running;
            if this.running != running {
                this.running = running;
                this.turn_measured = false;
                this.pending = None;
                if this.over_card || this.over_ring { this.read_spent(cx); }
            }
            cx.notify();
        });
        Self {
            host,
            models,
            picker,
            chat: None,
            readings: HashMap::new(),
            spent: None,
            cost: None,
            plans: HashMap::new(),
            shown: None,
            over_ring: false,
            over_card: false,
            _events: listen,
            _picker: watch,
            running, turn_measured: false, turns: 0, pending: None,
        }
    }

    pub(crate) fn set_chat(&mut self, chat: Option<String>, cx: &mut Context<Self>) {
        if self.chat == chat {
            return;
        }
        self.chat = chat.clone();
        self.spent = None;
        self.cost = None;
        self.pending = None;
        self.turn_measured = false;
        self.turns = 0;
        if self.over_card || self.over_ring { self.read_spent(cx); }
        cx.notify();
        let Some(chat) = chat else { return };
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let found = host.call("native_context", json!({ "threadId": chat })).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                // A running reply's own figures are newer than the file's.
                if let Some(saved) = found.ok().as_ref().and_then(reading) {
                    this.readings.entry(chat).or_insert(saved);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn read_spent(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else { return };
        let host = self.host.clone();
        // Dropping the previous task prevents an older hover read winning a race.
        self.pending = Some(cx.spawn(async move |this, cx| {
            let found = host.call("thread_usage_breakdown", json!({ "threadId": chat })).await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.as_ref() == Some(&chat) {
                    let found = found.ok().filter(|f| !f.is_null());
                    this.turns = found.as_ref().and_then(|f| f["turns"].as_u64()).unwrap_or(0);
                    this.spent = found
                        .as_ref()
                        .map(|f| (total(&f["lastTurn"]), total(&f["byModel"])));
                    this.cost = found.map(|f| {
                        (
                            quota::cost(&f["lastTurn"], &this.models),
                            quota::cost(&f["byModel"], &this.models),
                        )
                    });
                    cx.notify();
                }
            });
        }));
    }

    /// The chat's provider and what may be read about its plan.
    fn account(&self, cx: &App) -> (String, Account) {
        let pick = self.picker.read(cx).selection();
        let provider = aurora_models::split_selection(&pick).map(|(id, _)| id.to_string());
        let account = provider
            .as_ref()
            .and_then(|id| self.models.read(|s| s.provider(id).map(quota::account)))
            .unwrap_or(Account::None);
        (quota::kept_as(&provider.unwrap_or_default(), &pick), account)
    }

    /// Ask for the plan of the chat's own provider, when the card opens.
    fn read_plan(&mut self, cx: &mut Context<Self>) {
        let (provider, Account::Read(command, args)) = self.account(cx) else {
            return;
        };
        if self.plans.get(&provider).is_some_and(|(at, _)| at.elapsed() < PLAN_STAYS) {
            return;
        }
        // Held before asking, so a second hover does not ask again.
        let held = self.plans.get(&provider).and_then(|(_, plan)| plan.clone());
        self.plans.insert(provider.clone(), (Instant::now(), held));
        let host = self.host.clone();
        let pick = self.picker.read(cx).selection();
        cx.spawn(async move |this, cx| {
            let found = host.call(command, args).await;
            let _ = this.update(cx, |this, cx| {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0.0, |t| t.as_millis() as f64);
                // Signed out or offline: the section is left out, as today.
                let plan = found.ok().and_then(|f| quota::plan(command, &f, &pick, now));
                this.plans.insert(provider, (Instant::now(), plan));
                cx.notify();
            });
        })
        .detach();
    }

    /// The model's name and context size.
    fn model(&self, cx: &App) -> (String, u64) {
        let pick = self.picker.read(cx).selection();
        self.models.read(|s| match s.model_for(&pick) {
            Some(model) => (
                model.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| model.model_key.clone()),
                model.context_window.and_then(|w| u64::try_from(w).ok()).filter(|w| *w > 0)
                    .unwrap_or(DEFAULT_CONTEXT_WINDOW),
            ),
            None => ("Context window".to_string(), DEFAULT_CONTEXT_WINDOW),
        })
    }

    /// Put the card away, when the window is left with the pointer still on it.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        if self.over_ring || self.over_card {
            self.over_ring = false;
            self.over_card = false;
            cx.notify();
        }
    }

    /// The card open without a pointer, for pictures of the window.
    #[doc(hidden)]
    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.hover(true, true, cx);
    }

    fn hover(&mut self, ring: bool, over: bool, cx: &mut Context<Self>) {
        let was = self.over_ring || self.over_card;
        if ring {
            self.over_ring = over;
        } else {
            self.over_card = over;
        }
        if !was && over {
            self.read_spent(cx);
            self.read_plan(cx);
        }
        cx.notify();
    }
}

/// `950`, `12.3K`, `1.2M`, as today.
pub(crate) fn tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.)
    } else {
        n.to_string()
    }
}

/// How long the number takes from `from` to `to`, as today's wheels do.
fn count_time(from: u64, to: u64) -> Duration {
    let passed = from.abs_diff(to).saturating_sub(1).min(16) as u32;
    (theme::motion::COUNT + theme::motion::COUNT_STEP * passed).min(theme::motion::COUNT_MAX)
}

/// The number on screen at `t` (0..1) of the run.
fn counted(from: u64, to: u64, t: f32) -> u64 {
    let eased = theme::motion::ENTER.at(t);
    let way = to as f32 - from as f32;
    (from as f32 + way * eased).round().max(0.0) as u64
}

fn percent(used: u64, window: u64) -> u64 {
    ((used as f64 / window as f64 * 100.).round() as u64).min(100)
}

impl Render for ContextRing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.chat.as_ref().and_then(|c| self.readings.get(c)).cloned().unwrap_or_default();
        let (model, window) = self.model(cx);
        let pct = percent(now.used, window);
        // A new chat shows its number at once; a change in this one is run to.
        let from = match &self.shown {
            Some((chat, _, to)) if *chat == self.chat && *to != pct => *to,
            Some((chat, from, _)) if *chat == self.chat => *from,
            _ => pct,
        };
        self.shown = Some((self.chat.clone(), from, pct));
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let reduce = t.reduce_motion;
        // Room, getting full, nearly full.
        let band = match pct {
            85.. => color.removed,
            60.. => color.warning,
            _ => color.added,
        };
        let number = if reduce || from == pct {
            face(t, pct as f32, pct, band).into_any_element()
        } else {
            let theme_now = t.clone();
            div()
                .absolute()
                .inset_0()
                .with_animation(
                    ("context-ring-number", pct as usize),
                    Animation::new(count_time(from, pct)),
                    move |holder, t| {
                        let eased = theme::motion::ENTER.at(t);
                        let full = from as f32 + (pct as f32 - from as f32) * eased;
                        holder.child(face(&theme_now, full, counted(from, pct, t), band))
                    },
                )
                .into_any_element()
        };
        let about = if now.estimated { "~" } else { "" };
        let ring = div()
            .id("context-ring")
            .debug_selector(|| "context-ring".to_string())
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .size(theme::RING_SIZE)
            .rounded(radius.md)
            .hover(move |s| s.bg(color.hover))
            .on_hover(cx.listener(|this, over, _, cx| this.hover(true, *over, cx)))
            .child(number);

        let line = |label: &'static str, value: String, tint: Hsla| {
            div()
                .flex()
                .justify_between()
                .gap(space.s4)
                // The name gives way, the number never does.
                .child(div().min_w_0().truncate().text_color(color.text_subtle).child(label))
                .child(
                    div()
                        .debug_selector(move || format!("ring-value-{label}"))
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(tint)
                        .child(value),
                )
        };
        let spent = |total: Total| {
            format!("{} in · {} out", tokens(total.input), tokens(total.output))
        };
        let open = self.over_ring || self.over_card;
        let (provider, _) = self.account(cx);
        let plan = self.plans.get(&provider).and_then(|(_, plan)| plan.clone());
        let cost = self.cost;
        let t = theme::get(cx);
        let card = open.then(|| {
            let money = |cost: Cost| {
                let about = if cost.estimated { "~" } else { "" };
                match (cost.priced, cost.unpriced) {
                    (0, 1..) => "no price saved".to_string(),
                    (_, 0) => format!("{about}{}", quota::money(cost.total)),
                    (_, n) => format!("{about}{} + {n} unpriced", quota::money(cost.total)),
                }
            };
            let section = |label: &'static str, cost: Cost, usage: Total, chat: bool| {
                let waiting = !chat && self.running && !self.turn_measured;
                let value = if waiting || usage.requests == 0 {
                    "—".to_string()
                } else if cost.priced == 0 { spent(usage) } else { money(cost) };
                let details = [("fresh input", cost.fresh), ("cached input", cost.cached),
                    ("cache writes", cost.written), ("output", cost.output), ("reported", cost.reported)];
                let strong_weight = t.roles.get(Role::Section).weight;
                div().flex().flex_col().gap(space.half).pt(space.s2)
                    .border_t(theme::stroke::HAIRLINE).border_color(color.border)
                    .child(line(label, value, color.text).font_weight(strong_weight))
                    .children(chat.then(|| {
                        let n = self.turns;
                        let turns = if n == 0 { String::new() } else { format!("{n} turn{} · ", if n == 1 { "" } else { "s" }) };
                        div().text_role(Role::Quiet, cx).text_color(color.text_subtle)
                            .child(format!("{turns}{} request{}", usage.requests, if usage.requests == 1 { "" } else { "s" }))
                    }))
                    .children(details.into_iter().filter(|(_, dollars)| !waiting && *dollars > 0.)
                        .map(|(key, dollars)| line(key, quota::money(dollars), color.text_muted).text_role(Role::Quiet, cx)))
            };
            let costs = cost.zip(self.spent).map(|((turn, chat), (last, all))| {
                let label = if self.running { "This turn" } else { "Last turn" };
                div().debug_selector(|| "ring-cost".into()).flex().flex_col().gap(space.s2)
                    .children((self.running || last.requests > 0).then(|| section(label, turn, last, false)))
                    .children((all.requests > 0).then(|| section("This chat", chat, all, true)))
            });
            let limits = plan.as_ref().map(|plan| {
                div()
                    .debug_selector(|| "ring-plan".into())
                    .flex()
                    .flex_col()
                    .gap(space.s2)
                    .pt(space.s2)
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .gap(space.s2)
                            .child(div().truncate().font_weight(t.roles.get(Role::Section).weight).child(plan.title.clone()))
                            .children(plan.flag.map(|f| div().flex_none().text_color(color.warning).child(f))),
                    )
                    .children(plan.lines.iter().map(|l| {
                        let tint = match l.spent {
                            _ if l.over => color.removed,
                            s if s >= 85.0 => color.removed,
                            s if s >= 60.0 => color.warning,
                            _ => color.added,
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap(space.half)
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap(space.s2)
                                    .child(div().min_w_0().truncate().child(l.name.clone()))
                                    .child(div().flex_none().child(l.value.clone())),
                            )
                            .child(
                                div()
                                    .h(space.s1)
                                    .w_full()
                                    .rounded(radius.pill)
                                    .bg(color.field)
                                    .child(
                                        div()
                                            .h_full()
                                            .debug_selector(|| "ring-plan-fill".into())
                                            .w(relative((l.spent as f32 / 100.).clamp(0., 1.)))
                                            .rounded(radius.pill)
                                            .bg(tint),
                                    ),
                            )
                            .children(l.caption.clone().map(|c| {
                                div().text_role(Role::Label, cx).text_color(color.text_subtle).child(c)
                            }))
                    }))
                    .children(plan.balance.clone().map(|(label, value)| {
                        div()
                            .flex()
                            .justify_between()
                            .gap(space.s2)
                            .child(div().min_w_0().truncate().text_color(color.text_subtle).child(label))
                            .child(div().flex_none().child(value))
                    }))
                    .children(plan.notice.clone().map(|n| div().text_color(color.text_subtle).child(n)))
            });
            let strong_weight = t.roles.get(Role::Section).weight;
            let medium_weight = t.roles.get(Role::Strong).weight;
            div()
                .id("context-card")
                .debug_selector(|| "context-card".to_string())
                // As wide as the model picker: "146.3M in · 120.0K out" beside
                // its name.
                .w(theme::RAIL_MAX_WIDTH)
                .flex()
                .flex_col()
                .gap(space.s2)
                .p(space.s3)
                .rounded(radius.md)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.outline_strong)
                .bg(color.popover)
                .shadow(t.shadow.menu.clone())
                .text_role(Role::Name, cx)
                .text_color(color.text)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(space.s2)
                        .child(div().truncate().font_weight(strong_weight).child(model))
                        .children(now.estimated.then(|| div().text_color(color.text_subtle).child("estimated"))),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(space.s1)
                        .child(div().text_size(theme::RING_SIZE).font_weight(strong_weight)
                            .text_color(band).child(format!("{about}{pct}")))
                        .child(div().text_color(band).child("%"))
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_color(color.text_subtle)
                                .child(format!("{about}{} of {}", tokens(now.used), tokens(window))),
                        ),
                )
                .child(
                    div()
                        .h(space.s1)
                        .w_full()
                        .rounded(radius.pill)
                        .bg(color.field)
                        .child(div().debug_selector(|| "ring-context-fill".into()).h_full()
                            .w(relative((now.used as f32 / window as f32).min(1.))).rounded(radius.pill).bg(band)),
                )
                .children(now.cache.map(|(read, written, fresh)| {
                    let input = read + written + fresh;
                    let segments = [("cached", read, color.added), ("written", written, color.warning),
                        ("fresh", fresh, color.text_subtle)];
                    div().flex().flex_col().gap(space.s1)
                        .child(line("Cache hit", format!("{}%", percent(read, input)), color.added))
                        .child(div().w_full().h(space.s1).rounded(radius.pill).overflow_hidden().flex()
                            .children(segments.map(|(key, count, tint)| div()
                                .debug_selector(move || format!("ring-bar-{key}"))
                                .h_full().w(relative(count as f32 / input as f32)).bg(tint))))
                        .child(div().flex().flex_wrap().gap(space.s2).text_role(Role::Quiet, cx)
                            .children(segments.map(|(label, count, tint)| div().flex().gap(space.s1)
                                .child(div().text_color(tint).font_weight(medium_weight).child(tokens(count)))
                                .child(div().text_color(color.text_subtle).child(label)))))
                }))
                .children(costs)
                .children(limits)
        });

        div().relative().child(ring).children(card.map(|card| {
            // Below the header, its right edge under the ring's. The padding
            // is inside the hovered area, so the pointer can cross to it.
            deferred(
                div()
                    .id("context-card-reach")
                    .absolute()
                    .top(relative(1.))
                    .right_0()
                    .pt(space.s1h)
                    // Blocks what is under it, itself the hovered area.
                    .occlude()
                    .on_hover(cx.listener(|this, over, _, cx| this.hover(false, *over, cx)))
                    .child(card),
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{count_time, counted};
    use aurora_theme::{self as theme, Role, TextRole as _};

    #[test]
    fn the_number_runs_from_the_old_value_to_the_new_one() {
        assert_eq!(counted(12, 40, 0.0), 12);
        assert_eq!(counted(12, 40, 1.0), 40);
        assert_eq!(counted(40, 12, 1.0), 12);
        assert_eq!(count_time(12, 13), theme::motion::COUNT);
        assert_eq!(count_time(0, 100), theme::motion::COUNT_MAX);
    }
}
