//! The arithmetic behind Profile (today's `profile/profile-data.ts`): streaks,
//! the chart's bars, this month against last, the weekly rhythm and the lists.

use std::collections::{BTreeSet, HashMap};

use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Day {
    pub date: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub turns: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ModelTotal {
    pub model: String,
    pub providers: Vec<String>,
    pub requests: u64,
    pub tokens: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cost_usd: f64,
    pub priced_requests: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ProviderUsage {
    pub provider_id: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub threads: u64,
    pub models: Vec<ProviderModel>,
}

/// What one provider served of one model.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ProviderModel {
    pub model: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ProjectUsage {
    pub root: Option<String>,
    pub surface: String,
    pub requests: u64,
    pub tokens: u64,
    pub cache_read_tokens: u64,
    pub threads: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ToolUsage {
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Cost {
    pub usd: f64,
    pub priced_requests: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Unattributed {
    pub requests: u64,
    pub tokens: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct UsageStats {
    pub total_threads: u64,
    pub lifetime_input_tokens: u64,
    pub lifetime_output_tokens: u64,
    pub lifetime_cache_read_tokens: u64,
    pub user_name: String,
    pub days: Vec<Day>,
    pub models: Vec<ModelTotal>,
    pub unattributed: Unattributed,
    pub requests_by_provider: Vec<ProviderUsage>,
    pub total_requests: u64,
    pub top_tools: Vec<ToolUsage>,
    /// Seven weekdays (Monday first) of 24 hours.
    pub hour_of_week: Vec<Vec<u64>>,
    pub projects: Vec<ProjectUsage>,
    pub cost: Cost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Range {
    Days,
    Weeks,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Metric {
    Tokens,
    Cache,
    Requests,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    /// The day, or the Monday that starts the week.
    pub date: NaiveDate,
    pub input: u64,
    pub output: u64,
    pub cache: u64,
    pub requests: u64,
}

impl Bar {
    fn empty(date: NaiveDate) -> Self {
        Bar {
            date,
            input: 0,
            output: 0,
            cache: 0,
            requests: 0,
        }
    }

    fn add(&mut self, day: Option<&Day>) {
        if let Some(day) = day {
            self.input += day.input_tokens;
            self.output += day.output_tokens;
            self.cache += day.cache_read_tokens;
            self.requests += day.turns;
        }
    }

    /// Billed tokens: input plus output.
    pub fn tokens(&self) -> u64 {
        self.input + self.output
    }

    pub fn value(&self, metric: Metric) -> u64 {
        match metric {
            Metric::Tokens => self.tokens(),
            Metric::Cache => self.cache,
            Metric::Requests => self.requests,
        }
    }
}

pub(crate) fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

/// Every slot of the range is drawn, quiet ones too.
pub(crate) fn bars(days: &[Day], range: Range, today: NaiveDate) -> Vec<Bar> {
    let by_date: HashMap<NaiveDate, &Day> = days
        .iter()
        .filter_map(|d| Some((day_of(&d.date)?, d)))
        .collect();
    let slot = |date: NaiveDate| {
        let mut bar = Bar::empty(date);
        bar.add(by_date.get(&date).copied());
        bar
    };
    match range {
        Range::Days | Range::Year => {
            let back = if range == Range::Days { 29 } else { 363 };
            (0..=back)
                .rev()
                .map(|n| slot(today - Duration::days(n)))
                .collect()
        }
        Range::Weeks => {
            let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
            (0..=25)
                .rev()
                .map(|n| {
                    let start = monday - Duration::weeks(n);
                    let mut bar = Bar::empty(start);
                    for i in 0..7 {
                        bar.add(by_date.get(&(start + Duration::days(i))).copied());
                    }
                    bar
                })
                .collect()
        }
    }
}

/// `(current, longest)` runs of active days. Today not yet used does not end
/// the current one.
pub(crate) fn streaks(days: &[Day], today: NaiveDate) -> (u64, u64) {
    let active: BTreeSet<NaiveDate> = days.iter().filter_map(|d| day_of(&d.date)).collect();
    let mut cursor = if active.contains(&today) {
        today
    } else {
        today - Duration::days(1)
    };
    let mut current = 0;
    while active.contains(&cursor) {
        current += 1;
        cursor -= Duration::days(1);
    }
    let (mut longest, mut run, mut before) = (0, 0, None);
    for date in active {
        run = if before == Some(date - Duration::days(1)) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        before = Some(date);
    }
    (current, longest)
}

/// `(this month's requests, last month's to the same day, percent change)`.
pub(crate) fn month_pace(days: &[Day], today: NaiveDate) -> (u64, u64, Option<i64>) {
    pace(days, today, |day| day.turns)
}

/// The same comparison for any figure of a day.
pub(crate) fn pace(
    days: &[Day],
    today: NaiveDate,
    figure: impl Fn(&Day) -> u64,
) -> (u64, u64, Option<i64>) {
    let (previous_year, previous_month) = if today.month() == 1 {
        (today.year() - 1, 12)
    } else {
        (today.year(), today.month() - 1)
    };
    let (mut now, mut before) = (0, 0);
    for day in days {
        let Some(date) = day_of(&day.date) else { continue };
        if (date.year(), date.month()) == (today.year(), today.month()) {
            now += figure(day);
        } else if (date.year(), date.month()) == (previous_year, previous_month)
            && date.day() <= today.day()
        {
            before += figure(day);
        }
    }
    let change = (before > 0)
        .then(|| ((now as f64 - before as f64) / before as f64 * 100.0).round() as i64);
    (now, before, change)
}

pub(crate) struct Rhythm {
    pub total: u64,
    pub top_day: usize,
    pub top_day_share: u64,
    pub top_hour: usize,
    pub weekend_share: u64,
    pub night_share: u64,
}

pub(crate) fn percent(part: u64, whole: u64) -> u64 {
    if whole == 0 {
        0
    } else {
        (part as f64 / whole as f64 * 100.0).round() as u64
    }
}

/// The first index of the largest value.
fn top(values: &[u64]) -> usize {
    let max = values.iter().copied().max().unwrap_or(0);
    values.iter().position(|v| *v == max).unwrap_or(0)
}

pub(crate) fn rhythm(grid: &[Vec<u64>]) -> Rhythm {
    let by_day: Vec<u64> = (0..7)
        .map(|d| grid.get(d).map_or(0, |row| row.iter().sum()))
        .collect();
    let by_hour: Vec<u64> = (0..24)
        .map(|h| grid.iter().map(|row| row.get(h).copied().unwrap_or(0)).sum())
        .collect();
    let total = by_day.iter().sum();
    let top_day = top(&by_day);
    Rhythm {
        total,
        top_day,
        top_day_share: percent(by_day[top_day], total),
        top_hour: top(&by_hour),
        weekend_share: percent(by_day[5] + by_day[6], total),
        night_share: percent(by_hour[..6].iter().sum(), total),
    }
}

/// 12_345_678 → "12.3M".
pub(crate) fn tokens(n: u64) -> String {
    let scaled = |unit: f64, suffix: &str| {
        let value = n as f64 / unit;
        if value < 100.0 {
            format!("{value:.1}{suffix}").replace(".0", "")
        } else {
            format!("{value:.0}{suffix}")
        }
    };
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => scaled(1e3, "K"),
        1_000_000..=999_999_999 => scaled(1e6, "M"),
        1_000_000_000..=999_999_999_999 => scaled(1e9, "B"),
        _ => scaled(1e12, "T"),
    }
}

/// 12345 → "12,345".
pub(crate) fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(crate) fn usd(n: f64) -> String {
    if !n.is_finite() || n <= 0.0 {
        "$0".into()
    } else if n < 0.01 {
        "<$0.01".into()
    } else if n < 10.0 {
        format!("${n:.2}")
    } else {
        format!("${}", count(n.round() as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str, turns: u64) -> Day {
        Day {
            date: date.into(),
            input_tokens: 100,
            output_tokens: 10,
            turns,
            ..Day::default()
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 10).unwrap() // a Tuesday
    }

    #[test]
    fn streaks_do_not_end_because_today_is_not_used_yet() {
        let days = [
            day("2026-03-01", 1),
            day("2026-03-02", 1),
            day("2026-03-03", 1),
            day("2026-03-08", 1),
            day("2026-03-09", 1),
        ];
        assert_eq!(streaks(&days, today()), (2, 3));
        assert_eq!(streaks(&[], today()), (0, 0));
    }

    #[test]
    fn bars_draw_quiet_slots_and_weeks_start_on_monday() {
        let days = [day("2026-03-09", 2), day("2026-03-10", 3), day("2026-03-01", 1)];
        let daily = bars(&days, Range::Days, today());
        assert_eq!(daily.len(), 30);
        assert_eq!(daily[29].requests, 3);
        assert_eq!(daily[29].tokens(), 110);
        let weekly = bars(&days, Range::Weeks, today());
        assert_eq!(weekly.len(), 26);
        assert_eq!(weekly[25].date, NaiveDate::from_ymd_opt(2026, 3, 9).unwrap());
        assert_eq!(weekly[25].requests, 5);
        // 1 March is a Sunday: it belongs to the week of 23 February.
        assert_eq!(weekly[23].requests, 1);
        assert_eq!(bars(&days, Range::Year, today()).len(), 364);
    }

    #[test]
    fn the_month_is_compared_to_the_same_day_of_the_last() {
        let days = [day("2026-02-05", 10), day("2026-02-20", 99), day("2026-03-02", 15)];
        assert_eq!(month_pace(&days, today()), (15, 10, Some(50)));
        assert_eq!(month_pace(&[], today()).2, None);
        // Any figure of a day is compared the same way: 110 tokens on each.
        let billed = |d: &Day| d.input_tokens + d.output_tokens;
        assert_eq!(pace(&days[..1], today(), billed), (0, 110, Some(-100)));
        assert_eq!(pace(&days, today(), billed), (110, 110, Some(0)));
    }

    #[test]
    fn numbers_read_as_today() {
        assert_eq!(tokens(999), "999");
        assert_eq!(tokens(1_000), "1K");
        assert_eq!(tokens(12_345_678), "12.3M");
        assert_eq!(tokens(3_720_000_000), "3.7B");
        assert_eq!(tokens(1_010_500_000_000), "1T");
        assert_eq!(tokens(9_996_000_000_000), "10T");
        assert_eq!(usd(0.0), "$0");
        assert_eq!(usd(0.004), "<$0.01");
        assert_eq!(usd(4.5), "$4.50");
        assert_eq!(usd(1259.0), "$1,259");
    }
}
