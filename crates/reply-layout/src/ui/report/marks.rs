//! The marks of each chart kind. Bars, cells and rows are boxes; lines and
//! the donut are painted.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::chart::{series_color, Marks};
use super::Draw;
use crate::report::{domain, format_value, numeric_axis, Axis, Chart, ChartKind, Point};

fn shown(spec: &Chart, value: Option<f64>) -> String {
    format_value(value.map(Value::from).as_ref(), &spec.format)
}

fn reading(spec: &Chart, point: &Point, series: usize) -> String {
    format!(
        "{}, {}: {}",
        point.label,
        spec.y[series],
        shown(spec, point.values[series])
    )
}

/// Dimmed when another category is chosen.
fn fade(color: Hsla, selected: Option<&str>, label: &str) -> Hsla {
    if selected.is_some_and(|s| s != label) {
        color.opacity(theme::opacity::FAINT)
    } else {
        color
    }
}

/// Category on the left, bars running right: `bar` and `stacked-bar`.
#[allow(clippy::too_many_arguments)]
fn horizontal(
    draw: &Draw,
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    axis: &Axis,
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let stacked = spec.kind == ChartKind::StackedBar;
    let zero = axis.share(0.0);
    let label_width = draw.width * 0.25;
    let rows = points.iter().enumerate().map(|(i, point)| {
        let (mut above, mut below) = (0.0, 0.0);
        let lanes: Vec<Div> = series
            .iter()
            .filter_map(|&s| {
                let value = point.values[s]?;
                let start = if !stacked {
                    0.0
                } else if value >= 0.0 {
                    above
                } else {
                    below
                };
                if value >= 0.0 {
                    above += value;
                } else {
                    below += value;
                }
                let (a, b) = (axis.share(start), axis.share(start + value));
                let color = fade(series_color(s, &t.color), selected, &point.label);
                let bar = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(a.min(b)))
                    .w(relative((b - a).abs()))
                    .min_w(theme::stroke::HAIRLINE)
                    .bg(color);
                let mark = marks.mark(
                    i * spec.y.len() + s,
                    &point.label,
                    reading(spec, point, s),
                    div().relative().w_full().h(t.space.s3).child(bar),
                );
                Some(div().child(mark))
            })
            .collect();
        let track = if stacked {
            // One track; each piece sits where the last one ended.
            div().relative().w_full().h(t.space.s3).children(
                lanes
                    .into_iter()
                    .map(|lane| lane.absolute().top_0().left_0().size_full()),
            )
        } else {
            div().flex().flex_col().gap(t.space.half).children(lanes)
        };
        let values = series
            .iter()
            .map(|&s| shown(spec, point.values[s]))
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(
                div()
                    .flex_none()
                    .w(label_width)
                    .truncate()
                    .text_role(Role::Name, cx)
                    .child(point.label.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(track)
                    .when(zero > 0.0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(zero))
                                .w(theme::stroke::HAIRLINE)
                                .bg(t.color.border_strong),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .w(label_width * 0.8)
                    .truncate()
                    .text_right()
                    .text_role(Role::Label, cx)
                    .text_color(t.color.text_subtle)
                    .child(values),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap(t.space.s2)
        .children(rows)
        .into_any_element()
}

/// The lowest and highest number along a scatter's foot.
fn span(points: &[Point]) -> (f64, f64) {
    points.iter().fold((f64::MAX, f64::MIN), |(a, b), p| {
        (a.min(p.x), b.max(p.x))
    })
}

/// Where each point sits across the plot, 0 to 1: the middle of its category,
/// or its own number on a scatter.
fn across(spec: &Chart, points: &[Point]) -> Vec<f32> {
    let (first, last) = span(points);
    let count = points.len().max(1) as f32;
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if spec.kind != ChartKind::Scatter {
                (i as f32 + 0.5) / count
            } else if last > first {
                0.02 + 0.96 * ((p.x - first) / (last - first)) as f32
            } else {
                0.5
            }
        })
        .collect()
}

/// A scatter's targets, one over each dot.
fn dots(
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    axis: &Axis,
    marks: &Marks,
    cx: &App,
) -> Vec<AnyElement> {
    let side = theme::get(cx).space.s4;
    let across = across(spec, points);
    let mut targets = Vec::new();
    for (i, point) in points.iter().enumerate() {
        for &s in series {
            let Some(value) = point.values[s] else {
                continue;
            };
            let target = div()
                .absolute()
                .left(relative(across[i]))
                .top(relative(1.0 - axis.share(value)))
                .ml(side * -0.5)
                .mt(side * -0.5)
                .size(side);
            let mark = marks.mark(
                i * spec.y.len() + s,
                &point.label,
                reading(spec, point, s),
                target,
            );
            targets.push(mark.into_any_element());
        }
    }
    targets
}

/// Lines through each measure's values, at the middle of its category, or at
/// its number on a scatter.
fn painted(
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    axis: &Axis,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    let grid = t.color.border_subtle;
    let dot = t.space.s1;
    let line = matches!(spec.kind, ChartKind::Line | ChartKind::Area);
    let area = spec.kind == ChartKind::Area;
    let rules: Vec<f32> = axis.ticks.iter().map(|v| 1.0 - axis.share(*v)).collect();
    let floor = 1.0 - axis.share(0.0);
    let across = across(spec, points);
    let paths: Vec<(Hsla, Vec<Option<(f32, f32)>>)> = series
        .iter()
        .map(|&s| {
            let places = points
                .iter()
                .zip(&across)
                .map(|(p, x)| Some((*x, 1.0 - axis.share(p.values[s]?))))
                .collect();
            (series_color(s, &t.color), places)
        })
        .collect();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (origin, size) = (bounds.origin, bounds.size);
            let place =
                |x: f32, y: f32| point(origin.x + size.width * x, origin.y + size.height * y);
            let paint = |window: &mut Window, path: PathBuilder, color: Hsla| match path.build() {
                Ok(built) => window.paint_path(built, color),
                Err(error) => eprintln!("a chart line could not be drawn: {error}"),
            };
            for y in &rules {
                let mut path = PathBuilder::stroke(theme::stroke::HAIRLINE);
                path.move_to(place(0.0, *y));
                path.line_to(place(1.0, *y));
                paint(window, path, grid);
            }
            for (color, places) in &paths {
                // A missing value breaks the line.
                for run in places.split(Option::is_none) {
                    let run: Vec<(f32, f32)> = run.iter().flatten().copied().collect();
                    if line && run.len() > 1 {
                        if area {
                            let mut under = PathBuilder::fill();
                            under.move_to(place(run[0].0, floor));
                            for (x, y) in &run {
                                under.line_to(place(*x, *y));
                            }
                            under.line_to(place(run[run.len() - 1].0, floor));
                            under.close();
                            paint(window, under, color.opacity(theme::opacity::FAINT * 0.4));
                        }
                        let mut path = PathBuilder::stroke(theme::stroke::THICK);
                        path.move_to(place(run[0].0, run[0].1));
                        for (x, y) in &run[1..] {
                            path.line_to(place(*x, *y));
                        }
                        paint(window, path, *color);
                    }
                    for (x, y) in &run {
                        let at = place(*x, *y);
                        let corner = point(at.x - dot, at.y - dot);
                        let square = Bounds::new(corner, gpui_kit::size(dot * 2.0, dot * 2.0));
                        window.paint_quad(fill(square, *color).corner_radii(dot));
                    }
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Value ticks up the side and categories along the foot: columns, lines,
/// areas and scatters.
#[allow(clippy::too_many_arguments)]
fn upright(
    draw: &Draw,
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    axis: &Axis,
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let tall = theme::BLOCK_MAX_HEIGHT * 0.8;
    let gutter = t.control.xl.height * 1.8;
    let columns = matches!(spec.kind, ChartKind::Column | ChartKind::StackedColumn);
    let stacked = spec.kind == ChartKind::StackedColumn;
    // One band per category, over the painting, holding the bars or the hover.
    let bands = points.iter().enumerate().map(|(i, point)| {
        if !columns {
            let reading = series
                .iter()
                .map(|&s| reading(spec, point, s))
                .collect::<Vec<_>>()
                .join("; ");
            let band = div().flex_1().min_w_0().h_full();
            return marks
                .mark(i, &point.label, reading, band)
                .into_any_element();
        }
        let (mut above, mut below) = (0.0, 0.0);
        let lanes = series.len().max(1) as f32;
        let bars: Vec<AnyElement> = series
            .iter()
            .enumerate()
            .filter_map(|(lane, &s)| {
                let value = point.values[s]?;
                let start = if !stacked {
                    0.0
                } else if value >= 0.0 {
                    above
                } else {
                    below
                };
                if value >= 0.0 {
                    above += value;
                } else {
                    below += value;
                }
                let (a, b) = (axis.share(start), axis.share(start + value));
                let (left, width) = if stacked {
                    (0.0, 1.0)
                } else {
                    (lane as f32 / lanes, 1.0 / lanes)
                };
                let bar = div()
                    .absolute()
                    .left(relative(left))
                    .w(relative(width))
                    .top(relative(1.0 - a.max(b)))
                    .h(relative((b - a).abs()))
                    .min_h(theme::stroke::HAIRLINE)
                    .px(theme::stroke::HAIRLINE)
                    .child(
                        div()
                            .size_full()
                            .bg(fade(series_color(s, &t.color), selected, &point.label)),
                    );
                let mark = marks.mark(i * spec.y.len() + s, &point.label, reading(spec, point, s), bar);
                Some(mark.into_any_element())
            })
            .collect();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .justify_center()
            .child(div().relative().h_full().w(relative(0.72)).children(bars))
            .into_any_element()
    });
    let plot = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(tall)
        .child(painted(
            spec,
            points,
            // Columns are boxes; only their grid lines are painted.
            if columns { &[] } else { series },
            axis,
            cx,
        ))
        .child(if spec.kind == ChartKind::Scatter {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(dots(spec, points, series, axis, marks, cx))
        } else {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .children(bands)
        });
    let ticks = div()
        .relative()
        .flex_none()
        .w(gutter)
        .h(tall)
        .children(axis.ticks.iter().map(|value| {
            div()
                .absolute()
                .right(t.space.s1h)
                .top(relative(1.0 - axis.share(*value)))
                .mt(t.space.s2 * -1.0)
                .child(shown(spec, Some(*value)))
        }));
    // At most as many names as have room.
    let room = ((draw.width - gutter) / (t.space.s6 * 3.)).floor().max(1.0) as usize;
    let every = points.len().div_ceil(room).max(1);
    let names = if spec.kind == ChartKind::Scatter {
        // A number line, not categories: its ends and middle.
        let (first, last) = span(points);
        let number = |v: f64| format_value(Some(&Value::from(v)), &Default::default());
        div()
            .flex()
            .w_full()
            .justify_between()
            .child(number(first))
            .child(number((first + last) / 2.0))
            .child(number(last))
    } else {
        div().flex().w_full().children(points.iter().enumerate().map(|(i, p)| {
            div()
                .flex_1()
                .min_w_0()
                .text_center()
                .whitespace_nowrap()
                .when(i % every == 0, |d| d.child(p.label.clone()))
        }))
    };
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .pt(t.space.s2)
        .text_role(Role::Label, cx)
        .text_color(t.color.text_subtle)
        .children(spec.y_label.clone())
        .child(div().flex().w_full().child(ticks).child(plot))
        .child(
            div()
                .flex()
                .w_full()
                .child(div().flex_none().w(gutter))
                .child(div().flex_1().min_w_0().child(names)),
        )
        .children(
            spec.x_label
                .clone()
                .map(|label| div().flex().justify_center().child(label)),
        )
        .into_any_element()
}

/// A ring of shares with its total in the middle, and a key that is clicked
/// as the slices are read.
fn donut(
    spec: &Chart,
    points: &[Point],
    series: usize,
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let values: Vec<f64> = points.iter().map(|p| p.values[series].unwrap_or(0.0)).collect();
    let total: f64 = values.iter().sum();
    if total == 0.0 {
        return div()
            .text_color(t.color.text_muted)
            .child("All values are zero. There is no share to draw.")
            .into_any_element();
    }
    let slices: Vec<(f32, f32, Hsla)> = values
        .iter()
        .enumerate()
        .scan(0.0, |run, (i, v)| {
            let from = *run;
            *run += v / total;
            let color = fade(series_color(i, &t.color), selected, &points[i].label);
            Some((from as f32, *run as f32, color))
        })
        .collect();
    let across = theme::BLOCK_MAX_HEIGHT * 0.6;
    let thick = across * 0.14;
    let ring = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let centre = bounds.center();
            let radius = (bounds.size.width.min(bounds.size.height) - thick) * 0.5;
            for (from, to, color) in &slices {
                if to <= from {
                    continue;
                }
                let steps = (((to - from) * 96.0).ceil() as usize).max(2);
                let mut path = PathBuilder::stroke(thick);
                for step in 0..=steps {
                    let turn = from + (to - from) * step as f32 / steps as f32;
                    let angle = (turn - 0.25) * std::f32::consts::TAU;
                    let at = point(
                        centre.x + radius * angle.cos(),
                        centre.y + radius * angle.sin(),
                    );
                    if step == 0 {
                        path.move_to(at);
                    } else {
                        path.line_to(at);
                    }
                }
                match path.build() {
                    Ok(built) => window.paint_path(built, *color),
                    Err(error) => eprintln!("a chart slice could not be drawn: {error}"),
                }
            }
        },
    )
    .size_full();
    let centre = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_role(Role::Name, cx)
                .font_weight(t.roles.get(Role::Section).weight)
                .child(shown(spec, Some(total))),
        )
        .child(
            div()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child("Total"),
        );
    let key = points.iter().enumerate().map(|(i, p)| {
        let share = values[i] / total * 100.0;
        let words = format!(
            "{}: {}, {share:.1}%",
            p.label,
            shown(spec, Some(values[i]))
        );
        let row = div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(
                div()
                    .flex_none()
                    .size(t.space.s2)
                    .rounded(t.radius.pill)
                    .bg(series_color(i, &t.color)),
            )
            .child(div().flex_1().min_w_0().truncate().child(p.label.clone()))
            .child(
                div()
                    .flex_none()
                    .text_color(t.color.text_subtle)
                    .child(shown(spec, Some(values[i]))),
            );
        marks.mark(i, &p.label, words, row)
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.space.s4)
        .child(div().relative().flex_none().size(across).child(ring).child(centre))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(t.space.s6 * 6.)
                // The values stay near their names.
                .max_w(t.space.s6 * 12.)
                .gap(t.space.s1)
                .text_role(Role::Name, cx)
                .children(key),
        )
        .into_any_element()
}

/// One centred bar per stage, as wide as its value.
fn funnel(
    spec: &Chart,
    points: &[Point],
    series: usize,
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let most = points
        .iter()
        .filter_map(|p| p.values[series])
        .fold(1.0_f64, f64::max);
    let stages = points.iter().enumerate().map(|(i, p)| {
        let value = p.values[series].unwrap_or(0.0);
        let color = fade(series_color(0, &t.color), selected, &p.label);
        let stage = div()
            .flex()
            .flex_col()
            .gap(t.space.half)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(t.space.s2)
                    .text_role(Role::Name, cx)
                    .child(div().min_w_0().truncate().child(p.label.clone()))
                    .child(shown(spec, p.values[series])),
            )
            .child(
                div().flex().justify_center().child(
                    div()
                        .h(t.space.s4)
                        .w(relative((value / most) as f32))
                        .min_w(theme::stroke::HAIRLINE)
                        .rounded(t.radius.sm)
                        .bg(color),
                ),
            );
        let words = format!("{}: {}", p.label, shown(spec, p.values[series]));
        marks.mark(i, &p.label, words, stage)
    });
    div()
        .flex()
        .flex_col()
        .gap(t.space.s2)
        .children(stages)
        .into_any_element()
}

/// Categories by measures, each cell shaded by size and labelled.
fn heatmap(
    draw: &Draw,
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let most = points
        .iter()
        .flat_map(|p| p.values.iter().flatten())
        .fold(1.0_f64, |a, v| a.max(v.abs()));
    let label_width = draw.width * 0.25;
    let head = div()
        .flex()
        .gap(t.space.half)
        .text_role(Role::Label, cx)
        .text_color(t.color.text_subtle)
        .child(div().flex_none().w(label_width))
        .children(series.iter().map(|&s| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_center()
                .child(spec.y[s].clone())
        }));
    let rows = points.iter().enumerate().map(|(i, p)| {
        let cells = series.iter().map(|&s| {
            let value = p.values[s];
            let base = if value.is_some_and(|v| v < 0.0) {
                t.color.removed
            } else {
                series_color(s, &t.color)
            };
            let strength = value.map_or(0.04, |v| 0.12 + (v.abs() / most) as f32 * 0.45);
            let cell = div()
                .w_full()
                .py(t.space.s1)
                .text_center()
                .rounded(t.radius.sm)
                .bg(fade(base.opacity(strength), selected, &p.label))
                .child(value.map_or_else(|| "N/A".to_string(), |v| shown(spec, Some(v))));
            let mark = marks.mark(i * spec.y.len() + s, &p.label, reading(spec, p, s), cell);
            div().flex_1().min_w_0().child(mark)
        });
        div()
            .flex()
            .items_center()
            .gap(t.space.half)
            .text_role(Role::Name, cx)
            .child(
                div()
                    .flex_none()
                    .w(label_width)
                    .truncate()
                    .child(p.label.clone()),
            )
            .children(cells)
    });
    div()
        .flex()
        .flex_col()
        .gap(t.space.half)
        .child(head)
        .children(rows)
        .into_any_element()
}

pub(super) fn marks(
    draw: &Draw,
    spec: &Chart,
    points: &[Point],
    series: &[usize],
    selected: Option<&str>,
    marks: &Marks,
    cx: &App,
) -> AnyElement {
    let stacked = matches!(spec.kind, ChartKind::StackedColumn | ChartKind::StackedBar);
    let (low, high) = domain(points, series, stacked);
    let ticks = if draw.narrow() { 3 } else { 5 };
    let axis = numeric_axis(low, high, ticks);
    match spec.kind {
        ChartKind::Donut => donut(spec, points, series[0], selected, marks, cx),
        ChartKind::Funnel => funnel(spec, points, series[0], selected, marks, cx),
        ChartKind::Heatmap => heatmap(draw, spec, points, series, selected, marks, cx),
        ChartKind::Bar | ChartKind::StackedBar => {
            horizontal(draw, spec, points, series, &axis, selected, marks, cx)
        }
        _ => upright(draw, spec, points, series, &axis, selected, marks, cx),
    }
}
