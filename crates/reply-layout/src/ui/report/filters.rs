//! A report's filters: pick one, tick several, type words, or give bounds.

use aurora_theme::{self as theme, Role};
use aurora_ui as ui;
use gpui_kit::*;

use super::{key, text_line, Draw};
use crate::report::{format_value, Filter, FilterKind, FilterValue, Format, Report};

/// The most tick boxes one filter draws.
const MAX_BOXES: usize = 50;

/// A text box kept while the report is on screen; `changed` gets its words.
fn typed(
    draw: &Draw,
    name: &str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut App,
    changed: impl Fn(&Draw, String, &mut App) + 'static,
) -> Entity<ui::InputState> {
    struct Held {
        state: Entity<ui::InputState>,
        _changes: Subscription,
    }
    let held = window.use_keyed_state(key(draw, name), cx, |window, cx| {
        let state = cx.new(|cx| ui::InputState::new(window, cx).placeholder(hint));
        let draw = draw.clone();
        let changes = cx.subscribe(&state, move |_, state, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                changed(&draw, text, cx);
            }
        });
        Held {
            state,
            _changes: changes,
        }
    });
    held.read(cx).state.clone()
}

pub(super) fn search_box(
    draw: &Draw,
    name: &str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut App,
    changed: impl Fn(&Draw, String, &mut App) + 'static,
) -> AnyElement {
    let state = typed(draw, name, hint, window, cx, changed);
    ui::search(&state).full().into_any_element()
}

fn set(draw: &Draw, field: &str, value: FilterValue, cx: &mut App) {
    let field = field.to_string();
    draw.change(cx, |state| {
        state.report.selection = None;
        state.report.filters.insert(field, value);
    });
}

/// Each distinct value of a field, as (the cell as JSON, what it reads).
fn options(report: &Report, field: &str) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = Vec::new();
    for row in &report.rows {
        let cell = row.get(field).cloned().unwrap_or_default();
        let id = cell.to_string();
        if !options.iter().any(|(have, _)| *have == id) {
            options.push((id, format_value(Some(&cell), &Format::default())));
        }
    }
    options.sort_by(|a, b| a.1.cmp(&b.1));
    options
}

fn pick_one(
    draw: &Draw,
    filter: &Filter,
    report: &Report,
    name: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    struct Held {
        state: Entity<ui::SelectState<ui::Choices>>,
        _changes: Subscription,
    }
    let choices: Vec<ui::Choice> = std::iter::once(ui::Choice::new("", "All"))
        .chain(
            options(report, &filter.field)
                .into_iter()
                .map(|(id, label)| ui::Choice::new(id, label)),
        )
        .collect();
    let held = window.use_keyed_state(key(draw, name), cx, |window, cx| {
        let state = ui::select_state(choices, "", false, window, cx);
        let (draw, field) = (draw.clone(), filter.field.clone());
        let changes = cx.subscribe(
            &state,
            move |_, _, event: &ui::SelectEvent<ui::Choices>, cx| {
                if let ui::SelectEvent::Confirm(Some(picked)) = event {
                    set(&draw, &field, FilterValue::Text(picked.to_string()), cx);
                }
            },
        );
        Held {
            state,
            _changes: changes,
        }
    });
    let state = held.read(cx).state.clone();
    // Not from the spacing scale: "compact" would cut more of the value.
    ui::select(&state)
        .width(theme::MENU_WIDTH * 0.8)
        .into_any_element()
}

fn several(draw: &Draw, filter: &Filter, report: &Report, name: &str, cx: &mut App) -> AnyElement {
    let picked: Vec<String> = match draw.state.read(cx).report.filters.get(&filter.field) {
        Some(FilterValue::Many(picked)) => picked.clone(),
        _ => Vec::new(),
    };
    let t = theme::get(cx);
    let count = match picked.len() {
        0 => "All included".to_string(),
        n => format!("{n} selected"),
    };
    let options = options(report, &filter.field);
    let count = if options.len() > MAX_BOXES {
        let all = options.len();
        format!("{count} · first {MAX_BOXES} of {all} values listed")
    } else {
        count
    };
    let boxes = options
        .into_iter()
        .take(MAX_BOXES)
        .enumerate()
        .map(|(i, (id, label))| {
            let on = picked.contains(&id);
            let (draw, field, picked) = (draw.clone(), filter.field.clone(), picked.clone());
            ui::tick_box(SharedString::from(format!("{name}-{i}")), on, label).on_change(
                move |on, _, cx| {
                    let mut picked = picked.clone();
                    picked.retain(|p| *p != id);
                    if on {
                        picked.push(id.clone());
                    }
                    set(&draw, &field, FilterValue::Many(picked), cx);
                },
            )
        });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.space.s3)
        .children(boxes)
        .child(text_line(count, t.color.text_subtle, Role::Quiet, cx))
        .into_any_element()
}

fn bounds(
    draw: &Draw,
    filter: &Filter,
    name: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let date = filter.kind == FilterKind::Date;
    let hints = if date {
        ["From 2026-01-31", "Through 2026-12-31"]
    } else {
        ["Minimum", "Maximum"]
    };
    let boxes: Vec<Entity<ui::InputState>> = hints
        .iter()
        .enumerate()
        .map(|(side, hint)| {
            let field = filter.field.clone();
            typed(
                draw,
                &format!("{name}-{side}"),
                hint,
                window,
                cx,
                move |draw, text, cx| {
                    let (mut low, mut high) = match draw.state.read(cx).report.filters.get(&field) {
                        Some(FilterValue::Range(l, h)) => (l.clone(), h.clone()),
                        _ => Default::default(),
                    };
                    *if side == 0 { &mut low } else { &mut high } = text;
                    set(draw, &field, FilterValue::Range(low, high), cx);
                },
            )
        })
        .collect();
    let backwards = match draw.state.read(cx).report.filters.get(&filter.field) {
        Some(FilterValue::Range(low, high)) if !low.is_empty() && !high.is_empty() => {
            if date {
                low > high
            } else {
                low.parse::<f64>().ok() > high.parse::<f64>().ok()
            }
        }
        _ => false,
    };
    let t = theme::get(cx);
    let wide = t.space.s6 * 6.;
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(t.space.s2)
                .children(boxes.iter().map(|state| ui::field(state).width(wide))),
        )
        .children(backwards.then(|| {
            ui::inline_error("The first must be at or below the second.", cx).into_any_element()
        }))
        .into_any_element()
}

pub(super) fn filters(
    draw: &Draw,
    report: &Report,
    generation: u64,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut controls: Vec<(String, AnyElement)> = Vec::new();
    for (i, filter) in report.filters.iter().enumerate() {
        let name = format!("filter-{generation}-{i}");
        let control = match filter.kind {
            FilterKind::Select => pick_one(draw, filter, report, &name, window, cx),
            FilterKind::Multi => several(draw, filter, report, &name, cx),
            FilterKind::Search => {
                let field = filter.field.clone();
                search_box(draw, &name, "Search", window, cx, move |draw, text, cx| {
                    set(draw, &field, FilterValue::Text(text), cx)
                })
            }
            FilterKind::Range | FilterKind::Date => bounds(draw, filter, &name, window, cx),
        };
        controls.push((filter.label.clone(), control));
    }
    let t = theme::get(cx);
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(t.space.s4)
        .children(controls.into_iter().map(|(label, control)| {
            div()
                .flex()
                .flex_col()
                .gap(t.space.s1)
                .min_w_0()
                .child(text_line(label, t.color.text_subtle, Role::Quiet, cx))
                .child(control)
        }))
        .into_any_element()
}
