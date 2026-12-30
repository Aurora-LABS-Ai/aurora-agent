//! Activity (today's `UsageChart.tsx`): a bar per day or week with the average
//! across it, or the year as a calendar. One Tab stop; the arrows read it.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::{Datelike, Local};
use gpui_kit::*;

use super::data::{self, count, tokens, Bar, Metric, Range, UsageStats};
use super::Profile;
use crate::block::Block;

fn slot_label(bar: &Bar, range: Range) -> String {
    if range == Range::Weeks {
        format!("Week of {}", bar.date.format("%b %-d"))
    } else {
        bar.date.format("%a, %b %-d").to_string()
    }
}

fn figure(metric: Metric, value: u64) -> String {
    if metric == Metric::Requests {
        count(value)
    } else {
        tokens(value)
    }
}

/// The top part of a bar that is output, `0` when the bar is not split.
fn out_share(bar: &Bar, metric: Metric) -> f32 {
    if metric != Metric::Tokens || bar.tokens() == 0 {
        return 0.0;
    }
    (bar.output as f32 / bar.tokens() as f32).max(0.06)
}

/// The line above the chart: the slot pointed at, or the whole range.
fn readout(bars: &[Bar], at: Option<usize>, range: Range, metric: Metric) -> String {
    if let Some(bar) = at.and_then(|at| bars.get(at)) {
        if bar.requests == 0 {
            return format!("{} · no activity", slot_label(bar, range));
        }
        return format!(
            "{} · {} billed ({} in · {} out) · {} cache · {} requests",
            slot_label(bar, range),
            tokens(bar.tokens()),
            tokens(bar.input),
            tokens(bar.output),
            tokens(bar.cache),
            count(bar.requests)
        );
    }
    let Some(peak) = bars
        .iter()
        .filter(|b| b.requests > 0)
        .max_by_key(|b| b.value(metric))
    else {
        return "No activity in this range".into();
    };
    let span = match range {
        Range::Days => "Last 30 days",
        Range::Weeks => "Last 26 weeks",
        Range::Year => "Last 52 weeks",
    };
    let sum = |pick: fn(&Bar) -> u64| bars.iter().map(pick).sum::<u64>();
    format!(
        "{span} · {} billed · {} cache · {} requests · Peak {}, {}",
        tokens(sum(Bar::tokens)),
        tokens(sum(|b| b.cache)),
        count(sum(|b| b.requests)),
        figure(metric, peak.value(metric)),
        peak.date.format("%b %-d")
    )
}

/// Quartiles of the active days, so one huge day does not wash out the rest.
/// 0 is a quiet day, 4 the busiest kind.
fn levels(values: &[u64]) -> impl Fn(u64) -> usize {
    let mut sorted: Vec<u64> = values.iter().copied().filter(|v| *v > 0).collect();
    sorted.sort_unstable();
    let at = |share: f64| {
        sorted
            .get((share * sorted.len().saturating_sub(1) as f64) as usize)
            .copied()
            .unwrap_or(0)
    };
    let cuts = [at(0.25), at(0.5), at(0.8)];
    move |value| match value {
        0 => 0,
        v => 1 + cuts.iter().filter(|cut| v > **cut).count(),
    }
}

fn shade(level: usize, color: &theme::Colors) -> Hsla {
    match level {
        0 => color.quiet,
        1 => color.accent.opacity(theme::opacity::FAINT),
        2 => color.accent.opacity(theme::opacity::DIM),
        3 => color.accent.opacity(theme::opacity::SOFT),
        _ => color.accent,
    }
}

impl Profile {
    fn step(&mut self, by: isize, len: usize, cx: &mut Context<Self>) {
        let from = self.at.unwrap_or(len.saturating_sub(1));
        let next = from.saturating_add_signed(by).min(len.saturating_sub(1));
        self.at = Some(next);
        cx.notify();
    }

    fn point(page: &Entity<Self>, at: usize) -> impl Fn(&bool, &mut Window, &mut App) {
        let page = page.clone();
        move |over, _, cx| {
            if *over {
                page.update(cx, |this, cx| {
                    this.at = Some(at);
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn activity_block(&mut self, stats: &UsageStats, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let (range, metric) = (self.range, self.metric);
        let bars = data::bars(&stats.days, range, Local::now().date_naive());
        let page = cx.entity();

        let metric_pick = ui::segmented(
            "profile-metric",
            "Measure",
            [
                ("tokens", "Billed tokens"),
                ("cache", "Cache reads"),
                ("requests", "Requests"),
            ],
            match metric {
                Metric::Tokens => "tokens",
                Metric::Cache => "cache",
                Metric::Requests => "requests",
            },
        )
        .on_change({
            let page = page.clone();
            move |v, _, cx| {
                page.update(cx, |this, cx| {
                    this.metric = match v.as_ref() {
                        "cache" => Metric::Cache,
                        "requests" => Metric::Requests,
                        _ => Metric::Tokens,
                    };
                    this.at = None;
                    cx.notify();
                });
            }
        });
        let range_pick = ui::segmented(
            "profile-range",
            "Range",
            [("days", "30 days"), ("weeks", "26 weeks"), ("year", "Year")],
            match range {
                Range::Days => "days",
                Range::Weeks => "weeks",
                Range::Year => "year",
            },
        )
        .on_change({
            let page = page.clone();
            move |v, _, cx| {
                page.update(cx, |this, cx| {
                    this.range = match v.as_ref() {
                        "weeks" => Range::Weeks,
                        "year" => Range::Year,
                        _ => Range::Days,
                    };
                    this.at = None;
                    cx.notify();
                });
            }
        });

        let body = div()
            .flex()
            .flex_col()
            .gap(t.space.s3)
            .px(t.space.s4)
            .py(t.space.s3)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.space.s2)
                    .child(metric_pick)
                    .child(range_pick),
            )
            .child(
                div()
                    .text_role(Role::Help, cx)
                    .text_color(t.color.text_muted)
                    .child(readout(&bars, self.at, range, metric)),
            );

        let len = bars.len();
        // In the year a column is a week and a row a weekday.
        let (across, down) = if range == Range::Year {
            (7, 1)
        } else {
            (1, 0)
        };
        let focus = self.chart.clone();
        let stage = div()
            .id("profile-chart")
            .track_focus(&self.chart)
            .rounded(t.radius.xxs)
            .border(theme::stroke::HAIRLINE)
            .border_color(t.color.transparent)
            .focus_visible(|s| s.border_color(t.color.focus))
            .on_click(move |_, window, cx| focus.focus(window, cx))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.key.as_str() {
                    "left" => -across,
                    "right" => across,
                    "up" if down > 0 => -down,
                    "down" if down > 0 => down,
                    "home" => -(len as isize),
                    "end" => len as isize,
                    _ => return,
                };
                cx.stop_propagation();
                this.step(by, len, cx);
            }));

        let body = if range == Range::Year {
            body.child(stage.child(self.year(&bars, metric, cx)))
                .child(year_foot(&bars, cx))
        } else {
            body.child(stage.child(self.columns(&bars, metric, cx)))
                .child(axis(&bars, range, cx))
        };
        Block::new("Activity")
            .description("Includes deleted chats.")
            .line("activity chart daily weekly year billed tokens cache requests", body)
    }

    fn columns(&self, bars: &[Bar], metric: Metric, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx).clone();
        let page = cx.entity();
        let max = bars.iter().map(|b| b.value(metric)).max().unwrap_or(0).max(1);
        let average = bars.iter().map(|b| b.value(metric)).sum::<u64>() / bars.len().max(1) as u64;
        let columns = bars.iter().enumerate().map(|(at, bar)| {
            let share = bar.value(metric) as f32 / max as f32;
            let on = self.at == Some(at);
            div()
                .id(("bar-slot", at))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .px(theme::stroke::HAIRLINE)
                .on_hover(Self::point(&page, at))
                .child({
                    // Output on top of input, for billed tokens only (today's
                    // chart); a sliver of output stays on a day of nearly all
                    // input.
                    let out = out_share(bar, metric);
                    let full = if on {
                        t.color.text
                    } else if bar.value(metric) == 0 {
                        t.color.transparent
                    } else {
                        t.color.accent
                    };
                    let below = if out > 0.0 { full.opacity(theme::opacity::DIM) } else { full };
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .h(relative(share))
                        .rounded(t.radius.xxs)
                        .overflow_hidden()
                        .children((out > 0.0).then(|| div().flex_none().w_full().h(relative(out)).bg(full)))
                        .child(div().flex_1().w_full().bg(below))
                })
        });
        let mut chart = div()
            .relative()
            .flex()
            .items_end()
            .w_full()
            .h(theme::BLOCK_MAX_HEIGHT * 0.4)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(t.color.border)
            .children(columns);
        if average > 0 {
            chart = chart.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(relative(average as f32 / max as f32))
                    .flex()
                    .justify_end()
                    .border_b(theme::stroke::HAIRLINE)
                    .border_color(t.color.border_strong)
                    .text_role(Role::Quiet, cx)
                    .child(
                        // On its own fill, so a bar behind it does not hide it.
                        div()
                            .px(t.space.s1)
                            .rounded(t.radius.xxs)
                            .bg(t.color.card)
                            .text_color(t.color.text_muted)
                            .child(format!(
                                "avg {}/{}",
                                figure(metric, average),
                                if self.range == Range::Weeks {
                                    "wk"
                                } else {
                                    "day"
                                }
                            )),
                    ),
            );
        }
        chart
    }

    /// A column per week, Monday at the top, months named above.
    fn year(&self, bars: &[Bar], metric: Metric, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx).clone();
        let page = cx.entity();
        let values: Vec<u64> = bars.iter().map(|b| b.value(metric)).collect();
        let level = levels(&values);
        // The first week starts part-way down, on the first day's weekday.
        let offset = bars
            .first()
            .map_or(0, |b| b.date.weekday().num_days_from_monday() as usize);
        let side = t.space.s2h;
        let weeks = (bars.len() + offset).div_ceil(7);
        let mut month = 0;
        let columns = (0..weeks).map(|week| {
            let first = (week * 7).saturating_sub(offset);
            let name = bars.get(first).filter(|b| b.date.month() != month).map(|b| {
                month = b.date.month();
                b.date.format("%b").to_string()
            });
            let mut column = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(theme::stroke::THICK)
                .child(
                    div().relative().h(t.space.s4).children(name.map(|name| {
                        div()
                            .absolute()
                            .whitespace_nowrap()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(name)
                    })),
                );
            for day in 0..7 {
                let slot = week * 7 + day;
                let cell = div().w_full().h(side);
                let at = slot.checked_sub(offset).filter(|at| *at < bars.len());
                column = column.child(match at {
                    None => cell.into_any_element(),
                    Some(at) => cell
                        .id(("day", at))
                        .rounded(t.radius.xxs)
                        .border(theme::stroke::HAIRLINE)
                        .border_color(if self.at == Some(at) {
                            t.color.text
                        } else {
                            t.color.transparent
                        })
                        .bg(shade(level(values[at]), &t.color))
                        .on_hover(Self::point(&page, at))
                        .into_any_element(),
                });
            }
            column
        });
        div()
            .flex()
            .w_full()
            .gap(theme::stroke::THICK)
            .children(columns)
    }
}

fn axis(bars: &[Bar], range: Range, cx: &App) -> Div {
    let t = theme::get(cx);
    let edge = |bar: Option<&Bar>| {
        bar.map(|b| b.date.format("%b %-d").to_string())
            .unwrap_or_default()
    };
    div()
        .flex()
        .justify_between()
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_subtle)
        .child(edge(bars.first()))
        .child(edge(bars.get(bars.len() / 2)))
        .child(if range == Range::Weeks {
            "This week"
        } else {
            "Today"
        })
}

/// How many days were used, and what the shades mean.
fn year_foot(bars: &[Bar], cx: &App) -> Div {
    let t = theme::get(cx);
    let active = bars.iter().filter(|b| b.requests > 0).count() as u64;
    div()
        .flex()
        .flex_wrap()
        .justify_between()
        .gap(t.space.s2)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_subtle)
        .child(format!("{} active days in 52 weeks", count(active)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space.half)
                .child("Less")
                .children((0..5).map(|level| {
                    div()
                        .size(t.space.s2h)
                        .rounded(t.radius.xxs)
                        .bg(shade(level, &t.color))
                }))
                .child("More"),
        )
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{levels, out_share, readout, Bar, Metric, Range};
    use chrono::NaiveDate;

    #[test]
    fn the_readout_names_the_slot_or_the_peak() {
        let bar = |day, requests| Bar {
            date: NaiveDate::from_ymd_opt(2026, 3, day).unwrap(),
            input: 100 * requests,
            output: 0,
            cache: 0,
            requests,
        };
        let bars = [bar(9, 0), bar(10, 3)];
        assert_eq!(
            readout(&bars, Some(0), Range::Days, Metric::Tokens),
            "Mon, Mar 9 · no activity"
        );
        assert!(readout(&bars, None, Range::Days, Metric::Requests).ends_with("Peak 3, Mar 10"));
        assert_eq!(
            readout(&[bar(9, 0)], None, Range::Weeks, Metric::Cache),
            "No activity in this range"
        );
    }

    #[test]
    fn a_bar_is_split_for_billed_tokens_only_and_output_never_vanishes() {
        let date = NaiveDate::from_ymd_opt(2026, 3, 9).unwrap();
        let bar = |input, output| Bar { date, input, output, cache: 0, requests: 1 };
        assert_eq!(out_share(&bar(75, 25), Metric::Tokens), 0.25);
        assert_eq!(out_share(&bar(100_000, 1), Metric::Tokens), 0.06);
        assert_eq!(out_share(&bar(75, 25), Metric::Requests), 0.0);
        assert_eq!(out_share(&bar(0, 0), Metric::Tokens), 0.0);
    }

    #[test]
    fn one_huge_day_does_not_wash_out_the_rest() {
        let level = levels(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1_000_000]);
        assert_eq!(level(0), 0);
        assert_eq!((level(2), level(5), level(8), level(1_000_000)), (1, 2, 3, 4));
    }
}
