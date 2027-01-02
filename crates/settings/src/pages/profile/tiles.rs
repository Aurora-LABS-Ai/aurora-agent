//! The figures at the top of the board: one tile each, with how it moved and
//! its last 30 days.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::NaiveDate;
use gpui_kit::*;

use super::board;
use super::data::{self, count, percent, tokens, Bar, Day, Range, UsageStats};

/// What a tile draws under its figure.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Trend {
    /// The figure on each of the last days.
    Line(Vec<u64>),
    /// Whether each of the last days was used.
    Days(Vec<bool>),
    /// A share from 0 to 1.
    Meter(f32),
}

/// A word beside the figure: what it says, how it ended, and what it means.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Chip {
    pub words: String,
    pub tone: ui::Tone,
    pub meaning: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tile {
    pub label: &'static str,
    pub value: String,
    pub chip: Option<Chip>,
    pub trend: Trend,
    /// The quiet line under the trend.
    pub sub: String,
}

/// How a figure moved against the same days of last month. More use is
/// neither good nor bad, so it is said without a colour.
fn moved(days: &[Day], today: NaiveDate, figure: impl Fn(&Day) -> u64) -> Option<Chip> {
    let change = data::pace(days, today, figure).2?;
    Some(Chip {
        words: format!("{} {}%", if change >= 0 { "↑" } else { "↓" }, change.abs()),
        tone: ui::Tone::Neutral,
        meaning: "Against the same days of last month",
    })
}

fn each(bars: &[Bar], figure: impl Fn(&Bar) -> u64) -> Vec<u64> {
    bars.iter().map(figure).collect()
}

/// The five figures, in the order they are read.
pub(super) fn tiles(stats: &UsageStats, today: NaiveDate) -> Vec<Tile> {
    let input = stats.lifetime_input_tokens;
    let output = stats.lifetime_output_tokens;
    let cache = stats.lifetime_cache_read_tokens;
    let billed = input + output;
    let requests = stats.total_requests;
    let priced = stats.cost.priced_requests;
    let bars = data::bars(&stats.days, Range::Days, today);
    let (month, ..) = data::month_pace(&stats.days, today);
    let (current, longest) = data::streaks(&stats.days, today);
    let hit = percent(cache, cache + input);
    let day = |n: u64, one: &'static str, many: &'static str| if n == 1 { one } else { many };

    vec![
        Tile {
            label: "Billed tokens",
            value: tokens(billed),
            chip: moved(&stats.days, today, |d| d.input_tokens + d.output_tokens),
            trend: Trend::Line(each(&bars, Bar::tokens)),
            sub: format!("{} input · {} output", tokens(input), tokens(output)),
        },
        Tile {
            label: "Cache reads",
            value: tokens(cache),
            chip: (cache + input > 0).then(|| Chip {
                words: format!("{hit}% hit"),
                // Most of the input read from cache is the cheaper way round.
                tone: if hit >= 50 {
                    ui::Tone::Success
                } else {
                    ui::Tone::Neutral
                },
                meaning: "The share of input that was read from cache",
            }),
            trend: Trend::Line(each(&bars, |b| b.cache)),
            sub: if input > 0 {
                format!("{:.1}× your billed input", cache as f64 / input as f64)
            } else {
                "Nothing read from cache yet".into()
            },
        },
        Tile {
            label: "Requests",
            value: count(requests),
            chip: moved(&stats.days, today, |d| d.turns),
            trend: Trend::Line(each(&bars, |b| b.requests)),
            sub: format!("{} in {}", count(month), today.format("%B")),
        },
        Tile {
            label: "Cost at list prices",
            value: if priced > 0 {
                data::usd(stats.cost.usd)
            } else {
                "—".into()
            },
            chip: None,
            trend: Trend::Meter(priced as f32 / requests.max(1) as f32),
            sub: if priced > 0 {
                format!("{} of {} requests priced", count(priced), count(requests))
            } else {
                "Set prices on your models to see cost".into()
            },
        },
        Tile {
            label: "Streak",
            value: format!("{current} {}", day(current, "day", "days")),
            chip: (longest > current).then(|| Chip {
                words: format!("longest {longest}"),
                tone: ui::Tone::Neutral,
                meaning: "Your longest run of days in a row",
            }),
            trend: Trend::Days(bars.iter().map(|b| b.requests > 0).collect()),
            sub: {
                let active = stats.days.len() as u64;
                format!("{} active {}", count(active), day(active, "day", "days"))
            },
        },
    ]
}

fn trend(at: usize, tile: &Tile, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    match &tile.trend {
        Trend::Line(values) => board::spark(at, values, cx),
        Trend::Days(days) => div()
            .flex()
            .w_full()
            .gap(t.space.half)
            .children(days.iter().map(|used| {
                div()
                    .flex_1()
                    .h(t.space.s2)
                    .rounded(t.radius.xxs)
                    .bg(if *used { t.color.accent } else { t.color.quiet })
            }))
            .into_any_element(),
        Trend::Meter(share) => {
            ui::progress(("profile-meter", at), tile.label, *share, cx).into_any_element()
        }
    }
}

pub(super) fn tile(at: usize, tile: &Tile, cx: &App) -> Div {
    let t = theme::get(cx);
    let chip = tile.chip.as_ref().map(|chip| {
        div()
            .id(("profile-chip", at))
            .flex_none()
            .tooltip(ui::tooltip(chip.meaning))
            .child(ui::badge(chip.words.clone(), chip.tone, cx))
    });
    ui::card(cx)
        .flex_1()
        .min_w(theme::TILE_MIN_WIDTH)
        .p(t.space.s4)
        .gap(t.space.s2)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.space.s2)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_muted)
                        .child(tile.label),
                )
                .children(chip),
        )
        .child(
            div()
                .truncate()
                .text_role(Role::Page, cx)
                .text_color(t.color.text)
                .child(tile.value.clone()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .justify_end()
                .w_full()
                .h(theme::SPARK_HEIGHT)
                .child(trend(at, tile, cx)),
        )
        .child(
            div()
                .truncate()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_subtle)
                .child(tile.sub.clone()),
        )
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{tiles, Trend};
    use crate::pages::profile::data::{Cost, Day, UsageStats};
    use aurora_ui::Tone;
    use chrono::NaiveDate;

    fn day(date: &str, input: u64, cache: u64, turns: u64) -> Day {
        Day {
            date: date.into(),
            input_tokens: input,
            output_tokens: 0,
            cache_read_tokens: cache,
            turns,
        }
    }

    #[test]
    fn each_figure_says_how_it_moved_and_draws_its_days() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        let stats = UsageStats {
            lifetime_input_tokens: 1_000,
            lifetime_cache_read_tokens: 3_000,
            total_requests: 30,
            days: vec![
                day("2026-02-05", 400, 0, 10),
                day("2026-03-09", 300, 1_000, 5),
                day("2026-03-10", 300, 2_000, 15),
            ],
            ..UsageStats::default()
        };
        let all = tiles(&stats, today);
        let names: Vec<&str> = all.iter().map(|t| t.label).collect();
        assert_eq!(
            names,
            ["Billed tokens", "Cache reads", "Requests", "Cost at list prices", "Streak"]
        );
        // 600 this month against 400 on the same days of the last one.
        let chip = all[0].chip.as_ref().unwrap();
        assert_eq!((chip.words.as_str(), chip.tone), ("↑ 50%", Tone::Neutral));
        // 3,000 of 4,000 input tokens came from cache: said in green.
        let chip = all[1].chip.as_ref().unwrap();
        assert_eq!((chip.words.as_str(), chip.tone), ("75% hit", Tone::Success));
        assert_eq!(all[2].chip.as_ref().unwrap().words, "↑ 100%");
        assert_eq!(all[2].sub, "20 in March");
        // The trend is the last 30 days, today last.
        let Trend::Line(requests) = &all[2].trend else {
            panic!("requests draw a line");
        };
        assert_eq!((requests.len(), requests[28], requests[29]), (30, 5, 15));
        // No price on anything: a dash, and what to do about it.
        assert_eq!(all[3].value, "—");
        assert_eq!(all[3].sub, "Set prices on your models to see cost");
        assert_eq!(all[3].trend, Trend::Meter(0.0));
        // Two days in a row; nothing longer, so no word about a longest run.
        assert_eq!(all[4].value, "2 days");
        assert_eq!(all[4].chip, None);
        assert_eq!(all[4].sub, "3 active days");
    }

    #[test]
    fn a_price_and_a_first_month_read_without_made_up_figures() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        let stats = UsageStats {
            total_requests: 4,
            cost: Cost { usd: 4.5, priced_requests: 1 },
            days: vec![day("2026-03-10", 0, 0, 4)],
            ..UsageStats::default()
        };
        let all = tiles(&stats, today);
        // Nothing last month to compare with: no arrow at all.
        assert_eq!(all[0].chip, None);
        assert_eq!(all[2].chip, None);
        // Nothing in, nothing cached: no hit rate of zero over zero.
        assert_eq!(all[1].chip, None);
        assert_eq!(all[1].sub, "Nothing read from cache yet");
        assert_eq!(all[3].value, "$4.50");
        assert_eq!(all[3].sub, "1 of 4 requests priced");
        assert_eq!(all[3].trend, Trend::Meter(0.25));
        assert_eq!(all[4].value, "1 day");
        assert_eq!(all[4].sub, "1 active day");
    }
}
