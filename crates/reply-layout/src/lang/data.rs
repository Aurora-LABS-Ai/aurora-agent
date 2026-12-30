//! Row parts, stats, plot, split, grid and chips.

use super::expr::{Call, Value};
use super::model::{
    Cell, Chip, GridRow, Mark, PartKind, Plot, Segment, Series, Stat, YesNo,
};
use super::reader::Reader;
use crate::fence::{parse_kind, Item, Kind};
use crate::live::{evaluate_formula, format_live, read_number, sample_curve};
use crate::text::{fields, read_tone, split_fields, split_tone};

const MAX_STATS: usize = 8;
const MAX_CURVES: usize = 6;
const MAX_MARKS: usize = 8;
const MAX_SEGMENTS: usize = 6;
const MAX_GRID_COLUMNS: usize = 12;
const MAX_GRID_ROWS: usize = 16;
const MAX_CHIPS: usize = 16;
/// A one-field line the fence parsers take as the title; replaced after.
const TITLE_SLOT: &str = "title";

pub(super) fn row_kind(name: &str) -> Option<Kind> {
    Some(match name {
        "Facts" => Kind::Facts,
        "Flow" => Kind::Flow,
        "Note" => Kind::Note,
        "Bars" => Kind::Bars,
        "Pairs" => Kind::Pairs,
        "Compare" => Kind::Compare,
        "Checklist" => Kind::Checklist,
        "Timeline" => Kind::Timeline,
        "Tree" => Kind::Tree,
        _ => return None,
    })
}

pub(super) fn row_part(reader: &mut Reader, kind: Kind, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, rest) = reader.titled(&call.args);
    let mut rows = Vec::new();
    for item in reader.list(list).unwrap_or_default() {
        match reader.text(Some(&item)) {
            None => reader.problem(format!("{key} — a {} row is text in quotes", call.name)),
            Some(row) if !row.trim().is_empty() => rows.push(row.replace('\n', " ")),
            Some(_) => {}
        }
    }
    let empty = rows.is_empty();
    if kind != Kind::Flow {
        rows.insert(0, TITLE_SLOT.to_string());
    }
    if kind == Kind::Note {
        if let Some(closing) = reader.words(call.args.get(rest)) {
            rows.push(closing.replace('|', "\\|"));
        }
    }
    if empty && rows.len() <= 1 && title.is_empty() {
        return None;
    }
    let mut block = parse_kind(kind, &rows.join("\n"), true);
    block.set_title(&title);
    if block.is_empty() {
        for problem in &block.problems {
            reader.problem(format!("{key}: {problem}"));
        }
        return None;
    }
    Some(PartKind::Block {
        heading: (kind == Kind::Flow && !title.is_empty()).then_some(title),
        block,
    })
}

pub(super) fn stats(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, _) = reader.titled(&call.args);
    let mut stats = Vec::new();
    for stat in reader.calls(list, "Stat", key) {
        let label = reader.words(stat.args.first());
        let value = reader.text(stat.args.get(1));
        let (Some(label), Some(value)) = (label, value) else {
            reader.problem(format!("{key} — a stat is Stat(\"Label\", value)"));
            continue;
        };
        if stats.len() >= MAX_STATS {
            reader.problem(format!("{key} — more than {MAX_STATS} stats"));
            break;
        }
        let note = reader.words(stat.option("note", 2));
        let tone = read_tone(&reader.raw(stat.option("tone", 3)).unwrap_or_default());
        let delta = reader.words(stat.kw(&["delta"]));
        let badge = reader.words(stat.kw(&["badge"]));
        stats.push(Stat {
            label,
            value,
            note,
            tone,
            delta,
            badge,
        });
    }
    let cols = reader
        .number(call.kw(&["cols", "columns"]))
        .filter(|c| (1.0..=4.0).contains(c))
        .map(|c| c.round() as u8);
    (!stats.is_empty()).then(|| PartKind::Stats {
        title: (!title.is_empty()).then_some(title),
        cols,
        stats,
    })
}

pub(super) fn plot(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, rest) = reader.titled(&call.args);
    let axis_text = reader.raw(call.args.get(rest)).unwrap_or_default();
    let mut axis = split_fields(&axis_text).into_iter();
    let axis_label = axis.next().unwrap_or_default();
    let mut end = |fallback: &str| {
        let text = axis.next().filter(|t| !t.is_empty());
        evaluate_formula(text.as_deref().unwrap_or(fallback), &reader.scope)
    };
    let (from, to) = (end("-10"), end("10"));
    let (from, to) = match (from, to) {
        (Ok(from), Ok(to)) if to > from => (from, to),
        (from, to) => {
            if reader.closed || (from.is_ok() && to.is_ok()) {
                reader.problem(format!(
                    "{key} — the axis is \"Label | from | to\", with to larger than from"
                ));
            }
            return None;
        }
    };
    // Plot(title, curves, axis, "unit", marks) or Plot(title, curves, axis, marks).
    let fourth_at = call.args.get(rest + 1);
    let fourth = reader.resolve(fourth_at);
    let fourth_is_list = matches!(fourth, Some(Value::List(_)));
    let unit = reader.raw(call.kw(&["unit"])).or_else(|| {
        (fourth.is_some() && !fourth_is_list)
            .then(|| reader.raw(fourth_at))
            .flatten()
    });
    let marks_at = call.kw(&["marks"]).or_else(|| {
        if fourth_is_list {
            fourth_at
        } else {
            call.args.get(rest + 2)
        }
    });

    let mut series = Vec::new();
    let (mut whole, mut stride) = (false, 1);
    let curves = reader.rows(list, false);
    for row in &curves {
        let parts = split_fields(row);
        let (raw_label, formula) = match parts.as_slice() {
            [only] => ("", only.as_str()),
            [label, formula, ..] => (label.as_str(), formula.as_str()),
            [] => ("", ""),
        };
        let (label, label_tone) = split_tone(raw_label);
        let tone = parts.get(2).and_then(|t| read_tone(t)).or(label_tone);
        if series.len() >= MAX_CURVES {
            reader.problem(format!("{key} — more than {MAX_CURVES} curves"));
            break;
        }
        match sample_curve(formula, from, to, &reader.scope) {
            Ok(sampled) => {
                (whole, stride) = (sampled.whole, sampled.stride);
                series.push(Series {
                    label: label.to_string(),
                    points: sampled.points,
                    tone,
                });
            }
            Err(error) if reader.closed => {
                reader.problem(format!("{key}: {formula} — {error}"))
            }
            Err(_) => {}
        }
    }
    if series.is_empty() {
        return None;
    }

    let first = split_fields(curves.first().map_or("", String::as_str));
    let first_formula = first.get(1).or_else(|| first.first()).cloned().unwrap_or_default();
    let mut marks = Vec::new();
    for row in reader.rows(marks_at, false) {
        let [label, x_text, y_text] = fields(&row);
        let x = evaluate_formula(&x_text, &reader.scope);
        let Ok(x) = x.as_ref().copied().map_err(|_| ()).and_then(|x| {
            if label.is_empty() {
                Err(())
            } else {
                Ok(x)
            }
        }) else {
            if label.is_empty() || x_text.is_empty() {
                reader.problem(format!("{key} — a mark is \"Label | x | y\""));
            }
            continue;
        };
        let mut scope = reader.scope.clone();
        scope.insert("x".into(), x);
        let curve = if y_text.is_empty() {
            &first_formula
        } else {
            &y_text
        };
        match evaluate_formula(curve, &scope) {
            Ok(y) if x >= from && x <= to && marks.len() < MAX_MARKS => {
                marks.push(Mark { label, x, y })
            }
            _ => {}
        }
    }

    let area = reader.bool(call.kw(&["area"]));
    let kind = reader
        .raw(call.kw(&["kind", "type"]))
        .unwrap_or_default()
        .to_lowercase();
    let subtitle = reader.words(call.kw(&["subtitle"]));
    Some(PartKind::Plot(Plot {
        title,
        subtitle,
        axis_label: if axis_label.is_empty() {
            "x".into()
        } else {
            axis_label
        },
        from,
        to,
        whole,
        stride,
        unit: unit.filter(|u| !u.is_empty()),
        area,
        bars: kind == "bar" || kind == "bars",
        series,
        marks,
    }))
}

pub(super) fn split(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, rest) = reader.titled(&call.args);
    let unit = reader.raw(call.args.get(rest)).unwrap_or_default();
    let mut segments = Vec::new();
    for row in reader.rows(list, true) {
        let [label, tagged] = fields(&row);
        let (amount, tone) = split_tone(&tagged);
        let value = read_number(amount).filter(|v| *v >= 0.0);
        let Some(value) = value.filter(|_| !label.is_empty()) else {
            reader.problem(format!("{row} — a share is \"Label | amount\", zero or more"));
            continue;
        };
        if segments.len() >= MAX_SEGMENTS {
            reader.problem(format!("{key} — more than {MAX_SEGMENTS} shares"));
            break;
        }
        // A bare number is printed in the split's unit; anything else as written.
        let bare = !amount.is_empty()
            && amount
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_whitespace() || "-−.,".contains(c));
        let shown = if bare {
            format_live(value, &unit)
        } else {
            amount.trim().to_string()
        };
        segments.push(Segment {
            label,
            value,
            shown,
            tone,
        });
    }
    let total: f64 = segments.iter().map(|s| s.value).sum();
    if segments.len() < 2 || total <= 0.0 {
        if !segments.is_empty() && reader.closed {
            reader.problem(format!(
                "{key} — a split needs two or more shares that add up to more than zero"
            ));
        }
        return None;
    }
    Some(PartKind::Split {
        title,
        segments,
        total,
    })
}

/// `^[-−]?[\d,]*\.?\d+%?$`
fn grid_number(text: &str) -> bool {
    let text = text.strip_prefix(['-', '−']).unwrap_or(text);
    let text = text.strip_suffix('%').unwrap_or(text);
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let grouped = whole.bytes().all(|b| b.is_ascii_digit() || b == b',');
    match fraction {
        Some(fraction) => grouped && !fraction.is_empty() && digits(fraction),
        None => grouped && text.ends_with(|c: char| c.is_ascii_digit()),
    }
}

fn cell(field: &str) -> Cell {
    let (text, tone) = split_tone(field);
    let text = text.trim();
    let mark = match text.to_lowercase().as_str() {
        "yes" | "y" | "true" | "✓" | "✔" => Some(YesNo::Yes),
        "no" | "n" | "false" | "✗" | "✕" => Some(YesNo::No),
        _ => None,
    };
    if mark.is_some() {
        return Cell {
            mark,
            tone,
            ..Cell::default()
        };
    }
    let level = grid_number(text)
        .then(|| read_number(text))
        .flatten()
        .map(f64::abs);
    Cell {
        text: text.to_string(),
        mark: None,
        level,
        tone,
    }
}

pub(super) fn grid(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, rest) = reader.titled(&call.args);
    let mut body = reader.rows(list, true).into_iter();
    let head = body.next()?;
    let mut columns = split_fields(&head);
    let corner = columns.remove(0);
    if columns.is_empty() || columns.len() > MAX_GRID_COLUMNS {
        reader.problem(format!("{key} — the first row names one to {MAX_GRID_COLUMNS} columns: \"Corner | Column | Column\""));
        return None;
    }
    let mut rows = Vec::new();
    for line in body {
        let mut parts = split_fields(&line);
        let label = parts.remove(0);
        if label.is_empty() || parts.len() < columns.len() || parts.len() > columns.len() + 1 {
            reader.problem(format!("{line} — a row is its name, one cell for each of the {} columns, and an optional caption", columns.len()));
            continue;
        }
        if rows.len() >= MAX_GRID_ROWS {
            reader.problem(format!("{key} — more than {MAX_GRID_ROWS} rows"));
            break;
        }
        rows.push(GridRow {
            label,
            cells: parts[..columns.len()].iter().map(|f| cell(f)).collect(),
            caption: parts.get(columns.len()).filter(|c| !c.is_empty()).cloned(),
        });
    }
    if rows.is_empty() {
        return None;
    }
    let largest = rows
        .iter()
        .flat_map(|r| r.cells.iter().filter_map(|c| c.level))
        .fold(0.0_f64, f64::max);
    for cell in rows.iter_mut().flat_map(|r| &mut r.cells) {
        cell.level = cell
            .level
            .map(|level| if largest > 0.0 { level / largest } else { 0.0 });
    }
    let [yes, no] = fields(&reader.text(call.args.get(rest)).unwrap_or_default());
    Some(PartKind::Grid {
        title,
        corner,
        columns,
        rows,
        legend: (!yes.is_empty() && !no.is_empty()).then_some((yes, no)),
    })
}

pub(super) fn chips(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, _) = reader.titled(&call.args);
    let mut chips = Vec::new();
    for row in reader.rows(list, true) {
        let [name, caption] = fields(&row);
        let (name, name_tone) = split_tone(&name);
        let (caption, caption_tone) = split_tone(&caption);
        if name.is_empty() {
            continue;
        }
        if chips.len() >= MAX_CHIPS {
            reader.problem(format!("{key} — more than {MAX_CHIPS} chips"));
            break;
        }
        chips.push(Chip {
            item: Item {
                title: name.to_string(),
                caption: (!caption.is_empty()).then(|| caption.to_string()),
            },
            tone: name_tone.or(caption_tone),
        });
    }
    (!chips.is_empty()).then_some(PartKind::Chips { title, chips })
}
