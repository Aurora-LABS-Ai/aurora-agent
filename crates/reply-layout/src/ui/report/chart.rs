//! A report's chart: its legend, what is pointed at, the marks and the data
//! behind them.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use super::{marks, table, text_line, Draw};
use crate::report::{points, Chart, ChartKind, Column, Format, Row, Table};

/// The most categories one chart draws.
const MAX_MARKS: usize = 200;

/// A measure's colour, in the order of today's `--ac-chart-*`.
pub(super) fn series_color(at: usize, color: &theme::Colors) -> Hsla {
    [
        color.accent,
        color.added,
        color.warning,
        color.text_muted,
        color.link,
        color.removed,
    ][at % 6]
}

/// What a mark does: read on hover, choose its category on click.
#[derive(Clone)]
pub(super) struct Marks {
    draw: Draw,
    chart: String,
    field: String,
}

impl Marks {
    pub fn mark(&self, n: usize, label: &str, reading: String, mark: Div) -> Stateful<Div> {
        let (hover, click) = (self.draw.clone(), self.draw.clone());
        let chart = self.chart.clone();
        let (field, label) = (self.field.clone(), label.to_string());
        let id = SharedString::from(format!("{}-mark-{n}", self.chart));
        let selector = id.to_string();
        mark.id(id)
            .debug_selector(move || selector.clone())
            .cursor_pointer()
            .on_hover(move |over, _, cx| {
                if *over {
                    let (chart, reading) = (chart.clone(), reading.clone());
                    hover.change(cx, |state| state.report.reading = Some((chart, reading)));
                }
            })
            .on_click(move |_, _, cx| {
                let chosen = (field.clone(), label.clone());
                click.change(cx, |state| {
                    let again = state.report.selection.as_ref() == Some(&chosen);
                    state.report.selection = (!again).then_some(chosen);
                });
            })
    }
}

pub(super) fn chart(
    draw: &Draw,
    at: &str,
    spec: &Chart,
    rows: &[&Row],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key = format!("chart-{at}");
    let mut points = points(rows, spec);
    let categories = points.len();
    // Every mark is drawn every frame; the chart data keeps them all.
    points.truncate(MAX_MARKS);
    let (hidden, reading, selected, open) = {
        let state = &draw.state.read(cx).report;
        (
            state.hidden.get(&key).cloned().unwrap_or_default(),
            state
                .reading
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, words)| words.clone()),
            state
                .selection
                .as_ref()
                .filter(|(field, _)| *field == spec.x)
                .map(|(_, label)| label.clone()),
            state.open.contains(&key),
        )
    };
    let mut series: Vec<usize> = (0..spec.y.len()).filter(|i| !hidden.contains(i)).collect();
    if series.is_empty() {
        series.push(0);
    }
    let marks_of = Marks {
        draw: draw.clone(),
        chart: key.clone(),
        field: spec.x.clone(),
    };

    let part = matches!(spec.kind, ChartKind::Donut | ChartKind::Funnel);
    let negative = points
        .iter()
        .any(|p| p.values.iter().flatten().any(|v| *v < 0.0));
    let t = theme::get(cx).clone();
    let note = |words: &str, cx: &App| {
        text_line(words.to_string(), t.color.text_muted, Role::Help, cx).into_any_element()
    };
    let drawn = if points.is_empty() {
        note("No data matches the current filters.", cx)
    } else if points.iter().all(|p| p.values.iter().all(Option::is_none)) {
        note("No numeric measurements are available.", cx)
    } else if part && negative {
        note("This chart needs values of zero or more. The data below has them all.", cx)
    } else {
        marks::marks(draw, spec, &points, &series, selected.as_deref(), &marks_of, cx)
    };

    let legend = (spec.y.len() > 1).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(t.space.s2)
            .children(spec.y.iter().enumerate().map(|(i, name)| {
                let shown = series.contains(&i);
                let last = shown && series.len() == 1;
                let (held, owned) = (draw.clone(), key.clone());
                let id = SharedString::from(format!("{key}-series-{i}"));
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(t.space.s1h)
                    .px(t.space.s2)
                    .py(t.space.half)
                    .rounded(t.radius.md)
                    .text_role(Role::Name, cx)
                    .text_color(if shown {
                        t.color.text
                    } else {
                        t.color.text_subtle
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.color.hover))
                    .child(
                        div()
                            .size(t.space.s2)
                            .rounded(t.radius.pill)
                            .bg(if shown {
                                series_color(i, &t.color)
                            } else {
                                t.color.border_strong
                            }),
                    )
                    .child(name.clone())
                    .on_click(move |_, _, cx| {
                        if last {
                            return;
                        }
                        let owned = owned.clone();
                        held.change(cx, |state| {
                            let hidden = state.report.hidden.entry(owned).or_default();
                            if !hidden.remove(&i) {
                                hidden.insert(i);
                            }
                        });
                    })
            }))
    });

    let toggle = {
        let (held, owned) = (draw.clone(), key.clone());
        let words = if open {
            "Hide chart data"
        } else {
            "View chart data"
        };
        let id = SharedString::from(format!("{key}-data"));
        ui::button(id, words, ui::ButtonKind::Ghost, cx).on_click(move |_, _, cx| {
            let owned = owned.clone();
            held.change(cx, |state| {
                if !state.report.open.remove(&owned) {
                    state.report.open.insert(owned);
                }
            });
        })
    };
    let data = open.then(|| {
        let mut columns = vec![Column {
            key: spec.x.clone(),
            label: spec.x_label.clone().unwrap_or_else(|| spec.x.clone()),
            format: Format::default(),
            total: None,
        }];
        columns.extend(spec.y.iter().map(|y| Column {
            key: y.clone(),
            label: y.clone(),
            format: spec.format.clone(),
            total: None,
        }));
        let records = Table {
            title: format!("{} data", spec.title),
            columns,
            page_size: 10,
            searchable: false,
            details: Vec::new(),
        };
        table::table(draw, &format!("{at}-data"), &records, rows, window, cx)
    });

    div()
        .debug_selector({
            let key = key.clone();
            move || key.clone()
        })
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.s2)
        .child(
            div()
                .font_weight(t.roles.get(Role::Section).weight)
                .child(spec.title.clone()),
        )
        .children(
            spec.description
                .clone()
                .map(|d| text_line(d, t.color.text_muted, Role::Help, cx)),
        )
        .children(legend)
        .child(drawn)
        .children((categories > MAX_MARKS).then(|| {
            let words = format!(
                "Showing the first {MAX_MARKS} of {categories}. The chart data lists them all."
            );
            text_line(words, t.color.text_muted, Role::Help, cx)
        }))
        .child(text_line(
            reading.unwrap_or_else(|| "Point at a mark to read it; click to choose it.".into()),
            t.color.text_subtle,
            Role::Help,
            cx,
        ))
        .child(div().flex().child(toggle))
        .children(data)
        .into_any_element()
}
