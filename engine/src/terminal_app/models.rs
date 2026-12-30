//! The model list, in the order the desktop app's picker shows it.
//!
//! Three levels, as there (`ModelSelector.tsx`): the chat's own model and the
//! five most used; every provider, in the order of Settings → Providers
//! (shipped ones in `BUILT_IN_PROVIDER_ORDER`, then the ones the user added in
//! the order they were added); and a provider's models in the order its page
//! lists them (`sortOrder`, then name).
//!
//! "Most used" reads the same record the app writes (`agw:model-recent`, kept
//! by the engine as a client preference) and ranks it the same way
//! (`lib/model/model-usage.ts`): each pick counts 1 and the total halves every
//! two weeks. The terminal only reads it: the app keeps its own copy in memory
//! and would write over anything put there from outside.

use std::collections::HashMap;

use crate::db::{LLMProvider, ProviderModel};

/// `BUILT_IN_PROVIDER_ORDER` in `services/providers/built-in.ts`. A test
/// reads that file and fails when the two lists differ.
const BUILT_IN_ORDER: &[&str] = &[
    "anthropic",
    "claude-code",
    "antigravity",
    "openai-responses",
    "codex",
    "cursor",
    "meta",
    "opencode-go",
    "commandcode",
    "deepseek",
    "minimax",
    "kenari",
    "ark",
    "modal",
    "verda",
];
/// `RECENT_MAX` in `ModelSelector.tsx`.
const MOST_USED: usize = 5;
/// `USE_HALF_LIFE_MS` in `model-usage.ts`.
const HALF_LIFE_MS: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1000.0;
/// `MODEL_USAGE_KEY` in `model-usage.ts`.
const USAGE_PREF: &str = "agw:model-recent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    /// `provider:key`, the form a conversation records its model in.
    pub selection: String,
    pub name: String,
    pub provider: String,
    /// "262K", when the row says how much the model reads at once.
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderGroup {
    pub id: String,
    pub name: String,
    pub models: Vec<ModelChoice>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelMenu {
    /// Settings' order.
    pub providers: Vec<ProviderGroup>,
    /// Strongest first, at most [`MOST_USED`] and one more: the caller leaves
    /// out the chat's own model, which heads the list by itself.
    pub most_used: Vec<ModelChoice>,
}

impl ModelMenu {
    /// Read it from Aurora's database.
    pub fn load() -> Result<Self, String> {
        let db = crate::db::Database::open_headless().map_err(|e| format!("could not read Aurora's settings: {e}"))?;
        let providers = db.settings().get_all_providers().map_err(|e| format!("could not read the providers: {e}"))?;
        let models = db.models().list_all().map_err(|e| format!("could not read the models: {e}"))?;
        let usage = db.settings().client_prefs().ok().and_then(|prefs| prefs.values.get(USAGE_PREF).cloned());
        let menu = Self::build(&providers, &models, usage.as_deref(), chrono::Utc::now().timestamp_millis());
        if menu.providers.is_empty() {
            return Err("No models yet. Add a provider in the Aurora desktop app (Providers).".to_string());
        }
        Ok(menu)
    }

    /// The pure half of [`Self::load`]. `usage` is the app's record as it is
    /// stored: `{"provider:key": {"score", "last", "uses"}}`.
    pub fn build(providers: &[LLMProvider], models: &[ProviderModel], usage: Option<&str>, now_ms: i64) -> Self {
        let rank = |id: &str| BUILT_IN_ORDER.iter().position(|known| *known == id).unwrap_or(BUILT_IN_ORDER.len());
        // Shipped first, in the app's fixed order; then the user's own, as stored.
        let mut ordered: Vec<&LLMProvider> = providers.iter().filter(|p| p.enabled && !p.is_custom).collect();
        ordered.sort_by_key(|p| rank(&p.id));
        ordered.extend(providers.iter().filter(|p| p.enabled && p.is_custom));

        let mut groups = Vec::new();
        for provider in ordered {
            let name = provider.nickname.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&provider.name).to_string();
            let mut rows: Vec<&ProviderModel> = models.iter().filter(|m| m.enabled && m.provider_id == provider.id).collect();
            let label = |m: &ProviderModel| m.label.as_deref().map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&m.model_key).to_string();
            rows.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| label(a).cmp(&label(b))));
            let models: Vec<ModelChoice> = rows
                .into_iter()
                .map(|m| ModelChoice {
                    selection: format!("{}:{}", m.provider_id, m.model_key),
                    name: label(m),
                    provider: name.clone(),
                    context: m.context_window.filter(|w| *w > 0).map(short_tokens).unwrap_or_default(),
                })
                .collect();
            if !models.is_empty() {
                groups.push(ProviderGroup { id: provider.id.clone(), name, models });
            }
        }

        let weights = usage_weights(usage, now_ms);
        let mut used: Vec<(&ModelChoice, f64, i64)> = groups
            .iter()
            .flat_map(|g| &g.models)
            .filter_map(|m| weights.get(m.selection.as_str()).map(|(weight, last)| (m, *weight, *last)))
            .filter(|(_, weight, _)| *weight > 0.0)
            .collect();
        used.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.2.cmp(&a.2)));
        let most_used = used.into_iter().take(MOST_USED + 1).map(|(m, _, _)| m.clone()).collect();
        Self { providers: groups, most_used }
    }

    pub fn find(&self, selection: &str) -> Option<&ModelChoice> {
        self.providers.iter().flat_map(|g| &g.models).find(|m| m.selection == selection)
    }

    /// The most used models without `current`, at most five.
    pub fn most_used_besides(&self, current: Option<&str>) -> Vec<&ModelChoice> {
        self.most_used.iter().filter(|m| Some(m.selection.as_str()) != current).take(MOST_USED).collect()
    }
}

/// Each model's weight now and when it was last picked: its stored score,
/// halved for every two weeks since.
fn usage_weights(raw: Option<&str>, now_ms: i64) -> HashMap<String, (f64, i64)> {
    let Some(map) = raw.and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()) else {
        return HashMap::new();
    };
    let Some(map) = map.as_object() else { return HashMap::new() };
    map.iter()
        .filter_map(|(key, usage)| {
            let score = usage.get("score")?.as_f64()?;
            let last = usage.get("last")?.as_f64()? as i64;
            let age = (now_ms - last).max(0) as f64;
            let weight = if score <= 0.0 { 0.0 } else { score * 0.5_f64.powf(age / HALF_LIFE_MS) };
            Some((key.clone(), (weight, last)))
        })
        .collect()
}

/// "262K", "1M": a context window as the picker writes it.
fn short_tokens(tokens: i64) -> String {
    if tokens >= 1_000_000 {
        let m = tokens as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 { format!("{}M", m.round() as i64) } else { format!("{m:.1}M") }
    } else if tokens >= 1_000 {
        format!("{}K", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, name: &str, custom: bool, order: i32) -> LLMProvider {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": name, "nickname": null, "baseUrl": "https://example.com", "apiKey": "k", "model": "m",
            "contextWindow": 200000, "maxOutputTokens": 32000, "supportsToolStream": true, "enabled": true,
            "isCustom": custom, "customHeaders": null, "customParams": null, "providerType": "openai",
            "defaultTemperature": null, "defaultMaxTokens": null, "requiresApiKey": true, "sortOrder": order,
            "createdAt": "2026-10-28T00:00:00Z", "updatedAt": "2026-10-28T00:00:00Z"
        }))
        .expect("provider row")
    }

    fn model(provider: &str, key: &str, label: Option<&str>, order: i32) -> ProviderModel {
        serde_json::from_value(serde_json::json!({
            "id": format!("{provider}::{key}"), "providerId": provider, "modelKey": key, "label": label,
            "contextWindow": 262000, "maxOutputTokens": 64000, "enabled": true, "sortOrder": order
        }))
        .expect("model row")
    }

    const DAY: i64 = 24 * 60 * 60 * 1000;

    #[test]
    fn providers_follow_settings_and_models_follow_their_page() {
        let providers = [provider("mine", "My gateway", true, 0), provider("verda", "Verda", false, 1), provider("codex", "Codex", false, 2)];
        let models = [
            model("verda", "kimi", Some("Kimi K3.1 Pro"), 1),
            model("verda", "deepseek", Some("DeepSeek V4.1 Flash"), 0),
            model("codex", "gpt-6.1-sol", None, 0),
            model("mine", "b", Some("Beta"), 0),
            model("mine", "a", Some("Alpha"), 0),
        ];
        let menu = ModelMenu::build(&providers, &models, None, 0);
        let order: Vec<(&str, Vec<&str>)> =
            menu.providers.iter().map(|g| (g.name.as_str(), g.models.iter().map(|m| m.name.as_str()).collect())).collect();
        assert_eq!(
            order,
            [
                ("Codex", vec!["gpt-6.1-sol"]),
                ("Verda", vec!["DeepSeek V4.1 Flash", "Kimi K3.1 Pro"]),
                ("My gateway", vec!["Alpha", "Beta"]),
            ],
            "shipped providers in the app's order, then the user's own; models by their saved order, then by name"
        );
        assert_eq!(menu.find("verda:deepseek").map(|m| m.context.as_str()), Some("262K"));
        assert!(menu.most_used.is_empty(), "nothing has been used yet");
    }

    #[test]
    fn most_used_counts_how_often_and_how_lately() {
        let providers = [provider("verda", "Verda", false, 0), provider("codex", "Codex", false, 1)];
        let models = [model("verda", "deepseek", None, 0), model("verda", "kimi", None, 1), model("codex", "sol", None, 0)];
        let now = 100 * DAY;
        // Picked fifty times a month ago, three times today, once two days ago.
        let usage = format!(
            r#"{{"verda:deepseek":{{"score":50,"last":{},"uses":50}},"codex:sol":{{"score":3,"last":{},"uses":3}},"verda:kimi":{{"score":1,"last":{},"uses":1}},"gone:model":{{"score":9,"last":{},"uses":9}}}}"#,
            now - 28 * DAY, now, now - 2 * DAY, now
        );
        let menu = ModelMenu::build(&providers, &models, Some(&usage), now);
        let names: Vec<&str> = menu.most_used.iter().map(|m| m.selection.as_str()).collect();
        assert_eq!(names, ["verda:deepseek", "codex:sol", "verda:kimi"], "50 halved twice is 12.5, still ahead of 3; a model no longer listed is left out");
        let besides: Vec<&str> = menu.most_used_besides(Some("verda:deepseek")).iter().map(|m| m.selection.as_str()).collect();
        assert_eq!(besides, ["codex:sol", "verda:kimi"], "the chat's own model is not listed twice");
        assert!(ModelMenu::build(&providers, &models, Some("{not json"), now).most_used.is_empty());
    }

    /// The window has the same list (`crates/models/src/order.rs`). If one of
    /// them changes, this fails until the other follows.
    #[test]
    fn the_shipped_provider_order_is_the_windows() {
        let source = include_str!("../../../crates/models/src/order.rs");
        let list = source.split("BUILT_IN_ORDER: [&str; 15] = [").nth(1).and_then(|rest| rest.split("];").next()).expect("the list is in order.rs");
        let theirs: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
        assert_eq!(theirs, BUILT_IN_ORDER);
    }

    #[test]
    fn context_windows_read_like_the_picker() {
        assert_eq!((short_tokens(262_000), short_tokens(1_000_000), short_tokens(1_500_000), short_tokens(800)), ("262K".into(), "1M".into(), "1.5M".into(), "800".into()));
    }
}
