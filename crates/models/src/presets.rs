//! The providers Aurora ships with. Most come from the engine's catalogue
//! (`provider_catalog_get_presets`); the subscription ones are listed here, as
//! `services/providers/presets/*.ts` does.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::types::{Model, Provider, Reasoning};

/// Deleted from Aurora: a saved row of one is removed at load.
pub const RETIRED: [&str; 1] = ["atlascloud"];

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pricing {
    pub cache_hit_per_mtok: Option<f64>,
    pub cache_miss_per_mtok: Option<f64>,
    pub output_per_mtok: Option<f64>,
    pub cache_write_per_mtok: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub nickname: Option<String>,
    pub base_url: String,
    pub model: String,
    pub context_window: i64,
    pub max_output_tokens: i64,
    pub supports_thinking: bool,
    pub supports_tool_stream: bool,
    pub supports_vision: bool,
    pub custom_models: Vec<String>,
    pub model_aliases: BTreeMap<String, String>,
    pub provider_type: String,
    pub default_temperature: Option<f64>,
    pub default_max_tokens: Option<i64>,
    pub requires_api_key: bool,
    pub model_pricing: BTreeMap<String, Pricing>,
    pub model_context_windows: BTreeMap<String, i64>,
    pub model_reasoning: BTreeMap<String, Reasoning>,
    pub model_vision: BTreeMap<String, bool>,
    pub custom_headers: Option<Map<String, Value>>,
}

impl Preset {
    pub fn provider(&self) -> Provider {
        Provider {
            id: self.id.clone(),
            name: self.name.clone(),
            nickname: self.nickname.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            context_window: self.context_window,
            max_output_tokens: self.max_output_tokens,
            supports_tool_stream: self.supports_tool_stream,
            provider_type: Some(self.provider_type.clone()).filter(|t| !t.is_empty()),
            default_temperature: self.default_temperature,
            default_max_tokens: self.default_max_tokens,
            requires_api_key: self.requires_api_key,
            custom_headers: self.custom_headers.clone(),
            enabled: true,
            is_custom: false,
            ..Provider::default()
        }
    }

    /// The model rows a preset seeds.
    pub fn models(&self) -> Vec<Model> {
        let keys = if self.custom_models.is_empty() { std::slice::from_ref(&self.model) } else { &self.custom_models[..] };
        let mut seen: Vec<&String> = Vec::new();
        keys.iter()
            .filter(|k| !k.is_empty())
            .filter(|k| {
                let fresh = !seen.contains(k);
                seen.push(k);
                fresh
            })
            .enumerate()
            .map(|(index, key)| {
                let price = self.model_pricing.get(key);
                let mut model = Model::new(&self.id, key);
                model.label = self.model_aliases.get(key).cloned();
                model.reasoning = self.model_reasoning.get(key).cloned();
                model.context_window = self.model_context_windows.get(key).copied();
                model.supports_vision = self.model_vision.get(key).copied().unwrap_or(self.supports_vision);
                model.supports_thinking = self.supports_thinking;
                model.supports_tool_stream = self.supports_tool_stream;
                model.sort_order = index as i32;
                model.price_cache_hit_per_mtok = price.and_then(|p| p.cache_hit_per_mtok);
                model.price_cache_miss_per_mtok = price.and_then(|p| p.cache_miss_per_mtok);
                model.price_output_per_mtok = price.and_then(|p| p.output_per_mtok);
                model.price_cache_write_per_mtok = price.and_then(|p| p.cache_write_per_mtok);
                model.price_currency = price.map(|_| "USD".to_string());
                model
            })
            .collect()
    }
}

/// `(id, alias, input, cached, output)` per million tokens.
type Seed = (&'static str, &'static str, f64, f64, f64);

struct Subscription {
    id: &'static str,
    name: &'static str,
    nickname: Option<&'static str>,
    base_url: &'static str,
    model: &'static str,
    window: i64,
    output: i64,
    vision: bool,
    provider_type: &'static str,
    requires_key: bool,
    seeds: &'static [Seed],
}

const CODEX_SEEDS: [Seed; 5] = [
    ("gpt-5.6-sol", "GPT-5.6 Sol", 0.0, 0.0, 0.0),
    ("gpt-5.6-terra", "GPT-5.6 Terra", 0.0, 0.0, 0.0),
    ("gpt-5.6-luna", "GPT-5.6 Luna", 0.0, 0.0, 0.0),
    ("gpt-5.5", "GPT-5.5", 0.0, 0.0, 0.0),
    ("gpt-5.5-pro", "GPT-5.5 Pro", 0.0, 0.0, 0.0),
];
const CLAUDE_SEEDS: [Seed; 4] = [
    ("claude-sonnet-5", "Claude Sonnet 5", 0.0, 0.0, 0.0),
    ("claude-opus-5", "Claude Opus 5", 0.0, 0.0, 0.0),
    ("claude-fable-5-1", "Claude Fable 5.1", 0.0, 0.0, 0.0),
    ("claude-haiku-4-5-20251001", "Claude Haiku 4.5", 0.0, 0.0, 0.0),
];
const VERDA_SEEDS: [Seed; 2] = [
    ("deepseek-4-1-flash-1017", "DeepSeek V4.1 Flash 1017", 0.15, 0.006, 0.6),
    ("kimi-k3-1-pro", "Kimi K3.1 Pro", 2.0, 0.2, 10.0),
];
const ROUTER_SEEDS: [Seed; 2] = [("glm-5.3", "GLM-5.3", -1.0, 0.0, 0.0), ("gpt-5.5", "GPT-5.5", -1.0, 0.0, 0.0)];

fn subscriptions() -> [Subscription; 8] {
    [
        Subscription { id: "codex", name: "Codex (ChatGPT)", nickname: Some("Codex"), base_url: "https://chatgpt.com/backend-api/codex", model: "gpt-5.6-sol", window: 260_000, output: 128_000, provider_type: "codex", seeds: &CODEX_SEEDS, ..BASE },
        Subscription { id: "claude-code", name: "Claude Code (claude.ai)", nickname: Some("Claude Code"), base_url: "https://api.anthropic.com/v1", model: "claude-sonnet-5", provider_type: "claude-code", seeds: &CLAUDE_SEEDS, ..BASE },
        Subscription { id: "antigravity", name: "Antigravity", nickname: Some("Antigravity"), base_url: "https://daily-cloudcode-pa.googleapis.com", model: "gemini-3.8-flash-high", window: 1_048_576, output: 65_536, provider_type: "antigravity", ..BASE },
        Subscription { id: "cursor", name: "Cursor", nickname: Some("Cursor"), base_url: "https://api2.cursor.sh", model: "cursor-default", provider_type: "cursor", ..BASE },
        Subscription { id: "opencode-go", name: "OpenCode Go", nickname: Some("OpenCode"), base_url: "https://opencode.ai/zen/go/v1", model: "glm-5.2", vision: false, provider_type: "opencode-go-chat", requires_key: true, ..BASE },
        Subscription { id: "commandcode", name: "Command Code", base_url: "https://api.commandcode.ai", model: "zai-org/GLM-5.2", window: 1_000_000, output: 64_000, vision: false, provider_type: "commandcode", ..BASE },
        Subscription { id: "verda", name: "Verda", nickname: Some("Verda"), base_url: "https://inference.verda.com/v1", model: "deepseek-4-1-flash-1017", window: 1_048_576, output: 65_536, provider_type: "verda", seeds: &VERDA_SEEDS, ..BASE },
        Subscription { id: "agentrouter", name: "AgentRouter", nickname: Some("AgentRouter"), base_url: "https://agentrouter.org/v1", model: "glm-5.3", output: 16_384, vision: false, provider_type: "openai", requires_key: true, seeds: &ROUTER_SEEDS, ..BASE },
    ]
}

const BASE: Subscription = Subscription {
    id: "",
    name: "",
    nickname: None,
    base_url: "",
    model: "",
    window: 200_000,
    output: 32_000,
    vision: true,
    provider_type: "",
    requires_key: false,
    seeds: &[],
};

fn effort(levels: &[&str]) -> Reasoning {
    Reasoning {
        kind: "effort".into(),
        levels: Some(levels.iter().map(|s| s.to_string()).collect()),
        default: Some(json!("high")),
        supported: Some(vec!["effort".into(), "toggle".into()]),
        toggleable: Some(true),
        enabled: Some(true),
        ..Reasoning::default()
    }
}

fn subscription_preset(s: &Subscription) -> Preset {
    let mut preset = Preset {
        id: s.id.into(),
        name: s.name.into(),
        nickname: s.nickname.map(str::to_string),
        base_url: s.base_url.into(),
        model: s.model.into(),
        context_window: s.window,
        max_output_tokens: s.output,
        supports_thinking: true,
        supports_tool_stream: true,
        supports_vision: s.vision,
        provider_type: s.provider_type.into(),
        requires_api_key: s.requires_key,
        ..Preset::default()
    };
    for &(id, alias, input, cached, output) in s.seeds {
        preset.custom_models.push(id.into());
        preset.model_aliases.insert(id.into(), alias.into());
        if input >= 0.0 {
            preset.model_pricing.insert(
                id.into(),
                Pricing { cache_hit_per_mtok: Some(cached), cache_miss_per_mtok: Some(input), output_per_mtok: Some(output), cache_write_per_mtok: None },
            );
        }
        match s.id {
            "claude-code" if !id.starts_with("claude-haiku") => {
                preset.model_reasoning.insert(id.into(), effort(&["low", "medium", "high", "xhigh", "max"]));
            }
            "verda" => {
                preset.model_reasoning.insert(id.into(), effort(&["low", "high", "max"]));
            }
            _ => {}
        }
    }
    if s.id == "agentrouter" {
        let headers = json!({"User-Agent": "opencode/1.17.18", "X-Title": "opencode"});
        preset.custom_headers = headers.as_object().cloned();
    }
    preset
}

/// The engine's catalogue with the subscription rows added where it has none.
pub fn all(mut catalogue: Vec<Preset>) -> Vec<Preset> {
    for s in subscriptions() {
        if !catalogue.iter().any(|p| p.id == s.id) {
            catalogue.push(subscription_preset(&s));
        }
    }
    catalogue
}

/// A shipped row as saved, over its preset. The preset owns the name; the
/// saved wire stays when it is a variant of the preset's or the user's choice.
pub fn merge(preset: &Preset, saved: &Provider) -> Provider {
    let mut out = saved.clone();
    let keeps_wire = matches!(
        (saved.id.as_str(), saved.provider_type.as_deref()),
        ("agentrouter", Some("openai" | "anthropic")) | ("ark", Some("ark" | "ark-messages" | "ark-responses"))
    );
    if !keeps_wire {
        let stored = saved.provider_type.as_deref().unwrap_or("");
        let variant = !stored.is_empty()
            && !preset.provider_type.is_empty()
            && stored.starts_with(&format!("{}-", preset.provider_type));
        out.provider_type = Some(if variant { stored.to_string() } else { preset.provider_type.clone() })
            .filter(|t| !t.is_empty());
    }
    out.is_custom = false;
    out.name = preset.name.clone();
    out.supports_tool_stream = preset.supports_tool_stream || saved.supports_tool_stream;
    out.nickname = saved.nickname.clone().filter(|n| !n.is_empty()).or_else(|| preset.nickname.clone());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_rows_are_added_once() {
        let engine = vec![Preset { id: "codex".into(), name: "Mine".into(), ..Preset::default() }];
        let presets = all(engine);
        assert_eq!(presets.iter().filter(|p| p.id == "codex").count(), 1);
        assert_eq!(presets.iter().find(|p| p.id == "codex").unwrap().name, "Mine");
        let verda = presets.iter().find(|p| p.id == "verda").unwrap().models();
        assert_eq!(verda.len(), 2);
        assert_eq!(verda[1].price_output_per_mtok, Some(10.0));
        let router = presets.iter().find(|p| p.id == "agentrouter").unwrap().models();
        assert_eq!(router[0].price_output_per_mtok, None);
    }

    #[test]
    fn a_saved_wire_choice_survives_the_merge() {
        let preset = Preset { id: "kenari".into(), name: "kenari".into(), provider_type: "kenari".into(), ..Preset::default() };
        let saved = |t: &str| Provider { id: "kenari".into(), provider_type: Some(t.into()), ..Provider::default() };
        assert_eq!(merge(&preset, &saved("kenari-messages")).provider_type.as_deref(), Some("kenari-messages"));
        assert_eq!(merge(&preset, &saved("openai")).provider_type.as_deref(), Some("kenari"));
    }
}
