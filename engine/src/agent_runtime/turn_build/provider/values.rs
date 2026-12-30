//! Reasoning, thinking and Fast chosen for one turn by a host that does not
//! save them on the model row (the native window). They are laid over a copy
//! of the row, so the resolution reads them exactly where it reads the saved
//! ones. A value the model does not offer is refused, never sent.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::ProviderModel;

pub const NOT_SET_UP: &str =
    "The chosen model is not set up here, so its reasoning settings cannot be used and nothing was sent.";

/// All absent: the turn is exactly what the saved values make it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TurnValues {
    /// One of the row's effort levels.
    pub effort: Option<String>,
    /// Thinking on or off.
    pub thinking: Option<bool>,
    /// A thinking budget, for a row whose reasoning is a budget.
    pub budget_tokens: Option<u32>,
    /// The Fast switch (Cursor and Codex).
    pub fast: Option<bool>,
}

impl TurnValues {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `row` with these values in place of its saved ones, or why not.
    pub(super) fn over(
        &self,
        row: Option<&ProviderModel>,
        provider_id: &str,
        // The reply's cap as the turn will send it, the row's or the provider's.
        cap: i64,
    ) -> Result<ProviderModel, String> {
        // What Aurora presents to Google is not changed by this path.
        if provider_id == "antigravity" {
            return Err("Antigravity models use their saved settings; nothing was sent.".into());
        }
        let row = row.ok_or_else(|| NOT_SET_UP.to_string())?;
        let name = &row.model_key;
        let refuse = |what: String| Err(format!("{what} Nothing was sent."));
        if self.fast.is_some() && !matches!(provider_id, "codex" | "cursor") {
            return refuse(format!("{name} has no Fast mode."));
        }
        let profile = row.reasoning.as_ref().and_then(Value::as_object);
        let kind = profile.and_then(|p| p.get("type")).and_then(Value::as_str);
        if self.thinking == Some(true) && !row.supports_thinking {
            return refuse(format!("{name} has no thinking to switch on."));
        }
        if self.thinking == Some(false) && profile.is_some_and(|p| p.get("toggleable") == Some(&Value::Bool(false))) {
            return refuse(format!("{name} always thinks; it cannot be switched off."));
        }
        if let Some(effort) = &self.effort {
            let offered = kind == Some("effort")
                && profile
                    .and_then(|p| p.get("levels"))
                    .and_then(Value::as_array)
                    .is_some_and(|levels| levels.iter().any(|level| level.as_str() == Some(effort.as_str())));
            if !offered {
                return refuse(format!("{name} does not offer {effort} reasoning."));
            }
        }
        if let Some(budget) = self.budget_tokens {
            if kind != Some("budget") || budget == 0 || i64::from(budget) >= cap {
                return refuse(format!("{name} does not offer a thinking budget of {budget} tokens."));
            }
        }
        let mut chosen = row.clone();
        if let Some(mut profile) = profile.cloned() {
            if let Some(thinking) = self.thinking {
                profile.insert("enabled".into(), json!(thinking));
            }
            if let Some(effort) = &self.effort {
                profile.insert("default".into(), json!(effort));
            }
            if let Some(budget) = self.budget_tokens {
                profile.insert("default".into(), json!(budget));
            }
            chosen.reasoning = Some(Value::Object(profile));
        }
        Ok(chosen)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::{resolve_turn_model, EngineModelFacts, ProviderRows, ResolvedTurnModel, TurnModelInputs};
    use super::*;

    fn provider(id: &str, kind: &str) -> crate::db::LLMProvider {
        serde_json::from_value(json!({ "id": id, "name": id, "nickname": null, "baseUrl": "https://x.test/v1",
            "apiKey": "sk-made-up", "model": "", "contextWindow": 200000, "maxOutputTokens": 32000,
            "supportsToolStream": true, "enabled": true, "isCustom": false, "customHeaders": null,
            "customParams": null, "providerType": kind, "defaultTemperature": null, "defaultMaxTokens": null,
            "requiresApiKey": true, "sortOrder": 0, "createdAt": "", "updatedAt": "" }))
        .expect("provider")
    }

    fn model(provider: &str, key: &str, reasoning: serde_json::Value) -> ProviderModel {
        serde_json::from_value(json!({ "id": format!("{provider}::{key}"), "providerId": provider,
            "modelKey": key, "supportsThinking": true, "enabled": true, "reasoning": reasoning }))
        .expect("model")
    }

    fn rows() -> ProviderRows {
        ProviderRows {
            providers: vec![
                provider("codex", "codex"),
                provider("cursor", "cursor"),
                provider("anthropic", "anthropic"),
                provider("antigravity", "antigravity"),
            ],
            models: vec![
                model("codex", "gpt-6", json!({ "type": "effort", "levels": ["low", "high"], "default": "low" })),
                model("cursor", "grok", json!({ "type": "effort", "levels": ["low", "high"], "default": "low" })),
                model("anthropic", "opus", json!({ "type": "budget", "default": 4000 })),
                model("anthropic", "always", json!({ "type": "toggle", "toggleable": false })),
                model("antigravity", "gemini", json!({ "type": "effort", "levels": ["low", "high"] })),
            ],
            cursor_catalogue: ["grok-low", "grok-high", "grok-high-fast", "grok-low-fast"].map(String::from).to_vec(),
        }
    }

    fn resolve(selection: &str, values: TurnValues) -> Result<ResolvedTurnModel, String> {
        let facts = EngineModelFacts { values, ..EngineModelFacts::default() };
        resolve_turn_model(
            &rows(),
            TurnModelInputs {
                selection,
                selected_model: "",
                compaction_model: "",
                thinking_preference: true,
                facts: &facts,
            },
        )
        .map(|found| found.expect("a model"))
    }

    fn values(effort: Option<&str>, thinking: Option<bool>, budget: Option<u32>, fast: Option<bool>) -> TurnValues {
        TurnValues { effort: effort.map(str::to_string), thinking, budget_tokens: budget, fast }
    }

    #[test]
    fn absent_values_change_nothing() {
        for selection in ["codex:gpt-6", "cursor:grok", "anthropic:opus"] {
            let plain = serde_json::to_value(resolve(selection, TurnValues::default()).unwrap()).unwrap();
            let facts = EngineModelFacts::default();
            let inputs = TurnModelInputs { selection, selected_model: "", compaction_model: "", thinking_preference: true, facts: &facts };
            let before = serde_json::to_value(resolve_turn_model(&rows(), inputs).unwrap().unwrap()).unwrap();
            assert_eq!(plain, before, "{selection}");
        }
    }

    #[test]
    fn a_codex_turn_sends_the_chosen_effort_and_fast_lane() {
        let saved = resolve("codex:gpt-6", TurnValues::default()).unwrap();
        assert_eq!(saved.provider_config.reasoning.as_ref().unwrap().effort.as_deref(), Some("low"));
        assert!(saved.provider_config.custom_params.is_none());
        let chosen = resolve("codex:gpt-6", values(Some("high"), Some(true), None, Some(true))).unwrap();
        assert_eq!(chosen.provider_config.reasoning.as_ref().unwrap().effort.as_deref(), Some("high"));
        let sent = chosen.provider_config.custom_params.unwrap();
        assert_eq!(sent["service_tier"], "priority");
        let off = resolve("codex:gpt-6", values(None, Some(false), None, Some(false))).unwrap();
        assert!(!off.provider_config.reasoning.unwrap().enabled);
        assert_eq!(off.thinking_enabled, Some(false));
        assert!(off.provider_config.custom_params.is_none());
    }

    #[test]
    fn a_cursor_turn_folds_them_into_the_model_id() {
        assert_eq!(resolve("cursor:grok", TurnValues::default()).unwrap().model, "grok-low");
        let fast = resolve("cursor:grok", values(Some("high"), None, None, Some(true))).unwrap();
        assert_eq!(fast.model, "grok-high-fast");
        assert_eq!(resolve("cursor:grok", values(None, None, None, Some(false))).unwrap().model, "grok-low");
    }

    #[test]
    fn an_anthropic_turn_takes_the_budget_or_no_thinking() {
        let chosen = resolve("anthropic:opus", values(None, Some(true), Some(9000), None)).unwrap();
        assert_eq!(chosen.thinking_budget_tokens, Some(9000));
        assert_eq!(chosen.provider_config.reasoning.unwrap().budget_tokens, Some(9000));
        let off = resolve("anthropic:opus", values(None, Some(false), None, None)).unwrap();
        assert_eq!((off.thinking_enabled, off.thinking_budget_tokens), (Some(false), None));
    }

    #[test]
    fn a_value_the_model_does_not_offer_is_refused_in_words() {
        for (selection, choice, words) in [
            ("codex:gpt-6", values(Some("max"), None, None, None), "does not offer max reasoning"),
            ("anthropic:opus", values(Some("high"), None, None, None), "does not offer high reasoning"),
            ("anthropic:opus", values(None, None, None, Some(true)), "has no Fast mode"),
            ("anthropic:opus", values(None, None, Some(40_000), None), "thinking budget"),
            ("anthropic:always", values(None, Some(false), None, None), "always thinks"),
            ("antigravity:gemini", values(Some("high"), None, None, None), "saved settings"),
            ("codex:gone", values(Some("high"), None, None, None), "not set up"),
        ] {
            let refused = resolve(selection, choice).expect_err(selection);
            assert!(refused.contains(words), "{selection}: {refused}");
        }
    }
}
