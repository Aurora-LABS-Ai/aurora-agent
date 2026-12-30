//! A plot: curves or bars across an axis, with round ticks, named points and
//! the values under the pointer.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{card, quiet, tone_color};
use super::Draw;
use crate::lang::model::{Plot, Series};
use crate::live::format_live;
use crate::plot::{curve_paths, frame, Frame};

/// A curve's colour: its tone, or the accent and then quieter steps.
fn series_color(at: usize, series: &Series, color: &theme::Colors) -> Hsla {
    match series.tone {
        Some(tone) => tone_color(tone, color),
        None => [
            color.accent,
            color.added,
            color.warning,
            color.removed,
            color.text_muted,
            color.text,
        ][at % 6],
    }
}

fn curves(plot: &Plot, shape: &Frame, at: Option<usize>, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    let grid = t.color.border_subtle;
    let marker = t.color.text_muted;
    let area = plot.area.unwrap_or(plot.series.len() == 1) && !plot.bars;
    let colors: Vec<Hsla> = plot
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| series_color(i, s, &t.color))
        .collect();
    let paths: Vec<Vec<Vec<(f64, f64)>>> = plot
        .series
        .iter()
        .map(|s| {
            if plot.bars {
                Vec::new()
            } else {
                curve_paths(&s.points, shape)
            }
        })
        .collect();
    let rules: Vec<f32> = shape.y_ticks.iter().map(|y| shape.y_share(*y) as f32).collect();
    let floor = shape.y_share(0.0_f64.clamp(shape.y_min, shape.y_max)) as f32;
    // Bars stand at each step the reader moves.
    let bars: Vec<Vec<(f32, f32)>> = if plot.bars {
        plot.series
            .iter()
            .map(|s| {
                s.points
                    .iter()
                    .step_by(plot.stride.max(1))
                    .filter_map(|p| {
                        Some((shape.x_share(p.x) as f32, shape.y_share(p.y?) as f32))
                    })
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    let hovered = at.and_then(|at| {
        let x = plot.series.first()?.points.get(at)?.x;
        Some(shape.x_share(x) as f32)
    });
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (origin, size) = (bounds.origin, bounds.size);
            let place =
                |x: f32, y: f32| point(origin.x + size.width * x, origin.y + size.height * y);
            let paint = |window: &mut Window, path: PathBuilder, color: Hsla| match path.build() {
                Ok(built) => window.paint_path(built, color),
                Err(error) => eprintln!("a plot line could not be drawn: {error}"),
            };
            for y in &rules {
                let mut path = PathBuilder::stroke(theme::stroke::HAIRLINE);
                path.move_to(place(0.0, *y));
                path.line_to(place(1.0, *y));
                paint(window, path, grid);
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let lanes = bars.len().max(1) as f32;
                for (i, series) in bars.iter().enumerate() {
                    let step = size.width / series.len().max(1) as f32;
                    let wide = step * 0.7 / lanes;
                    for (x, y) in series {
                        let left = place(*x, 0.0).x - step * 0.35 + wide * i as f32;
                        let (top, base) = (place(0.0, y.min(floor)).y, place(0.0, y.max(floor)).y);
                        window.paint_quad(fill(
                            Bounds::from_corners(point(left, top), point(left + wide, base)),
                            colors[i],
                        ));
                    }
                }
                for (i, series) in paths.iter().enumerate() {
                    for line in series {
                        if area && line.len() > 1 {
                            let mut under = PathBuilder::fill();
                            under.move_to(place(line[0].0 as f32, floor));
                            for (x, y) in line {
                                under.line_to(place(*x as f32, *y as f32));
                            }
                            under.line_to(place(line[line.len() - 1].0 as f32, floor));
                            under.close();
                            paint(window, under, colors[i].opacity(theme::opacity::FAINT * 0.4));
                        }
                        let mut path = PathBuilder::stroke(theme::stroke::THICK);
                        for (n, (x, y)) in line.iter().enumerate() {
                            let to = place(*x as f32, *y as f32);
                            if n == 0 {
                                path.move_to(to);
                            } else {
                                path.line_to(to);
                            }
                        }
                        paint(window, path, colors[i]);
                    }
                }
            });
            if let Some(x) = hovered {
                let mut path = PathBuilder::stroke(theme::stroke::HAIRLINE);
                path.move_to(place(x, 0.0));
                path.line_to(place(x, 1.0));
                paint(window, path, marker);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) fn plot(
    draw: &Draw,
    key: &str,
    data: &Plot,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let series: Vec<&[crate::live::Point]> =
        data.series.iter().map(|s| s.points.as_slice()).collect();
    let marks: Vec<(f64, f64)> = data.marks.iter().map(|m| (m.x, m.y)).collect();
    let shape = frame(&series, &marks, (data.from, data.to), data.whole);
    let count = data.series.first().map_or(0, |s| s.points.len());
    let at = draw
        .state
        .read(cx)
        .at
        .as_ref()
        .filter(|(k, at)| k == key && *at < count)
        .map(|(_, at)| *at);
    let unit = data.unit.as_deref().unwrap_or_default();
    let names: Vec<Div> = data
        .marks
        .iter()
        .map(|m| {
            let text = format!(
                "{}: {} at {}",
                m.label,
                format_live(m.y, unit),
                format_live(m.x, "")
            );
            quiet(draw, &text, window, cx)
        })
        .collect();
    let t = theme::get(cx).clone();

    // The values under the pointer, or the legend.
    let reading = div()
        .flex()
        .flex_wrap()
        .gap(t.space.s3)
        .text_role(Role::Quiet, cx)
        .children(at.map(|at| {
            let x = data.series[0].points[at].x;
            div()
                .text_color(t.color.text_subtle)
                .child(format!("{}: {}", data.axis_label, format_live(x, "")))
        }))
        .children(data.series.iter().enumerate().map(|(i, s)| {
            let value = at.map(|at| {
                s.points
                    .get(at)
                    .and_then(|p| p.y)
                    .map_or_else(|| "—".to_string(), |y| format_live(y, unit))
            });
            div()
                .flex()
                .items_center()
                .gap(t.space.s1h)
                .child(
                    div()
                        .size(t.space.s2)
                        .rounded(t.radius.pill)
                        .bg(series_color(i, s, &t.color)),
                )
                .child(s.label.clone())
                .children(value.map(|v| div().font_weight(t.roles.get(Role::Section).weight).child(v)))
        }));

    let gutter = t.control.xl.height * 1.6;
    let tall = theme::BLOCK_MAX_HEIGHT * 0.55;
    // One invisible strip per sample; hovering it reads that sample.
    let strips = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .children((0..count).map(|i| {
            let held = draw.clone();
            let owned = key.to_string();
            div()
                .id(("sample", i))
                .flex_1()
                .min_w_0()
                .h_full()
                .on_hover(move |over, _, cx| {
                    if *over {
                        let key = owned.clone();
                        held.change(cx, |state| state.at = Some((key, i)));
                    }
                })
        }));
    let dots = data.marks.iter().map(|m| {
        div()
            .absolute()
            .left(relative(shape.x_share(m.x) as f32))
            .top(relative(shape.y_share(m.y) as f32))
            .ml(t.space.s1 * -1.0)
            .mt(t.space.s1 * -1.0)
            .size(t.space.s2)
            .rounded(t.radius.pill)
            .bg(t.color.text)
    });
    let y_labels = div()
        .relative()
        .flex_none()
        .w(gutter)
        .h(tall)
        .children(shape.y_ticks.iter().map(|y| {
            div()
                .absolute()
                .right(t.space.s1h)
                .top(relative(shape.y_share(*y) as f32))
                .mt(t.space.s2 * -1.0)
                .child(format_live(*y, unit))
        }));
    let x_labels = div()
        .relative()
        .w_full()
        .h(t.space.s4)
        .children(shape.x_ticks.iter().map(|x| {
            let share = shape.x_share(*x) as f32;
            let label = div().absolute().child(format_live(*x, ""));
            // The last one hangs to the left so it stays inside.
            if share > 0.95 {
                label.right_0()
            } else {
                label.left(relative(share))
            }
        }));
    let stage = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(tall)
        .child(curves(data, &shape, at, cx))
        .child(strips)
        .children(dots);
    card(cx)
        .flex()
        .flex_col()
        .gap(t.space.s2)
        .p(t.space.s3)
        .child(reading)
        .child(
            div()
                .flex()
                .w_full()
                .pt(t.space.s2)
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(y_labels)
                .child(stage),
        )
        .child(
            div()
                .flex()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(div().flex_none().w(gutter))
                .child(div().flex_1().min_w_0().child(x_labels)),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(data.axis_label.clone()),
        )
        .when(!names.is_empty(), |d| {
            d.child(div().flex().flex_wrap().gap(t.space.s3).children(names))
        })
        .into_any_element()
}
