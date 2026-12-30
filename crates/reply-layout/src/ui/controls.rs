//! The inputs of a live page. Moving one reads the whole page again.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{card, equal_rows, quiet};
use super::Draw;
use crate::lang::model::{Input, InputKind, Preset};
use crate::live::format_live;

/// A control's own state, kept with the subscription that reports it.
struct Held<T> {
    state: Entity<T>,
    _changes: Subscription,
}

fn set(draw: &Draw, id: &str, value: f64, cx: &mut App) {
    let id = id.to_string();
    draw.change(cx, |state| {
        state.values.insert(id, value);
    });
}

fn slider(draw: &Draw, input: &Input, window: &mut Window, cx: &mut App) -> AnyElement {
    let key = SharedString::from(format!("slider-{}", input.id));
    let held = window.use_keyed_state(key, cx, |_, cx| {
        let (min, max, step) = (input.min as f32, input.max as f32, input.step as f32);
        let start = input.value as f32;
        let state = cx.new(|_| {
            ui::SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(start)
        });
        let (draw, id) = (draw.clone(), input.id.clone());
        let changes = cx.subscribe(&state, move |_, _, event: &ui::SliderEvent, cx| {
            let ui::SliderEvent::Change(value) = event else {
                return;
            };
            // Through text, so 0.1 stays 0.1 and not the nearest f32.
            let value = value.end().to_string().parse().unwrap_or_default();
            set(&draw, &id, value, cx);
        });
        Held {
            state,
            _changes: changes,
        }
    });
    let state = held.read(cx).state.clone();
    // A preset or Reset moves the value without the slider being touched.
    if state.read(cx).value().end() != input.value as f32 {
        let value = input.value as f32;
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
    let shown = format_live(input.value, input.unit.as_deref().unwrap_or_default());
    ui::slider(&state, input.label.clone(), shown).into_any_element()
}

fn number(draw: &Draw, input: &Input, window: &mut Window, cx: &mut App) -> AnyElement {
    let key = SharedString::from(format!("number-{}", input.id));
    let held = window.use_keyed_state(key, cx, |window, cx| {
        let start = input.value.to_string();
        let state = cx.new(|cx| ui::InputState::new(window, cx).default_value(start));
        let (draw, id) = (draw.clone(), input.id.clone());
        let changes = cx.subscribe(&state, move |_, state, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                // An unfinished number changes nothing.
                if let Ok(value) = state.read(cx).value().trim().parse() {
                    set(&draw, &id, value, cx);
                }
            }
        });
        Held {
            state,
            _changes: changes,
        }
    });
    let state = held.read(cx).state.clone();
    let typed: Option<f64> = state.read(cx).value().trim().parse().ok();
    if typed.is_some_and(|t| t >= input.min && t <= input.max && t != input.value) {
        let value = input.value.to_string();
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
    let outside = typed.is_none_or(|t| t < input.min || t > input.max);
    let t = theme::get(cx).clone();
    let limits = outside.then(|| {
        let unit = input.unit.as_deref().unwrap_or_default();
        format!(
            "Enter a number from {} to {}.",
            format_live(input.min, unit),
            format_live(input.max, unit)
        )
    });
    div()
        .flex()
        .flex_col()
        .gap(t.space.s1)
        .child(ui::number(&state).width(theme::MENU_WIDTH).invalid(outside))
        .when_some(limits, |d, words| d.child(ui::inline_error(words, cx)))
        .into_any_element()
}

fn control(draw: &Draw, input: &Input, window: &mut Window, cx: &mut App) -> AnyElement {
    match &input.kind {
        InputKind::Slider => slider(draw, input, window, cx),
        InputKind::Number => number(draw, input, window, cx),
        InputKind::Choice(options) => {
            let chosen = options
                .iter()
                .position(|o| o.value == input.value)
                .unwrap_or(0);
            let values: Vec<f64> = options.iter().map(|o| o.value).collect();
            let choices: Vec<(String, String)> = options
                .iter()
                .enumerate()
                .map(|(at, o)| (at.to_string(), o.label.clone()))
                .collect();
            let (draw, id) = (draw.clone(), input.id.clone());
            ui::segmented(
                SharedString::from(format!("choice-{}", input.id)),
                input.label.clone(),
                choices,
                chosen.to_string(),
            )
            .on_change(move |value, _, cx| {
                if let Some(picked) = value.parse::<usize>().ok().and_then(|at| values.get(at)) {
                    set(&draw, &id, *picked, cx);
                }
            })
            .into_any_element()
        }
        InputKind::Toggle { on, off } => {
            let is_on = input.value != 0.0;
            let word = if is_on {
                on.clone().unwrap_or_else(|| "On".into())
            } else {
                off.clone().unwrap_or_else(|| "Off".into())
            };
            let (draw, id) = (draw.clone(), input.id.clone());
            let t = theme::get(cx);
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .child(
                    ui::switch(
                        SharedString::from(format!("toggle-{}", input.id)),
                        is_on,
                        input.label.clone(),
                    )
                    .on_change(move |on, _, cx| set(&draw, &id, f64::from(u8::from(on)), cx)),
                )
                .child(word)
                .into_any_element()
        }
    }
}

pub(crate) fn controls(
    draw: &Draw,
    cols: Option<u8>,
    inputs: &[Input],
    presets: &[Preset],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cells: Vec<AnyElement> = inputs
        .iter()
        .map(|input| {
            let label = quiet(draw, &input.label, window, cx);
            let caption = input.caption.as_deref().map(|c| quiet(draw, c, window, cx));
            let control = control(draw, input, window, cx);
            let t = theme::get(cx);
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(t.space.s1)
                .child(label)
                .child(control)
                .when_some(caption, |d, c| d.child(c))
                .into_any_element()
        })
        .collect();
    let per = if draw.narrow() {
        1
    } else {
        cols.map_or(1, usize::from)
    };
    let moved = inputs.iter().any(|i| i.value != i.start);
    let t = theme::get(cx).clone();
    let mut actions = div().flex().flex_wrap().gap(t.space.s2);
    for (at, preset) in presets.iter().enumerate() {
        let (held, values) = (draw.clone(), preset.values.clone());
        actions = actions.child(
            ui::button(
                ("preset", at),
                preset.label.clone(),
                ui::ButtonKind::Secondary,
                cx,
            )
            .on_click(move |_, _, cx| {
                let values = values.clone();
                held.change(cx, |state| state.values.extend(values));
            }),
        );
    }
    if moved {
        let held = draw.clone();
        let ids: Vec<String> = inputs.iter().map(|i| i.id.clone()).collect();
        actions = actions.child(
            ui::button("reset", "Reset", ui::ButtonKind::Ghost, cx).on_click(move |_, _, cx| {
                let ids = ids.clone();
                held.change(cx, |state| {
                    for id in &ids {
                        state.values.remove(id);
                    }
                });
            }),
        );
    }
    card(cx)
        .flex()
        .flex_col()
        .gap(t.space.s3)
        .p(t.space.s3)
        .child(equal_rows(cells, per, cx))
        .when(moved || !presets.is_empty(), |d| d.child(actions))
        .into_any_element()
}
