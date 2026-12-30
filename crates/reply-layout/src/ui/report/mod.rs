//! A drawn report (today's `Report.tsx`): heading, filters, views, sections.

mod chart;
mod filters;
mod marks;
mod table;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::words::{card, dot, tone_color};
use super::Draw;
use crate::report::{
    aggregate, filter_rows, format_value, Block, FilterValue, Format, Item, Metric, Outline,
    Report, Row, Style as ValueStyle,
};

/// A report fence read once: what could not be read, and the report.
pub(crate) struct Read {
    pub problems: Vec<String>,
    pub report: Option<Report>,
}

/// What the reader has set on one report.
#[derive(Default)]
pub(crate) struct ReportState {
    /// The fence last read, so a frame does not parse it again.
    read: Option<(String, bool, Rc<Read>)>,
    pub filters: HashMap<String, FilterValue>,
    /// A clicked chart category: (field, label).
    pub selection: Option<(String, String)>,
    pub view: Option<String>,
    /// Counts resets, so the inputs are made afresh.
    pub generation: u64,
    /// Series switched off, by chart.
    pub hidden: HashMap<String, HashSet<usize>>,
    /// The mark under the pointer, by chart.
    pub reading: Option<(String, String)>,
    /// Tables and chart data shown.
    pub open: HashSet<String>,
    /// Sorted column and whether downwards, by table.
    pub sort: HashMap<String, (usize, bool)>,
    pub page: HashMap<String, usize>,
    pub query: HashMap<String, String>,
    /// The row being inspected, by table: its place in the data.
    pub inspected: HashMap<String, usize>,
    pub totals_off: HashSet<String>,
}

impl ReportState {
    pub(crate) fn read(&mut self, source: &str, closed: bool) -> Rc<Read> {
        if let Some((text, done, read)) = &self.read {
            if text == source && *done == closed {
                return read.clone();
            }
        }
        let block = crate::parse_kind(crate::Kind::Report, source, closed);
        let report = match &block.body {
            crate::Body::Report { spec } => spec.as_ref().map(crate::report::read),
            _ => None,
        };
        let read = Rc::new(Read {
            problems: block.problems,
            report,
        });
        self.read = Some((source.to_string(), closed, read.clone()));
        read
    }

    fn reset(&mut self) {
        self.filters.clear();
        self.selection = None;
        self.generation += 1;
    }
}

/// A key for a control's kept state, told apart between reports.
fn key(draw: &Draw, name: &str) -> SharedString {
    format!("report-{}-{name}", draw.state.entity_id()).into()
}

fn text_line(text: impl Into<SharedString>, color: Hsla, role: Role, cx: &App) -> Div {
    div()
        .min_w_0()
        .text_role(role, cx)
        .text_color(color)
        .child(text.into())
}

fn metrics(draw: &Draw, items: &[Metric], rows: &[&Row], all: bool, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let per = if draw.narrow() { 2 } else { 4 };
    let cells: Vec<AnyElement> = items
        .iter()
        .map(|m| {
            let value = aggregate(rows, m.field.as_deref(), m.aggregate);
            let shown = format_value(value.map(Value::from).as_ref(), &m.format);
            let previous = m.previous.filter(|_| all);
            let change = value.zip(previous).map(|(now, was)| {
                let by = now - was;
                let mut text = if by > 0.0 { "+" } else { "" }.to_string();
                text.push_str(&format_value(Some(&Value::from(by)), &m.format));
                if was != 0.0 {
                    let percent = Format {
                        style: ValueStyle::Percent,
                        digits: Some(1),
                        currency: None,
                    };
                    let share = format_value(Some(&Value::from(by / was.abs())), &percent);
                    text.push_str(&format!(" ({share})"));
                }
                text + " vs previous"
            });
            let note = match (m.previous.is_some() && !all, &m.note) {
                (false, note) => note.clone(),
                (true, note) => Some(
                    note.iter()
                        .map(String::as_str)
                        .chain(["Previous-period comparison applies to all records."])
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            };
            card(cx)
                .flex()
                .flex_col()
                .p(t.space.s3)
                .gap(t.space.half)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s1h)
                        .when_some(m.tone, |d, tone| d.child(dot(tone, cx)))
                        .child(text_line(m.label.clone(), t.color.text_subtle, Role::Name, cx)),
                )
                .child(
                    text_line(shown, t.color.text, Role::Group, cx)
                        .font_weight(t.roles.get(Role::Section).weight),
                )
                .children(change.map(|c| text_line(c, t.color.text_muted, Role::Quiet, cx)))
                .children(note.map(|n| text_line(n, t.color.text_subtle, Role::Help, cx)))
                .into_any_element()
        })
        .collect();
    super::words::equal_rows(cells, per, cx).into_any_element()
}

fn outline(items: &[Item], kind: Outline, depth: usize, out: &mut Vec<AnyElement>, cx: &App) {
    let t = theme::get(cx);
    for (at, item) in items.iter().enumerate() {
        let mark = match kind {
            Outline::Steps => format!("{}.", at + 1),
            _ => "•".to_string(),
        };
        let mut over: Vec<&str> = Vec::new();
        over.extend(item.when.as_deref());
        over.extend(item.status.as_deref());
        out.push(
            div()
                .flex()
                .w_full()
                .gap(t.space.s2)
                .pl(t.space.s4 * depth as f32)
                .child(
                    div()
                        .flex_none()
                        .text_color(t.color.text_subtle)
                        .child(mark),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .when(!over.is_empty(), |d| {
                            d.child(text_line(
                                over.join(" · "),
                                t.color.text_subtle,
                                Role::Label,
                                cx,
                            ))
                        })
                        .child(
                            div()
                                .font_weight(t.roles.get(Role::Section).weight)
                                .child(item.title.clone()),
                        )
                        .children(
                            item.detail
                                .clone()
                                .map(|d| text_line(d, t.color.text_muted, Role::Help, cx)),
                        ),
                )
                .into_any_element(),
        );
        outline(&item.children, kind, depth + 1, out, cx);
    }
}

struct Context_<'a> {
    report: &'a Report,
    /// Rows the filters keep.
    base: Vec<&'a Row>,
    /// Those a chart selection keeps of them.
    rows: Vec<&'a Row>,
}

fn block(
    draw: &Draw,
    at: &str,
    one: &Block,
    data: &Context_<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let all = data.rows.len() == data.report.rows.len();
    match one {
        Block::Metrics(items) => metrics(draw, items, &data.rows, all, cx),
        Block::Chart(spec) => chart::chart(draw, at, spec, &data.base, window, cx),
        Block::Table(spec) => table::table(draw, at, spec, &data.rows, window, cx),
        Block::Text(text) => div()
            .line_height(relative(theme::LINE_BODY))
            .child((draw.inline)(text, window, cx))
            .into_any_element(),
        Block::Note { title, text, tone } => {
            let words = (draw.inline)(text, window, cx);
            let t = theme::get(cx);
            let line = tone.map_or(t.color.border_strong, |tone| tone_color(tone, &t.color));
            div()
                .flex()
                .flex_col()
                .gap(t.space.half)
                .pl(t.space.s3)
                .border_l_2()
                .border_color(line)
                .children(title.clone().map(|title| {
                    div().font_weight(t.roles.get(Role::Section).weight).child(title)
                }))
                .child(words)
                .into_any_element()
        }
        Block::Facts(facts) => {
            let t = theme::get(cx);
            let narrow = draw.narrow();
            card(cx)
                .flex()
                .flex_col()
                .p(t.space.s3)
                .gap(t.space.s1h)
                .children(facts.iter().map(|(label, value)| {
                    let label = text_line(label.clone(), t.color.text_subtle, Role::Name, cx);
                    let row = div().flex().gap(t.space.s3);
                    let row = if narrow {
                        row.flex_col().gap(t.space.half).child(label)
                    } else {
                        row.child(label.flex_none().w(draw.width * 0.28))
                    };
                    row.child(div().flex_1().min_w_0().child(value.clone()))
                }))
                .into_any_element()
        }
        Block::Outline { kind, items } => {
            let mut lines = Vec::new();
            outline(items, *kind, 0, &mut lines, cx);
            let t = theme::get(cx);
            div()
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .children(lines)
                .into_any_element()
        }
        Block::Words(words) => {
            let t = theme::get(cx);
            card(cx)
                .flex()
                .flex_col()
                .p(t.space.s3)
                .debug_selector(|| "report-words".into())
                .children(words.lines().map(|line| {
                    text_line(line.to_string(), t.color.text_muted, Role::Help, cx)
                        .whitespace_normal()
                }))
                .into_any_element()
        }
    }
}

pub(crate) fn report(
    draw: &Draw,
    report: &Report,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (filters_set, selection, view, generation) = {
        let state = &draw.state.read(cx).report;
        (
            state.filters.clone(),
            state.selection.clone(),
            state.view.clone(),
            state.generation,
        )
    };
    let base = filter_rows(&report.rows, &report.filters, &filters_set);
    // A selection the filters emptied no longer counts.
    let selection = selection.filter(|(field, label)| {
        base.iter()
            .any(|r| &crate::report::label_of(r, field) == label)
    });
    let rows: Vec<&Row> = match &selection {
        Some((field, label)) => base
            .iter()
            .copied()
            .filter(|r| &crate::report::label_of(r, field) == label)
            .collect(),
        None => base.clone(),
    };
    let data = Context_ {
        report,
        base,
        rows,
    };
    let views = report.views();
    let active = view
        .as_deref()
        .and_then(|v| views.iter().copied().find(|have| *have == v))
        .or_else(|| views.first().copied());
    // Numbers that lead the report sit above its filters.
    let leading = report.sections.first().is_some_and(|s| {
        s.title.is_none()
            && s.description.is_none()
            && s.view.is_none()
            && matches!(s.blocks.first(), Some(Block::Metrics(_)))
    });
    let lead = leading.then(|| block(draw, "0-0", &report.sections[0].blocks[0], &data, window, cx));
    let controls = (!report.filters.is_empty())
        .then(|| filters::filters(draw, &report, generation, window, cx));

    let mut sections: Vec<AnyElement> = Vec::new();
    for (i, section) in report.sections.iter().enumerate() {
        if section.view.is_some() && section.view.as_deref() != active {
            continue;
        }
        let skip = usize::from(i == 0 && leading);
        if skip == 1 && section.blocks.len() == 1 {
            continue;
        }
        let blocks: Vec<AnyElement> = section
            .blocks
            .iter()
            .enumerate()
            .skip(skip)
            .map(|(j, one)| block(draw, &format!("{i}-{j}"), one, &data, window, cx))
            .collect();
        let t = theme::get(cx);
        sections.push(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(t.space.s3)
                .children(section.title.clone().map(|title| {
                    div()
                        .text_role(Role::Name, cx)
                        .font_weight(t.roles.get(Role::Section).weight)
                        .child(title)
                }))
                .children(
                    section
                        .description
                        .clone()
                        .map(|d| text_line(d, t.color.text_muted, Role::Help, cx)),
                )
                .children(blocks)
                .into_any_element(),
        );
    }

    let switch = (views.len() > 1).then(|| {
        let held = draw.clone();
        ui::segmented(
            "report-views",
            "Report view",
            views.iter().map(|v| (v.to_string(), v.to_string())),
            active.unwrap_or_default().to_string(),
        )
        .on_change(move |value, _, cx| {
            let value = value.to_string();
            held.change(cx, |state| state.report.view = Some(value));
        })
    });
    let changed = filters_set.values().any(FilterValue::is_set);
    let status = (!report.rows.is_empty() && (changed || selection.is_some())).then(|| {
        let mut text = format!("{} of {} records", data.rows.len(), report.rows.len());
        if let Some((_, label)) = &selection {
            text.push_str(&format!(" · {label}"));
        }
        let held = draw.clone();
        let reset = ui::button("report-reset", "Reset filters", ui::ButtonKind::Ghost, cx)
            .on_click(move |_, _, cx| held.change(cx, |state| state.report.reset()));
        let held = draw.clone();
        let clear = selection.is_some().then(|| {
            ui::button("report-clear", "Clear selection", ui::ButtonKind::Ghost, cx)
                .on_click(move |_, _, cx| held.change(cx, |state| state.report.selection = None))
        });
        let t = theme::get(cx);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space.s2)
            .child(text_line(text, t.color.text_subtle, Role::Name, cx))
            .child(reset)
            .children(clear)
    });

    let t = theme::get(cx);
    let nothing = (!report.rows.is_empty() && data.rows.is_empty()).then(|| {
        text_line(
            "No records match. Change a filter or reset them all.",
            t.color.text_muted,
            Role::Help,
            cx,
        )
    });
    div()
        .debug_selector(|| "report".into())
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.s4)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.space.half)
                .child(
                    div()
                        .text_role(Role::Group, cx)
                        .font_weight(t.roles.get(Role::Section).weight)
                        .child(report.title.clone()),
                )
                .children(
                    report
                        .subtitle
                        .clone()
                        .map(|s| text_line(s, t.color.text_muted, Role::Help, cx)),
                )
                .children(
                    report
                        .source
                        .clone()
                        .map(|s| text_line(s, t.color.text_subtle, Role::Quiet, cx)),
                ),
        )
        .children(lead)
        .children(controls)
        .children(status)
        // In a row, so the control is as wide as its words.
        .children(switch.map(|s| div().flex().child(s)))
        .children(nothing)
        .children(sections)
        .into_any_element()
}
