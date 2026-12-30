//! The public model list (models.dev): limits, capabilities, prices and
//! reasoning controls, looked up by model id (`services/providers/models-dev.ts`).
//!
//! The window does not fetch it: the engine command `models_dev_catalog`
//! returns the site's `api.json`.

use std::sync::{Arc, Mutex};

use aurora_host::Host;
use aurora_models::Reasoning;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub model_key: String,
    pub name: String,
    pub provider_id: String,
    pub provider_name: String,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub vision: bool,
    pub thinking: bool,
    pub tools: bool,
    pub price_in: Option<f64>,
    pub price_cache_read: Option<f64>,
    pub price_out: Option<f64>,
    pub price_cache_write: Option<f64>,
    pub reasoning: Option<Reasoning>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawOption {
    #[serde(rename = "type")]
    kind: String,
    values: Vec<Value>,
    min: Option<i64>,
    max: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Modalities {
    input: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Limit {
    context: Option<i64>,
    output: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cost {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawModel {
    id: Option<String>,
    name: Option<String>,
    reasoning: bool,
    reasoning_options: Vec<RawOption>,
    tool_call: bool,
    modalities: Modalities,
    limit: Limit,
    cost: Cost,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawProvider {
    id: Option<String>,
    name: Option<String>,
    models: serde_json::Map<String, Value>,
}

fn reasoning_of(m: &RawModel) -> Option<Reasoning> {
    if !m.reasoning {
        return None;
    }
    let find = |kind: &str| m.reasoning_options.iter().find(|o| o.kind == kind);
    let levels: Vec<String> = find("effort")
        .map(|o| {
            o.values
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let budget = find("budget_tokens");
    let mut supported = Vec::new();
    if !levels.is_empty() {
        supported.push("effort".to_string());
    }
    if budget.is_some() {
        supported.push("budget".to_string());
    }
    if find("toggle").is_some() {
        supported.push("toggle".to_string());
    }
    let toggleable = supported.iter().any(|s| s == "toggle");
    if !levels.is_empty() {
        let default = levels
            .iter()
            .find(|l| *l == "medium")
            .or_else(|| levels.last())
            .cloned();
        return Some(Reasoning {
            kind: "effort".into(),
            levels: Some(levels),
            default: default.map(Value::from),
            supported: Some(supported),
            toggleable: Some(toggleable),
            ..Reasoning::default()
        });
    }
    if let Some(budget) = budget {
        let default = match budget.max {
            Some(max) => max.min(16000),
            None => budget.min.unwrap_or(8192),
        };
        return Some(Reasoning {
            kind: "budget".into(),
            min: budget.min,
            max: budget.max,
            default: Some(json!(default)),
            supported: Some(supported),
            toggleable: Some(toggleable),
            ..Reasoning::default()
        });
    }
    if supported.is_empty() {
        supported.push("toggle".into());
    }
    Some(Reasoning {
        kind: "toggle".into(),
        default: Some(Value::Bool(true)),
        supported: Some(supported),
        toggleable: Some(true),
        ..Reasoning::default()
    })
}

/// A rate of zero means "not published", never free.
fn rate(value: Option<f64>) -> Option<f64> {
    value.filter(|v| *v > 0.0)
}

/// `api.json` as a flat list. A provider or model that does not parse is left out.
pub fn normalize(catalog: &Value) -> Vec<Entry> {
    let mut out = Vec::new();
    for provider in catalog.as_object().into_iter().flatten().map(|(_, v)| v) {
        let Ok(provider) = RawProvider::deserialize(provider) else {
            continue;
        };
        let provider_id = provider.id.unwrap_or_default();
        let provider_name = provider.name.unwrap_or_else(|| provider_id.clone());
        for model in provider.models.values() {
            let Ok(m) = RawModel::deserialize(model) else {
                continue;
            };
            let Some(key) = m.id.clone().filter(|k| !k.is_empty()) else {
                continue;
            };
            out.push(Entry {
                name: m.name.clone().unwrap_or_else(|| key.clone()),
                model_key: key,
                provider_id: provider_id.clone(),
                provider_name: provider_name.clone(),
                context_window: m.limit.context,
                max_output_tokens: m.limit.output,
                vision: m.modalities.input.iter().any(|i| i == "image"),
                thinking: m.reasoning,
                tools: m.tool_call,
                price_in: rate(m.cost.input),
                price_cache_read: rate(m.cost.cache_read),
                price_out: rate(m.cost.output),
                price_cache_write: rate(m.cost.cache_write),
                reasoning: reasoning_of(&m),
            });
        }
    }
    out
}

/// An output cap at or above the window is impossible.
fn coherent(e: &Entry) -> bool {
    match (e.context_window, e.max_output_tokens) {
        (Some(context), Some(output)) => output > 0 && context > 0 && output < context,
        _ => true,
    }
}

/// The value most entries agree on; the smaller one on a tie.
fn consensus(values: impl Iterator<Item = i64>) -> Option<i64> {
    let mut tally = std::collections::BTreeMap::new();
    for v in values {
        *tally.entry(v).or_insert(0) += 1;
    }
    tally
        .into_iter()
        .fold(
            None,
            |best: Option<(i64, i32)>, (value, count)| match best {
                Some((_, top)) if count <= top => best,
                _ => Some((value, count)),
            },
        )
        .map(|(value, _)| value)
}

/// The entry for a model id, preferring the hinted provider's, with limits all
/// listings agree on.
pub fn lookup(entries: &[Entry], model_key: &str, provider_hint: Option<&str>) -> Option<Entry> {
    let key = model_key.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }
    let matches: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.model_key.to_lowercase() == key)
        .collect();
    let hint = provider_hint
        .map(str::to_lowercase)
        .filter(|h| !h.is_empty());
    let chosen = hint
        .and_then(|h| {
            matches
                .iter()
                .find(|e| e.provider_id.to_lowercase().contains(&h))
                .copied()
        })
        .or_else(|| matches.first().copied())?;
    let mut out = chosen.clone();
    let usable = || matches.iter().filter(|e| coherent(e));
    if usable().next().is_some() {
        out.context_window = consensus(usable().filter_map(|e| e.context_window));
        out.max_output_tokens = consensus(usable().filter_map(|e| e.max_output_tokens));
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriceFrom {
    Provider,
    Maker,
    Agreed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub provider_name: String,
    pub model_key: String,
    pub from: PriceFrom,
}

impl Price {
    pub fn source_line(&self) -> String {
        match self.from {
            PriceFrom::Agreed => "The rate most listings on models.dev agree on".into(),
            _ => format!("From {} on models.dev", self.provider_name),
        }
    }
}

fn compact(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn without_tier(name: &str) -> &str {
    ["-minimal", "-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .find_map(|s| {
            let cut = name.len().checked_sub(s.len())?;
            name.get(cut..)?
                .eq_ignore_ascii_case(s)
                .then(|| &name[..cut])
        })
        .unwrap_or(name)
}

/// `glm-5-2` of `maya--ep-glm-5-2-server.us-west.modal.direct`.
fn modal_name(key: &str) -> Option<&str> {
    let (_, rest) = key.split_once("--ep-")?;
    let label = rest.strip_suffix(".modal.direct")?.split('.').next()?;
    Some(label.strip_suffix("-server").unwrap_or(label))
}

/// The compact names a model id may be listed under, best first.
pub fn name_candidates(model_key: &str, label: Option<&str>) -> Vec<String> {
    let raw = model_key.trim();
    let tail = raw.rsplit('/').next().unwrap_or(raw);
    let modal = modal_name(raw);
    let spellings = [Some(raw), Some(tail), modal];
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let c = compact(s);
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    };
    spellings.iter().flatten().for_each(|s| add(s));
    spellings
        .iter()
        .flatten()
        .for_each(|s| add(without_tier(s)));
    if let Some(label) = label {
        let trimmed = label.trim_end();
        add(match trimmed.strip_suffix(')').and_then(|t| t.rfind('(')) {
            Some(at) => &trimmed[..at],
            None => trimmed,
        });
    }
    out
}

fn makers(compact_name: &str) -> &'static [&'static str] {
    const RULES: [(&[&str], &[&str]); 11] = [
        (&["glm"], &["zai", "zhipuai"]),
        (
            &["gpt", "o1", "o2", "o3", "o4", "o5", "codex", "chatgpt"],
            &["openai"],
        ),
        (&["claude"], &["anthropic"]),
        (&["gemini", "gemma"], &["google"]),
        (&["deepseek"], &["deepseek"]),
        (&["kimi"], &["moonshotai"]),
        (&["minimax"], &["minimax"]),
        (&["grok"], &["xai"]),
        (&["qwen", "qwq"], &["alibaba"]),
        (
            &["mistral", "devstral", "codestral", "magistral"],
            &["mistral"],
        ),
        (&["llama"], &["meta"]),
    ];
    RULES
        .iter()
        .find(|(prefixes, _)| prefixes.iter().any(|p| compact_name.starts_with(p)))
        .map_or(&[], |(_, makers)| makers)
}

/// The models.dev provider an Aurora provider is billed by.
fn billing_provider(id: &str) -> Option<&'static str> {
    Some(match id {
        "fireworks" => "fireworks-ai",
        "deepseek" => "deepseek",
        "openai" | "openai-api" => "openai",
        "anthropic" => "anthropic",
        "minimax" => "minimax",
        "commandcode" => "commandcode",
        "verda" => "verda",
        "modal" => "modal",
        "openrouter" => "openrouter",
        "groq" => "groq",
        "together" => "togetherai",
        _ => return None,
    })
}

/// The published price: the provider's own when it bills per token, else the
/// maker's, else the one most listings share.
pub fn price(
    entries: &[Entry],
    model_key: &str,
    label: Option<&str>,
    provider_id: Option<&str>,
) -> Option<Price> {
    let tail = |key: &str| compact(key.rsplit('/').next().unwrap_or(key));
    let matches = name_candidates(model_key, label)
        .into_iter()
        .find_map(|name| {
            let found: Vec<&Entry> = entries
                .iter()
                .filter(|e| {
                    e.price_in.is_some() && e.price_out.is_some() && tail(&e.model_key) == name
                })
                .collect();
            (!found.is_empty()).then_some(found)
        })?;
    let pick = |e: &Entry, from| {
        Some(Price {
            input: e.price_in?,
            output: e.price_out?,
            cache_read: e.price_cache_read,
            cache_write: e.price_cache_write,
            provider_name: e.provider_name.clone(),
            model_key: e.model_key.clone(),
            from,
        })
    };
    let billing = provider_id.and_then(|id| billing_provider(&id.to_lowercase()));
    if let Some(own) = billing.and_then(|b| matches.iter().find(|e| e.provider_id == b)) {
        return pick(own, PriceFrom::Provider);
    }
    for maker in makers(&tail(&matches[0].model_key)) {
        if let Some(hit) = matches.iter().find(|e| e.provider_id == *maker) {
            return pick(hit, PriceFrom::Maker);
        }
    }
    // The pair most listings agree on; the cheaper input on a tie.
    let pair = |e: &Entry| (e.price_in.unwrap_or(0.0), e.price_out.unwrap_or(0.0));
    let best = matches.iter().copied().max_by(|a, b| {
        let count = |x: &Entry| matches.iter().filter(|e| pair(e) == pair(x)).count();
        count(a)
            .cmp(&count(b))
            .then(pair(b).0.total_cmp(&pair(a).0))
    })?;
    let with_cache = matches
        .iter()
        .find(|e| pair(e) == pair(best) && e.price_cache_read.is_some())
        .copied()
        .unwrap_or(best);
    pick(with_cache, PriceFrom::Agreed)
}

/// The catalogue, read once per run (`force` reads again).
#[derive(Default)]
pub struct Catalog {
    entries: Mutex<Option<Arc<Vec<Entry>>>>,
}

impl Catalog {
    fn cached(&self) -> Option<Arc<Vec<Entry>>> {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub async fn entries(&self, host: &dyn Host, force: bool) -> Result<Arc<Vec<Entry>>, String> {
        let cached = self.cached();
        if let (Some(cached), false) = (&cached, force) {
            return Ok(cached.clone());
        }
        match host
            .call("models_dev_catalog", json!({ "force": force }))
            .await
        {
            Ok(value) => {
                let entries = Arc::new(normalize(&value));
                *self.entries.lock().unwrap_or_else(|p| p.into_inner()) = Some(entries.clone());
                Ok(entries)
            }
            // What was read before still answers.
            Err(error) => cached.ok_or(error),
        }
    }
}

#[cfg(test)]
#[path = "models_dev_tests.rs"]
mod tests;
