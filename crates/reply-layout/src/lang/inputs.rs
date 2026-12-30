//! Live pages: sliders, choices, toggles, numbers, `Calc` values and presets.

use std::collections::HashMap;

use super::expr::{Call, Statement, Value};
use super::model::{Choice, Input, InputKind, Part, PartKind, Preset};
use super::reader::Reader;
use crate::live::{evaluate_formula, read_number};
use crate::text::fields;

pub(super) const INPUT_PARTS: [&str; 4] = ["Slider", "Choice", "Toggle", "Number"];
const MAX_INPUTS: usize = 12;
const MAX_OPTIONS: usize = 6;
const MAX_PRESETS: usize = 6;

/// A step that moves about a hundred times across the range, on a round number.
fn default_step(min: f64, max: f64) -> f64 {
    if min.fract() == 0.0 && max.fract() == 0.0 && max - min <= 200.0 {
        return 1.0;
    }
    let rough = (max - min) / 100.0;
    let magnitude = 10f64.powf(rough.log10().floor());
    let lead = rough / magnitude;
    magnitude
        * if lead >= 5.0 {
            5.0
        } else if lead >= 2.0 {
            2.0
        } else {
            1.0
        }
}

fn read_input(
    reader: &mut Reader,
    id: &str,
    call: &Call,
    saved: Option<f64>,
) -> Option<Input> {
    let label = reader.raw(call.args.first()).filter(|l| !l.is_empty());
    let caption = reader
        .raw(call.kw(&["caption", "note"]))
        .filter(|c| !c.is_empty());
    let input = |kind, label, start, value, min, max, step, unit: Option<String>| {
        Some(Input {
            id: id.to_string(),
            kind,
            label,
            start,
            value,
            min,
            max,
            step,
            unit: unit.filter(|u| !u.is_empty()),
            caption: caption.clone(),
        })
    };

    if call.name == "Toggle" {
        let start = reader.bool(call.args.get(1));
        let (Some(label), Some(start)) = (label, start) else {
            reader.problem(format!(
                "{id} — a toggle is Toggle(\"Label\", true/false)"
            ));
            return None;
        };
        let start = f64::from(u8::from(start));
        let value = saved.filter(|v| *v == 0.0 || *v == 1.0).unwrap_or(start);
        let on = reader.raw(call.option("on", 2)).filter(|s| !s.is_empty());
        let off = reader.raw(call.option("off", 3)).filter(|s| !s.is_empty());
        let kind = InputKind::Toggle { on, off };
        return input(kind, label, start, value, 0.0, 1.0, 1.0, None);
    }

    let start = reader.number(call.args.get(1));
    let (Some(label), Some(start)) = (label, start) else {
        reader.problem(match call.name.as_str() {
            "Slider" => format!("{id} — a slider is Slider(\"Label\", start, min, max, step, \"unit\")"),
            "Number" => format!("{id} — a number input is Number(\"Label\", start, min: 0, max: 100, step: 1, unit: \"$\")"),
            _ => format!("{id} — a choice is Choice(\"Label\", start, [\"Option | value\"])"),
        });
        return None;
    };

    if call.name == "Choice" {
        let mut options = Vec::new();
        for item in reader.list(call.args.get(2)).unwrap_or_default() {
            let [name, amount] = fields(&reader.raw(Some(&item)).unwrap_or_default());
            match read_number(&amount).filter(|_| !name.is_empty()) {
                None => reader.problem(format!("{id} — an option is \"Label | number\"")),
                Some(value) if options.len() < MAX_OPTIONS => {
                    options.push(Choice { label: name, value })
                }
                Some(_) => {}
            }
        }
        if options.len() < 2 {
            reader.problem(format!(
                "{id} — a choice needs two to {MAX_OPTIONS} options"
            ));
            return None;
        }
        let offered = |v: f64| options.iter().any(|o| o.value == v);
        let first = if offered(start) {
            start
        } else {
            options[0].value
        };
        let value = saved.filter(|v| offered(*v)).unwrap_or(first);
        return input(
            InputKind::Choice(options),
            label,
            first,
            value,
            0.0,
            0.0,
            0.0,
            None,
        );
    }

    let kept = |min: f64, max: f64| {
        saved
            .filter(|v| v.is_finite() && *v >= min && *v <= max)
            .unwrap_or_else(|| start.max(min).min(max))
    };
    if call.name == "Number" {
        let min = reader.number(call.option("min", 2)).unwrap_or(-1e9);
        let max = reader.number(call.option("max", 3)).unwrap_or(1e9);
        if max <= min {
            reader.problem(format!(
                "{id} — a number input needs max larger than min"
            ));
            return None;
        }
        let step = reader
            .number(call.option("step", 4))
            .filter(|s| *s > 0.0)
            .unwrap_or(1.0);
        let unit = reader.raw(call.option("unit", 5));
        let start_in = start.max(min).min(max);
        return input(
            InputKind::Number,
            label,
            start_in,
            kept(min, max),
            min,
            max,
            step,
            unit,
        );
    }

    let min = reader.number(call.option("min", 2));
    let max = reader.number(call.option("max", 3));
    let (Some(min), Some(max)) = (min, max) else {
        reader.problem(format!("{id} — a slider needs a min and a larger max"));
        return None;
    };
    if max <= min {
        reader.problem(format!("{id} — a slider needs a min and a larger max"));
        return None;
    }
    // Slider("Label", 7, 0, 20, "%") leaves the step out: the fifth is the unit.
    let fifth = reader.resolve(call.args.get(4));
    let step = reader
        .number(call.kw(&["step"]))
        .filter(|s| *s > 0.0)
        .or(match &fifth {
            Some(Value::Num(n)) if *n > 0.0 => Some(*n),
            _ => None,
        })
        .unwrap_or_else(|| default_step(min, max));
    let unit = reader.raw(call.kw(&["unit"])).or_else(|| match fifth {
        Some(Value::Str(s)) => Some(s),
        _ => reader.raw(call.args.get(5)),
    });
    let start_in = start.max(min).min(max);
    input(
        InputKind::Slider,
        label,
        start_in,
        kept(min, max),
        min,
        max,
        step,
        unit,
    )
}

/// Work out every input and `Calc`. A `Calc` may be written before the values
/// it reads, so they are tried until a pass adds nothing.
pub(super) fn go_live(
    reader: &mut Reader,
    statements: &[Statement],
    values: &HashMap<String, f64>,
) {
    let mut scope = HashMap::new();
    let mut calcs: Vec<(String, String)> = Vec::new();
    for Statement { name, value } in statements {
        let Value::Call(call) = value else { continue };
        if name.is_empty() {
            continue;
        }
        if INPUT_PARTS.contains(&call.name.as_str()) {
            if reader.inputs.len() >= MAX_INPUTS {
                reader.problem(format!("{name} — more than {MAX_INPUTS} inputs"));
                continue;
            }
            if let Some(input) = read_input(reader, name, call, values.get(name).copied()) {
                scope.insert(name.clone(), input.value);
                match reader.inputs.iter_mut().find(|i| i.id == *name) {
                    Some(slot) => *slot = input,
                    None => reader.inputs.push(input),
                }
            }
        } else if call.name == "Calc" {
            match reader.raw(call.args.first()).filter(|f| !f.is_empty()) {
                Some(formula) => calcs.push((name.clone(), formula)),
                None => reader.problem(format!("{name} — a value is Calc(\"formula\")")),
            }
            reader.mark_used(name);
        }
    }
    reader.live = !reader.inputs.is_empty() || !calcs.is_empty();
    let mut waiting = calcs;
    let mut failures = HashMap::new();
    while !waiting.is_empty() {
        let before = waiting.len();
        waiting.retain(|(name, formula)| match evaluate_formula(formula, &scope) {
            Ok(value) => {
                scope.insert(name.clone(), value);
                false
            }
            Err(error) => {
                failures.insert(name.clone(), error);
                true
            }
        });
        if waiting.len() == before {
            break;
        }
    }
    if reader.closed {
        for (name, _) in &waiting {
            let why = failures.get(name).cloned().unwrap_or_default();
            reader.problem(format!("{name} — {why}"));
        }
    }
    reader.scope = scope;
}

fn presets(reader: &mut Reader, value: Option<&Value>, key: &str) -> Vec<Preset> {
    let mut presets = Vec::new();
    for call in reader.calls(value, "Preset", key) {
        let label = reader.words(call.args.first());
        let map = reader.object(call.args.get(1));
        let (Some(label), Some(map)) = (label, map) else {
            reader.problem(format!(
                "{key} — a preset is Preset(\"Label\", {{ input: value }})"
            ));
            continue;
        };
        let mut values = Vec::new();
        for (input, raw) in map {
            match reader.number(Some(&raw)) {
                Some(number) => values.push((input, number)),
                None => reader.problem(format!(
                    "{key} — preset \"{label}\" needs numeric values for \"{input}\""
                )),
            }
        }
        if !values.is_empty() && presets.len() < MAX_PRESETS {
            presets.push(Preset { label, values });
        }
    }
    presets
}

pub(super) fn controls(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let (title, list, rest) = reader.titled(&call.args);
    let mut inputs = Vec::new();
    for item in reader.list(list).unwrap_or_default() {
        let named = match &item {
            Value::Ref(name) => Some(name.clone()),
            _ => None,
        };
        let input = named.as_deref().and_then(|n| reader.input(n).cloned());
        if let Some(name) = &named {
            reader.mark_used(name);
        }
        match input {
            Some(input) => inputs.push(input),
            None => {
                if named.as_deref().is_none_or(|n| reader.has(n)) || reader.closed {
                    reader.problem(format!(
                        "{key} — lists inputs by name: give each Slider or Choice its own line"
                    ));
                }
            }
        }
    }
    let after = call.args.get(rest);
    let preset_list = match call.kw(&["presets"]) {
        Some(list) => Some(list),
        None => after.filter(|_| reader.list(after).is_some()),
    };
    let presets = match preset_list {
        Some(list) => presets(reader, Some(list), key),
        None => Vec::new(),
    };
    let cols = reader
        .number(call.kw(&["cols", "columns"]))
        .filter(|c| (1.0..=3.0).contains(c))
        .map(|c| c.round() as u8);
    let subtitle = reader.words(call.kw(&["subtitle"]));
    (!inputs.is_empty()).then_some(PartKind::Controls {
        title,
        subtitle,
        cols,
        inputs,
        presets,
    })
}

/// An input placed by itself is a frame of one.
pub(super) fn lone(reader: &mut Reader, name: &str, key: &str) -> Option<Part> {
    if let Some(input) = reader.input(key) {
        return Some(Part {
            key: key.to_string(),
            kind: PartKind::Controls {
                title: String::new(),
                subtitle: None,
                cols: None,
                inputs: vec![input.clone()],
                presets: Vec::new(),
            },
        });
    }
    if !reader.has(key) {
        reader.problem(format!(
            "{key} — give a {name} its own line (`name = {name}(…)`) so formulas can name it"
        ));
    }
    None
}
