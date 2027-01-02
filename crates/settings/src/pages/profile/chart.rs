//! Activity: one figure over the last 30 days, 26 weeks or the year, as a line
//! with its average across it. Pointing at it reads a day; so do the arrows.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::Local;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::*;

use super::board;
use super::data::{self, count, tokens, Bar, Metric, Range, UsageStats};
use super::Profile;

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
    // The dashed line across the chart.
    let average = bars.iter().map(|b| b.value(metric)).sum::<u64>() / bars.len().max(1) as u64;
    format!(
        "{span} · {} billed · {} cache · {} requests · Average {} a {} · Peak {}, {}",
        tokens(sum(Bar::tokens)),
        tokens(sum(|b| b.cache)),
        count(sum(|b| b.requests)),
        figure(metric, average),
        if range == Range::Weeks { "week" } else { "day" },
        figure(metric, peak.value(metric)),
        peak.date.format("%b %-d")
    )
}

/// The top of the chart's scale: three even steps of a round size (1, 2 or 5
/// times a power of ten), the smallest that hold `most`. The lines across then
/// read 0, 500K, 1M, 1.5M and not 406K, 813K.
fn scale_top(most: u64) -> u64 {
    let third = (most as f64 / 3.0).max(1.0);
    let power = 10f64.powi(third.log10().floor() as i32);
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|times| times * power)
        .find(|step| *step >= third)
        .unwrap_or(10.0 * power);
    (step * 3.0).round() as u64
}

/// What the chart's own readout says of the slot under the pointer.
fn pointed(bar: &Bar, range: Range, cx: &App) -> Div {
    let t = theme::get(cx);
    let fact = |name: &'static str, value: String| {
        div()
            .flex()
            .justify_between()
            .gap(t.space.s5)
            .child(div().text_color(t.color.text_muted).child(name))
            .child(div().text_color(t.color.text).child(value))
    };
    div()
        .flex()
        .flex_col()
        .gap(t.space.half)
        .text_role(Role::Quiet, cx)
        .child(
            div()
                .text_role(Role::Label, cx)
                .text_color(t.color.text)
                .child(slot_label(bar, range)),
        )
        .child(fact("Billed", tokens(bar.tokens())))
        .child(fact("Input", tokens(bar.input)))
        .child(fact("Output", tokens(bar.output)))
        .child(fact("Cache read", tokens(bar.cache)))
        .child(fact("Requests", count(bar.requests)))
}

impl Profile {
    fn step(&mut self, by: isize, len: usize, cx: &mut Context<Self>) {
        let from = self.at.unwrap_or(len.saturating_sub(1));
        let next = from.saturating_add_signed(by).min(len.saturating_sub(1));
        self.at = Some(next);
        cx.notify();
    }

    pub(super) fn activity_panel(&mut self, stats: &UsageStats, cx: &mut Context<Self>) -> Div {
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
        let picks = div()
            .flex()
            .flex_wrap()
            .gap(t.space.s2)
            .child(metric_pick)
            .child(range_pick);

        let len = bars.len();
        let focus = self.chart.clone();
        let quiet = bars.iter().all(|b| b.value(metric) == 0);
        let stage = div()
            .id("profile-chart")
            .debug_selector(|| "profile-chart".into())
            .track_focus(&self.chart)
            .w_full()
            .h(theme::CHART_HEIGHT)
            .rounded(t.radius.xs)
            .border(theme::stroke::HAIRLINE)
            .border_color(t.color.transparent)
            .focus_visible(|s| s.border_color(t.color.focus))
            .on_click(move |_, window, cx| focus.focus(window, cx))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    "home" => -(len as isize),
                    "end" => len as isize,
                    _ => return,
                };
                cx.stop_propagation();
                this.step(by, len, cx);
            }));
        let stage = if quiet {
            stage
                .flex()
                .items_center()
                .justify_center()
                .child(board::nothing("No activity in this range", cx))
        } else {
            let average = bars.iter().map(|b| b.value(metric)).sum::<u64>() / len.max(1) as u64;
            let most = bars.iter().map(|b| b.value(metric)).max().unwrap_or(0);
            let mut chart = AreaChart::new(bars.clone())
                .id("profile-area")
                .accessibility_label(readout(&bars, None, range, metric))
                .x(|bar: &Bar| SharedString::from(bar.date.format("%b %-d").to_string()))
                .y(move |bar: &Bar| bar.value(metric) as f64)
                .stroke(t.color.accent)
                .fill(board::fade(&t.color))
                .natural()
                .y_axis(true)
                .y_domain(0.0, scale_top(most) as f64)
                // No room kept above the top: the lines stand on the round figures.
                .y_padding(0.0, 0.0)
                .y_tick_count(4)
                .y_tick_format(move |value: f64| figure(metric, value.max(0.0).round() as u64))
                .x_tick_count(6)
                .grid_dashed(false)
                // A new figure or range draws in again; new usage does not.
                .appear_key((range as u8, metric as u8))
                .tooltip_content(move |bar: &Bar, _, cx| pointed(bar, range, cx));
            if average > 0 {
                // The average, as the dashed line across.
                chart = chart.reference_line(average as f64);
            }
            stage.child(chart)
        };

        let body = div()
            .flex()
            .flex_col()
            .gap(t.space.s3)
            // With nothing in the range the chart's place says so, once.
            .children((!quiet).then(|| {
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_muted)
                    .child(readout(&bars, self.at, range, metric))
            }))
            .child(stage);
        board::panel(
            "Activity",
            "Includes deleted chats",
            Some(picks.into_any_element()),
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{readout, scale_top, Bar, Metric, Range};
    use chrono::NaiveDate;

    #[test]
    fn the_lines_across_the_chart_stand_at_round_figures() {
        // The steps are a third of these: 500K, 20, 5, 1 and 1.
        assert_eq!(scale_top(1_200_000), 1_500_000);
        assert_eq!(scale_top(40), 60);
        assert_eq!(scale_top(7), 15);
        assert_eq!(scale_top(3), 3);
        assert_eq!(scale_top(0), 3);
        // Nothing ever stands above the top line.
        for most in [1, 9, 10, 11, 99, 100, 101, 999_999, 1_000_000, 72_500_000_000] {
            assert!(scale_top(most) >= most, "{most}");
        }
    }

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
        assert!(readout(&bars, None, Range::Days, Metric::Requests)
            .ends_with("3 requests · Average 1 a day · Peak 3, Mar 10"));
        assert_eq!(
            readout(&[bar(9, 0)], None, Range::Weeks, Metric::Cache),
            "No activity in this range"
        );
    }
}
