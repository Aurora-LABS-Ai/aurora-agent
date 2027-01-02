//! "When you work": requests by weekday and hour as a grid of shades, and the
//! four things it says.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use super::board;
use super::data::{self, count, UsageStats};

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn clock(hour: usize) -> String {
    let h = hour % 24;
    let twelve = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{twelve} {}", if h < 12 { "AM" } else { "PM" })
}

/// Quartiles of the hours that were used, so one huge hour does not wash out
/// the rest. 0 is a quiet hour, 4 the busiest kind.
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

/// One colour, more of it for more.
fn shade(level: usize, color: &theme::Colors) -> Hsla {
    match level {
        0 => color.quiet,
        1 => color.accent.opacity(theme::opacity::FAINT),
        2 => color.accent.opacity(theme::opacity::DIM),
        3 => color.accent.opacity(theme::opacity::SOFT),
        _ => color.accent,
    }
}

/// What a square says when pointed at.
fn hour_words(day: usize, hour: usize, requests: u64) -> String {
    format!(
        "{} {}–{} · {}",
        WEEKDAYS.get(day).copied().unwrap_or_default(),
        clock(hour),
        clock(hour + 1),
        match requests {
            0 => "no requests".to_string(),
            1 => "1 request".to_string(),
            n => format!("{} requests", count(n)),
        }
    )
}

pub(super) fn rhythm_panel(stats: &UsageStats, cx: &App) -> Div {
    let t = theme::get(cx);
    let facts = data::rhythm(&stats.hour_of_week);
    if facts.total == 0 {
        return board::panel(
            "When you work",
            "",
            None,
            board::nothing("No requests recorded yet.", cx),
            cx,
        );
    }
    let all: Vec<u64> = stats.hour_of_week.iter().flatten().copied().collect();
    let level = levels(&all);
    let name_width = t.control.md.height;

    let rows = stats.hour_of_week.iter().enumerate().map(|(day, hours)| {
        div()
            .flex()
            .items_center()
            .gap(t.space.half)
            .child(
                div()
                    .w(name_width)
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(WEEKDAYS.get(day).copied().unwrap_or_default()),
            )
            .children(hours.iter().enumerate().map(|(hour, requests)| {
                div()
                    .id(("profile-hour", day * 24 + hour))
                    .flex_1()
                    .h(t.space.s4)
                    .rounded(t.radius.xs)
                    .bg(shade(level(*requests), &t.color))
                    .tooltip(ui::tooltip(hour_words(day, hour, *requests)))
            }))
    });
    let axis = div()
        .flex()
        .gap(t.space.half)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_subtle)
        .child(div().w(name_width).flex_none())
        .children([0, 6, 12, 18].map(|h| div().flex_1().child(clock(h))));
    let scale = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(t.space.half)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_subtle)
        .child("Less")
        .children((0..5).map(|level| {
            div()
                .size(t.space.s2h)
                .rounded(t.radius.xxs)
                .bg(shade(level, &t.color))
        }))
        .child("More");

    let said = [
        (
            "Busiest hour",
            format!("{}–{}", clock(facts.top_hour), clock(facts.top_hour + 1)),
        ),
        (
            "Busiest day",
            format!(
                "{} · {}%",
                WEEKDAYS[facts.top_day.min(6)],
                facts.top_day_share
            ),
        ),
        ("Weekends", format!("{}%", facts.weekend_share)),
        ("Midnight to 6 AM", format!("{}%", facts.night_share)),
    ];
    let said = div().flex().flex_wrap().gap(t.space.s3).children(said.map(
        |(name, value)| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(theme::MENU_WIDTH * 0.45)
                .child(
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(name),
                )
                .child(
                    div()
                        .text_role(Role::Strong, cx)
                        .text_color(t.color.text)
                        .child(value),
                )
        },
    ));

    let body = div()
        .flex()
        .flex_col()
        .gap(t.space.s3)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.space.half)
                .children(rows)
                .child(axis),
        )
        .child(scale)
        .child(said);
    board::panel(
        "When you work",
        "Requests by hour, local time",
        None,
        body,
        cx,
    )
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{clock, hour_words, levels};

    #[test]
    fn hours_read_on_a_twelve_hour_clock() {
        assert_eq!(clock(0), "12 AM");
        assert_eq!(clock(13), "1 PM");
        assert_eq!(clock(24), "12 AM");
        assert_eq!(hour_words(1, 23, 1_200), "Tue 11 PM–12 AM · 1,200 requests");
        assert_eq!(hour_words(6, 4, 1), "Sun 4 AM–5 AM · 1 request");
        assert_eq!(hour_words(0, 0, 0), "Mon 12 AM–1 AM · no requests");
    }

    #[test]
    fn one_huge_hour_does_not_wash_out_the_rest() {
        let level = levels(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1_000_000]);
        assert_eq!(level(0), 0);
        assert_eq!((level(2), level(5), level(8), level(1_000_000)), (1, 2, 3, 4));
    }
}
