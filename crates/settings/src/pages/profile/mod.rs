//! Profile (today's `ProfileSettings.tsx`): what this computer has used, from
//! the engine's usage ledger, and "Copy as image" (`share.rs`).

mod chart;
pub(crate) mod data;
mod ledger;
mod rows;
mod share;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::Local;
use gpui_kit::*;

use self::data::{count, percent, tokens, Metric, Range, UsageStats};
use crate::block::{setting, Block};
use crate::commands;
use crate::store::Store;

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn clock(hour: usize) -> String {
    let h = hour % 24;
    let twelve = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{twelve} {}", if h < 12 { "AM" } else { "PM" })
}

fn name(stats: &UsageStats) -> String {
    if stats.user_name.is_empty() {
        "You".to_string()
    } else {
        stats.user_name.clone()
    }
}

/// The four figures at the top, as `(label, value, sentence, meter 0–100)`.
fn headline(stats: &UsageStats, today: chrono::NaiveDate) -> [(&'static str, String, String, u64); 4] {
    let input = stats.lifetime_input_tokens;
    let output = stats.lifetime_output_tokens;
    let cache = stats.lifetime_cache_read_tokens;
    let billed = input + output;
    let requests = stats.total_requests;
    let priced = stats.cost.priced_requests;
    let (month, before, change) = data::month_pace(&stats.days, today);
    let mut this_month = format!("{}: {}", today.format("%B"), count(month));
    if let Some(change) = change {
        this_month.push_str(&format!(
            " · {}{}% vs the same days last month",
            if change >= 0 { "+" } else { "−" },
            change.abs()
        ));
    }
    [
        (
            "Billed tokens",
            tokens(billed),
            format!("{} input · {} output", tokens(input), tokens(output)),
            percent(input, billed),
        ),
        (
            "Cache reads",
            tokens(cache),
            if input > 0 {
                format!(
                    "{:.1}× your billed input, read from cache · {}% hit",
                    cache as f64 / input as f64,
                    percent(cache, cache + input)
                )
            } else {
                "Nothing read from cache yet".into()
            },
            percent(cache, cache + input),
        ),
        (
            "Requests",
            count(requests),
            this_month,
            percent(month, month.max(before)),
        ),
        (
            "Cost at list prices",
            if priced > 0 {
                data::usd(stats.cost.usd)
            } else {
                "—".into()
            },
            if priced > 0 {
                format!("{} of {} requests have a price", count(priced), count(requests))
            } else {
                "Set prices on your models to see cost".into()
            },
            percent(priced, requests),
        ),
    ]
}

pub(crate) struct Profile {
    store: Entity<Store>,
    stats: Option<UsageStats>,
    error: Option<String>,
    reading: bool,
    /// Usage changed while a read was running.
    again: bool,
    /// "Copy as image": being drawn, and how the last one went.
    copying: bool,
    copied: Option<Result<(), String>>,
    pub(crate) range: Range,
    metric: Metric,
    /// The chart slot pointed at.
    at: Option<usize>,
    chart: FocusHandle,
    list: &'static str,
    all: bool,
    /// The column sorted by and whether smallest comes first; `None` is the
    /// list's own order.
    pub(crate) sort: Option<(usize, bool)>,
    /// The row that is open, by id.
    pub(crate) open: Option<String>,
    filter: Entity<ui::InputState>,
}

impl Profile {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Filter"));
        cx.subscribe(&filter, |_, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let events = store.read(cx).host.events(commands::USAGE_UPDATED);
        cx.spawn(async move |this, cx| {
            while events.recv().await.is_ok() {
                // Only once it has been looked at.
                let applied = this.update(cx, |this: &mut Self, cx| {
                    if this.stats.is_some() {
                        this.reload(cx);
                    }
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            store,
            stats: None,
            error: None,
            reading: false,
            again: false,
            copying: false,
            copied: None,
            range: Range::Days,
            metric: Metric::Tokens,
            at: None,
            chart: cx.focus_handle(),
            list: "models",
            all: false,
            sort: None,
            open: None,
            filter,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.again = true;
            return;
        }
        self.reading = true;
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let read = commands::usage_stats(&*host).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.reading = false;
                // A failed refresh keeps what is on screen.
                match read {
                    Ok(stats) => {
                        this.stats = Some(stats);
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e),
                }
                if std::mem::take(&mut this.again) {
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        if self.stats.is_none() && self.error.is_none() {
            self.reload(cx);
        }
        let Some(stats) = self.stats.clone() else {
            let row = match &self.error {
                Some(e) => setting("Usage")
                    .problem(Some(format!("Usage stats are unavailable right now: {e}"))),
                None => setting("Usage").hint("Reading your usage…"),
            };
            return vec![Block::new("Profile").row(row, cx)];
        };
        let mut blocks = vec![
            self.summary_block(&stats, cx),
            self.activity_block(&stats, cx),
            self.rhythm_block(&stats, cx),
            self.lists_block(&stats, cx),
        ];
        let billed = stats.lifetime_input_tokens + stats.lifetime_output_tokens;
        if billed > 0 {
            blocks.push(self.sources_block(&stats, billed, cx));
        }
        blocks
    }

    fn summary_block(&self, stats: &UsageStats, cx: &mut Context<Self>) -> Block {
        let today = Local::now().date_naive();
        let (current, longest) = data::streaks(&stats.days, today);
        let mut line = String::new();
        if let Some(first) = stats.days.first().and_then(|d| data::day_of(&d.date)) {
            line = format!("Since {} · ", first.format("%b %-d, %Y"));
        }
        line.push_str(&format!(
            "{} active {} · {} {} · {current}-day streak",
            count(stats.days.len() as u64),
            if stats.days.len() == 1 { "day" } else { "days" },
            count(stats.total_threads),
            if stats.total_threads == 1 { "chat" } else { "chats" }
        ));
        if longest > current {
            line.push_str(&format!(", longest {longest}"));
        }

        let mut block = Block::new(name(stats)).description(line);
        for (at, (label, value, sub, meter)) in headline(stats, today).into_iter().enumerate() {
            let mut row = setting(label)
                .words("usage tokens cache requests cost")
                .hint(sub)
                .control(
                    div()
                        .text_role(Role::Group, cx)
                        .child(value),
                )
                .below(ui::progress(
                    SharedString::from(format!("fact-{at}")),
                    label,
                    meter as f32 / 100.0,
                    cx,
                ));
            if at == 0 {
                row = row.problem(self.error.as_ref().map(|e| {
                    format!("Couldn't refresh usage stats: {e}. Showing the last read.")
                }));
            }
            block = block.row(row, cx);
        }
        let page = cx.entity();
        let button = ui::button("copy-image", "Copy as image", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Copy))
            .disabled(self.copying)
            .loading(self.copying)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.copy_image(cx)));
        let mut share = setting("Share")
            .words("copy as image picture export card")
            .hint(match &self.copied {
                Some(Ok(())) => "Copied.",
                _ => "A picture of your last 30 days.",
            })
            .control(button);
        if let Some(Err(why)) = &self.copied {
            share = share.problem(Some(format!("Not copied: {why}")));
        }
        block.row(share, cx)
    }

    /// Draw the card off the window's thread and put it on the clipboard.
    fn copy_image(&mut self, cx: &mut Context<Self>) {
        let Some(stats) = &self.stats else {
            return;
        };
        if self.copying {
            return;
        }
        self.copying = true;
        self.copied = None;
        let today = Local::now().date_naive();
        let card = share::Card {
            name: name(stats),
            date: today.format("%b %-d, %Y").to_string(),
            facts: headline(stats, today)
                .into_iter()
                .map(|(label, value, ..)| (value, label.to_lowercase()))
                .collect(),
            bars: data::bars(&stats.days, Range::Days, today),
        };
        let color = theme::get(cx).color;
        let colours = share::Colours {
            ground: color.conversation,
            text: color.text,
            quiet: color.text_subtle,
            accent: color.accent,
            line: color.border,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let drawn = cx
                .background_executor()
                .spawn(async move { share::png(&share::svg(&card, colours)) })
                .await;
            // Fails only once the page is gone.
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.copying = false;
                this.copied = Some(drawn.map(|png| {
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                        ImageFormat::Png,
                        png,
                    )));
                }));
                cx.notify();
            });
        })
        .detach();
    }

    fn rhythm_block(&self, stats: &UsageStats, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let facts = data::rhythm(&stats.hour_of_week);
        let mut block = Block::new("When you work");
        if facts.total == 0 {
            return block.row(setting("No requests recorded yet."), cx);
        }
        let max = stats
            .hour_of_week
            .iter()
            .flatten()
            .copied()
            .max()
            .unwrap_or(1)
            .max(1);
        let rows = stats.hour_of_week.iter().enumerate().map(|(day, hours)| {
            div()
                .flex()
                .items_center()
                .gap(t.space.half)
                .child(
                    div()
                        .w(t.control.xl.height)
                        .flex_none()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(*WEEKDAYS.get(day).unwrap_or(&"")),
                )
                .children(hours.iter().map(|n| {
                    let share = (*n as f32 / max as f32).sqrt();
                    let size = theme::icon::MD * (0.25 + 0.75 * share);
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .items_center()
                        .h(theme::icon::MD)
                        .children((*n > 0).then(|| {
                            div().size(size).rounded(t.radius.pill).bg(t.color.accent)
                        }))
                }))
        });
        let axis = div()
            .flex()
            .gap(t.space.half)
            .text_role(Role::Quiet, cx)
            .text_color(t.color.text_subtle)
            .child(div().w(t.control.xl.height).flex_none())
            .children([0, 6, 12, 18].map(|h| div().flex_1().child(clock(h))));
        let grid = div()
            .flex()
            .flex_col()
            .gap(t.space.half)
            .px(t.space.s4)
            .py(t.space.s3)
            .children(rows)
            .child(axis);
        block = block.line("when you work weekday hour rhythm", grid);
        let facts = [
            (
                "Busiest hour",
                format!("{}–{}", clock(facts.top_hour), clock(facts.top_hour + 1)),
            ),
            (
                "Busiest day",
                format!("{} · {}%", WEEKDAYS[facts.top_day], facts.top_day_share),
            ),
            ("Weekends", format!("{}% of requests", facts.weekend_share)),
            ("Midnight to 6 AM", format!("{}%", facts.night_share)),
        ];
        for (label, value) in facts {
            block = block.row(
                setting(label).control(div().text_color(t.color.text_muted).child(value)),
                cx,
            );
        }
        block
    }

    fn sources_block(&self, stats: &UsageStats, billed: u64, cx: &mut Context<Self>) -> Block {
        let known = billed.saturating_sub(stats.unattributed.tokens);
        let mut block = Block::new(format!("Where {} comes from", tokens(billed)))
            .row(
                setting("With a recorded model")
                    .hint(format!("{} · in the lists", tokens(known))),
                cx,
            );
        if stats.unattributed.requests > 0 {
            block = block.row(
                setting("Before Aurora saved which model answered").hint(format!(
                    "{} · {} requests",
                    tokens(stats.unattributed.tokens),
                    count(stats.unattributed.requests)
                )),
                cx,
            );
        }
        let providers = self.provider_names(cx);
        let (number, requests) =
            rows::provider_rows(&stats.requests_by_provider, &providers, str::to_string).1;
        if number > 0 {
            block = block.row(
                setting(format!(
                    "{number} removed {}",
                    if number == 1 { "provider" } else { "providers" }
                ))
                .hint(format!("{} requests", count(requests))),
                cx,
            );
        }
        block
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::clock;

    #[test]
    fn hours_read_on_a_twelve_hour_clock() {
        assert_eq!(clock(0), "12 AM");
        assert_eq!(clock(13), "1 PM");
        assert_eq!(clock(24), "12 AM");
    }
}
