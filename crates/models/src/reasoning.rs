//! What a model's reasoning control offers, and the words for it
//! (`model-selector/model-settings.ts`, `budget.ts`).

use serde_json::{json, Value};

use crate::types::{Model, Reasoning};

const BUDGET_FLOOR: i64 = 1024;
const BUDGET_FALLBACK_CEILING: i64 = 32_000;

/// One choice in the reasoning list. `next` is the model's reasoning once chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub next: Reasoning,
    pub current: bool,
}

pub fn level_label(level: &str) -> String {
    match level.to_ascii_lowercase().as_str() {
        "xhigh" => "X-High".into(),
        "xlow" => "X-Low".into(),
        _ => {
            let mut chars = level.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        }
    }
}

fn plain(label: &str) -> String {
    label.to_ascii_lowercase().replace([' ', '_', '-'], "")
}

/// Accent ladder step above Low (0 = Off, budgets, Low).
pub fn effort_tier(label: &str) -> u8 {
    match plain(label).as_str() {
        "medium" => 1,
        "high" | "thinking" => 2,
        "xhigh" => 3,
        "max" => 4,
        _ => 0,
    }
}

/// The step a level word wears: `Some(0)` is Low, `None` stays plain.
pub fn effort_step(label: &str) -> Option<u8> {
    match plain(label).as_str() {
        "low" | "minimal" => Some(0),
        _ => Some(effort_tier(label)).filter(|tier| *tier > 0),
    }
}

/// `1024` → `1k`, `12500` → `12.5k`.
pub fn short_tokens(n: i64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    let value = (n as f64 / 100.0).round() / 10.0;
    format!("{value}k")
}

pub fn budget_range(r: &Reasoning, max_output: Option<i64>) -> (i64, i64) {
    let min = BUDGET_FLOOR.max(r.min.unwrap_or(BUDGET_FLOOR));
    let advertised = r.max.or(max_output).unwrap_or(BUDGET_FALLBACK_CEILING);
    let capped = match max_output {
        Some(max) if max > 0 => advertised.min(max - 1),
        _ => advertised,
    };
    (min, capped.max(min + 1))
}

pub fn budget_presets(min: i64, max: i64) -> Vec<(i64, String)> {
    let mut out = vec![(min, short_tokens(min))];
    out.extend(
        [4000, 8000, 16000, 32000, 64000]
            .into_iter()
            .filter(|v| *v > min && *v < max)
            .take(3)
            .map(|v| (v, short_tokens(v))),
    );
    out.push((max, "Max".into()));
    out
}

pub fn choices(r: Option<&Reasoning>, max_output: Option<i64>) -> Vec<Choice> {
    let Some(r) = r else { return Vec::new() };
    let on = r.is_on();
    let can_turn_off = r.toggleable != Some(false);
    let with = |enabled: bool, default: Option<Value>| {
        let mut next = r.clone();
        next.enabled = Some(enabled);
        if let Some(default) = default {
            next.default = Some(default);
        }
        next
    };
    let off = can_turn_off.then(|| Choice {
        key: "off".into(),
        label: "Off".into(),
        next: with(false, None),
        current: !on,
    });
    let mut out: Vec<Choice> = off.into_iter().collect();
    match r.kind.as_str() {
        "effort" => {
            let levels = r.levels.clone().unwrap_or_default();
            if levels.is_empty() {
                return Vec::new();
            }
            let chosen = r.default_text().or_else(|| levels.last().cloned()).unwrap_or_default();
            out.extend(
                levels
                    .iter()
                    .filter(|l| !can_turn_off || !l.eq_ignore_ascii_case("none"))
                    .map(|level| Choice {
                        key: format!("level:{level}"),
                        label: level_label(level),
                        next: with(true, Some(json!(level))),
                        current: on && *level == chosen,
                    }),
            );
        }
        "toggle" => out.push(Choice {
            key: "on".into(),
            label: "Thinking".into(),
            next: with(true, Some(json!(true))),
            current: on,
        }),
        "budget" => {
            let (min, max) = budget_range(r, max_output);
            let stored = r.default.as_ref().and_then(Value::as_i64).unwrap_or(min).clamp(min, max);
            let mut sizes = budget_presets(min, max);
            if !sizes.iter().any(|(v, _)| *v == stored) {
                sizes.push((stored, short_tokens(stored)));
                sizes.sort_by_key(|(v, _)| *v);
            }
            out.extend(sizes.into_iter().map(|(value, label)| Choice {
                key: format!("budget:{value}"),
                label,
                next: with(true, Some(json!(value))),
                current: on && value == stored,
            }));
        }
        _ => return Vec::new(),
    }
    out
}

/// The word shown on a row for the chosen setting.
pub fn summary(r: Option<&Reasoning>, max_output: Option<i64>) -> Option<String> {
    choices(r, max_output).into_iter().find(|c| c.current).map(|c| c.label)
}

fn is_thinking_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["reasoner", "reasoning", "thinking"].iter().any(|w| key.contains(w))
}

/// Whether thinking should be on once `model` is picked: off for a model that
/// cannot think, forced by a `-thinking` / plain pair among the provider's
/// models, else left as the user had it (`syncThinkingForSelectedModel`).
pub fn thinking_for_selection(model: &Model, provider_models: &[&Model], current: bool) -> bool {
    if !model.supports_thinking {
        return false;
    }
    let keys: Vec<&str> = provider_models.iter().map(|m| m.model_key.as_str()).collect();
    let thinking = keys.iter().filter(|k| is_thinking_key(k)).count();
    if keys.len() < 2 || thinking == 0 || thinking == keys.len() {
        return current;
    }
    is_thinking_key(&model.model_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effort(levels: &[&str], default: &str) -> Reasoning {
        Reasoning {
            kind: "effort".into(),
            levels: Some(levels.iter().map(|s| s.to_string()).collect()),
            default: Some(json!(default)),
            enabled: Some(true),
            ..Reasoning::default()
        }
    }

    fn labels(r: &Reasoning, max: Option<i64>) -> Vec<String> {
        choices(Some(r), max)
            .into_iter()
            .map(|c| if c.current { format!("[{}]", c.label) } else { c.label })
            .collect()
    }

    #[test]
    fn colours_levels_above_low() {
        let tiers: Vec<u8> =
            ["Off", "Minimal", "Low", "Medium", "High", "X-High", "Max"].iter().map(|l| effort_tier(l)).collect();
        assert_eq!(tiers, [0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(effort_tier("Thinking"), 2);
        assert_eq!(effort_tier("8K"), 0);
        assert_eq!(effort_step("Off"), None);
        assert_eq!(effort_step("Minimal"), Some(0));
        assert_eq!(effort_step("8K"), None);
    }

    #[test]
    fn offers_off_and_the_levels_without_a_second_none() {
        assert_eq!(labels(&effort(&["none", "low", "medium", "high"], "high"), None), ["Off", "Low", "Medium", "[High]"]);
        assert_eq!(labels(&effort(&["low", "xhigh"], "xhigh"), None), ["Off", "Low", "[X-High]"]);
    }

    #[test]
    fn writes_the_chosen_level_and_off_as_disabled() {
        let r = effort(&["low", "high"], "high");
        let all = choices(Some(&r), None);
        assert_eq!(all[1].next.default, Some(json!("low")));
        assert_eq!(all[0].next.enabled, Some(false));
    }

    #[test]
    fn has_no_off_for_a_model_that_always_reasons() {
        let mut r = effort(&["low", "medium", "high"], "high");
        r.toggleable = Some(false);
        assert_eq!(labels(&r, None), ["Low", "Medium", "[High]"]);
    }

    #[test]
    fn offers_on_or_off_for_a_switch_only_model() {
        let mut r = Reasoning { kind: "toggle".into(), default: Some(json!(true)), ..Reasoning::default() };
        assert_eq!(labels(&r, None), ["Off", "[Thinking]"]);
        r.enabled = Some(false);
        assert_eq!(labels(&r, None), ["[Off]", "Thinking"]);
    }

    #[test]
    fn lists_budget_presets_and_keeps_a_stored_size() {
        let mut r = Reasoning { kind: "budget".into(), default: Some(json!(16000)), ..Reasoning::default() };
        assert_eq!(labels(&r, Some(64_000)), ["Off", "1k", "4k", "8k", "[16k]", "Max"]);
        r.default = Some(json!(12_000));
        assert_eq!(labels(&r, Some(64_000)), ["Off", "1k", "4k", "8k", "[12k]", "16k", "Max"]);
        assert_eq!(choices(Some(&r), Some(64_000))[2].next.default, Some(json!(4000)));
    }

    #[test]
    fn nothing_to_choose_without_reasoning() {
        assert!(choices(None, None).is_empty());
        assert_eq!(summary(None, None), None);
        assert_eq!(summary(Some(&effort(&["low", "high"], "low")), None).as_deref(), Some("Low"));
    }
}
