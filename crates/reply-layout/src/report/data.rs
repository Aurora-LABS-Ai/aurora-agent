//! The sums behind a report (today's `data.ts`).

use std::collections::HashMap;

use serde_json::Value;

use super::{Aggregate, Chart, ChartKind, Filter, FilterKind, Format, Row, Style};

/// `1234567.5` as `1,234,567.5`, with `least` to `most` decimals.
fn grouped(value: f64, least: usize, most: usize) -> String {
    let mut text = format!("{:.*}", most, value.abs());
    if most > least {
        if let Some(dot) = text.find('.') {
            let keep = text.trim_end_matches('0').len().max(dot + 1 + least);
            text.truncate(keep);
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    let (whole, part) = match text.split_once('.') {
        Some((w, p)) => (w.to_string(), format!(".{p}")),
        None => (text, String::new()),
    };
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let negative = value < 0.0 && (out.chars().chain(part.chars())).any(|c| ('1'..='9').contains(&c));
    format!("{}{out}{part}", if negative { "-" } else { "" })
}

/// A cell or a sum, as written for people. Missing reads "Not available".
pub fn format_value(value: Option<&Value>, format: &Format) -> String {
    const NONE: &str = "Not available";
    let number = match value {
        None | Some(Value::Null) => return NONE.into(),
        Some(Value::String(s)) => return s.clone(),
        Some(Value::Number(n)) => n.as_f64(),
        Some(other) => return other.to_string(),
    };
    let Some(number) = number.filter(|n| n.is_finite()) else {
        return NONE.into();
    };
    let digits = usize::from(format.digits.unwrap_or(2).min(6));
    match format.style {
        Style::Number => grouped(number, 0, digits),
        Style::Percent => format!("{}%", grouped(number * 100.0, 0, digits)),
        Style::Duration => format!("{} ms", grouped(number, 0, digits)),
        Style::Bytes => {
            let step = if number == 0.0 {
                0
            } else {
                (number.abs().log(1024.0).floor().max(0.0) as usize).min(4)
            };
            let scaled = number / 1024f64.powi(step as i32);
            format!(
                "{} {}",
                grouped(scaled, 0, digits),
                ["B", "KiB", "MiB", "GiB", "TiB"][step]
            )
        }
        Style::Currency => {
            let code = format.currency.as_deref().unwrap_or("USD");
            let sign = match code {
                "USD" => "$".to_string(),
                "EUR" => "€".into(),
                "GBP" => "£".into(),
                "JPY" => "¥".into(),
                other => format!("{other} "),
            };
            let amount = grouped(number, digits, digits);
            match amount.strip_prefix('-') {
                Some(rest) => format!("-{sign}{rest}"),
                None => format!("{sign}{amount}"),
            }
        }
    }
}

fn finite(row: &Row, field: &str) -> Option<f64> {
    row.get(field)?.as_f64().filter(|n| n.is_finite())
}

pub fn aggregate(rows: &[&Row], field: Option<&str>, how: Aggregate) -> Option<f64> {
    if how == Aggregate::Count {
        return Some(rows.len() as f64);
    }
    let field = field?;
    if how == Aggregate::Distinct {
        let seen: std::collections::HashSet<String> = rows
            .iter()
            .filter_map(|r| r.get(field))
            .filter(|v| !v.is_null())
            .map(Value::to_string)
            .collect();
        return Some(seen.len() as f64);
    }
    let values: Vec<f64> = rows.iter().filter_map(|r| finite(r, field)).collect();
    if values.is_empty() {
        return (how == Aggregate::Sum && rows.is_empty()).then_some(0.0);
    }
    let sum: f64 = values.iter().sum();
    Some(match how {
        Aggregate::Average => sum / values.len() as f64,
        Aggregate::Min => values.iter().copied().fold(f64::INFINITY, f64::min),
        Aggregate::Max => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        _ => sum,
    })
}

/// What a filter is set to. Picks are cells as JSON text.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterValue {
    Text(String),
    Many(Vec<String>),
    Range(String, String),
}

impl FilterValue {
    pub fn is_set(&self) -> bool {
        match self {
            Self::Text(t) => !t.is_empty(),
            Self::Many(m) => !m.is_empty(),
            Self::Range(a, b) => !a.is_empty() || !b.is_empty(),
        }
    }
}

fn keeps(row: &Row, filter: &Filter, value: &FilterValue) -> bool {
    let cell = row.get(&filter.field).unwrap_or(&Value::Null);
    match value {
        _ if !value.is_set() => true,
        FilterValue::Many(picked) => picked.contains(&cell.to_string()),
        FilterValue::Range(low, high) => {
            if cell.is_null() {
                return false;
            }
            if filter.kind == FilterKind::Range {
                let bound = |text: &str| text.trim().replace(',', "").parse::<f64>().ok();
                cell.as_f64().is_some_and(|n| {
                    bound(low).is_none_or(|l| n >= l) && bound(high).is_none_or(|h| n <= h)
                })
            } else {
                // ISO dates compare in calendar order.
                let date: String = cell_text(cell).chars().take(10).collect();
                (low.is_empty() || date.as_str() >= low.as_str())
                    && (high.is_empty() || date.as_str() <= high.as_str())
            }
        }
        FilterValue::Text(text) if filter.kind == FilterKind::Search => {
            !cell.is_null() && cell_text(cell).to_lowercase().contains(&text.to_lowercase())
        }
        FilterValue::Text(picked) => cell.to_string() == *picked,
    }
}

pub(super) fn cell_text(cell: &Value) -> String {
    match cell {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn filter_rows<'a>(
    rows: &'a [Row],
    filters: &[Filter],
    values: &HashMap<String, FilterValue>,
) -> Vec<&'a Row> {
    rows.iter()
        .filter(|row| {
            filters
                .iter()
                .all(|f| values.get(&f.field).is_none_or(|v| keeps(row, f, v)))
        })
        .collect()
}

/// One category of a chart, with a value per measure.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub label: String,
    pub values: Vec<Option<f64>>,
    /// Where it sits on a scatter's number axis.
    pub x: f64,
}

/// The category a row belongs to.
pub fn label_of(row: &Row, field: &str) -> String {
    match row.get(field) {
        None | Some(Value::Null) => "Not available".into(),
        Some(cell) => cell_text(cell),
    }
}

pub fn points(rows: &[&Row], chart: &Chart) -> Vec<Point> {
    if chart.kind == ChartKind::Scatter {
        return rows
            .iter()
            .filter_map(|row| {
                let x = finite(row, &chart.x)?;
                Some(Point {
                    label: label_of(row, &chart.x),
                    values: chart.y.iter().map(|y| finite(row, y)).collect(),
                    x,
                })
            })
            .collect();
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&Row>> = HashMap::new();
    for row in rows {
        let label = label_of(row, &chart.x);
        if !groups.contains_key(&label) {
            order.push(label.clone());
        }
        groups.entry(label).or_default().push(row);
    }
    order
        .into_iter()
        .enumerate()
        .map(|(i, label)| Point {
            values: chart
                .y
                .iter()
                .map(|y| aggregate(&groups[&label], Some(y), chart.aggregate))
                .collect(),
            x: i as f64,
            label,
        })
        .collect()
}

/// Lowest and highest to draw, always with zero.
pub fn domain(points: &[Point], series: &[usize], stacked: bool) -> (f64, f64) {
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for point in points {
        let values = series.iter().filter_map(|&i| point.values.get(i).copied()?);
        if stacked {
            low = low.min(values.clone().filter(|v| *v < 0.0).sum());
            high = high.max(values.filter(|v| *v > 0.0).sum());
        } else {
            for value in values {
                low = low.min(value);
                high = high.max(value);
            }
        }
    }
    // Numbers too far apart to measure between draw on a plain axis.
    if low == high || !(high - low).is_finite() {
        (0.0, 1.0)
    } else {
        (low, high)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub low: f64,
    pub high: f64,
    pub ticks: Vec<f64>,
}

impl Axis {
    /// 0 to 1 from the low end.
    pub fn share(&self, value: f64) -> f32 {
        ((value - self.low) / (self.high - self.low)) as f32
    }
}

pub fn numeric_axis(low: f64, high: f64, target: usize) -> Axis {
    let span = if high > low { high - low } else { 1.0 };
    let raw = span / (target.max(2) - 1) as f64;
    let power = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|f| f * power >= raw)
        .unwrap_or(10.0)
        * power;
    let start = (low / step).floor() * step;
    let mut end = (high / step).ceil() * step;
    let count = (((end - start) / step).round() as usize + 1).min(12);
    if end <= start {
        end = start + step;
    }
    Axis {
        low: start,
        high: end,
        ticks: (0..count)
            .map(|i| {
                let tick = start + i as f64 * step;
                format!("{tick:.11e}").parse().unwrap_or(tick)
            })
            .collect(),
    }
}
