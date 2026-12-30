//! Providers and models, in the shape the engine stores them
//! (`engine/src/db/models.rs`, `kernel/types/database.ts`).
//!
//! Keys never appear in `Debug` output.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Unknown fields a row carried. Kept so writing a row back loses nothing.
pub type Extra = Map<String, Value>;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub nickname: Option<String>,
    pub description: Option<String>,
    pub base_url: String,
    pub api_key: String,
    pub api_keys: Option<Vec<String>>,
    pub model: String,
    pub context_window: i64,
    pub max_output_tokens: i64,
    pub supports_tool_stream: bool,
    pub enabled: bool,
    pub is_custom: bool,
    pub custom_headers: Option<Map<String, Value>>,
    pub custom_params: Option<Map<String, Value>>,
    pub provider_type: Option<String>,
    pub default_temperature: Option<f64>,
    pub default_max_tokens: Option<i64>,
    pub requires_api_key: bool,
    pub sort_order: i32,
    pub created_at: String,
    pub updated_at: String,
    pub tool_images_in_result: bool,
}

impl fmt::Debug for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Provider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("provider_type", &self.provider_type)
            .field("enabled", &self.enabled)
            .field("keys", &self.key_count())
            .finish()
    }
}

impl Provider {
    /// Nickname when the user set one, else the name.
    pub fn display_name(&self) -> &str {
        match self.nickname.as_deref().map(str::trim) {
            Some(nickname) if !nickname.is_empty() => nickname,
            _ => &self.name,
        }
    }

    /// Distinct non-blank keys across the single field and the pool.
    pub fn key_count(&self) -> usize {
        let mut keys: Vec<&str> = std::iter::once(&self.api_key)
            .chain(self.api_keys.iter().flatten())
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys.len()
    }

    pub fn has_any_key(&self) -> bool {
        self.key_count() > 0
    }

    pub fn is_local(&self) -> bool {
        let url = self.base_url.to_lowercase();
        url.contains("localhost") || url.contains("127.0.0.1")
    }

    /// Why the picker leaves this provider out; `None` when it offers it.
    ///
    /// As today: a provider that needs no key (the subscription ones, which
    /// sign in instead) is offered whether or not anyone has signed in.
    pub fn not_ready(&self) -> Option<NotReady> {
        if !self.enabled {
            Some(NotReady::Disabled)
        } else if self.is_local() || !self.requires_api_key || self.has_any_key() {
            None
        } else {
            Some(NotReady::NoKey)
        }
    }

    /// Switched on, and callable: local, keyless, or holding a key.
    pub fn is_ready(&self) -> bool {
        self.not_ready().is_none()
    }
}

/// Why a pick cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotReady {
    /// The provider was removed, or this engine no longer ships it.
    NoProvider,
    Disabled,
    NoKey,
}

impl NotReady {
    /// The words today's providers page uses.
    pub fn words(self) -> &'static str {
        match self {
            NotReady::NoProvider => "Provider removed",
            NotReady::Disabled => "Disabled",
            NotReady::NoKey => "No key",
        }
    }
}

/// `type` is `effort`, `toggle` or `budget`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reasoning {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    /// A level name, a token count, or on/off (toggle models).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggleable: Option<bool>,
    /// The kinds models.dev says this model has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supported: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Reasoning {
    pub fn is_on(&self) -> bool {
        if self.toggleable == Some(false) {
            return true;
        }
        if let Some(enabled) = self.enabled {
            return enabled;
        }
        if self.kind == "toggle" {
            return self.default != Some(Value::Bool(false));
        }
        true
    }

    pub fn default_text(&self) -> Option<String> {
        match self.default.as_ref()? {
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    /// `providerId::modelKey`.
    pub id: String,
    pub provider_id: String,
    pub model_key: String,
    pub label: Option<String>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub supports_vision: bool,
    pub supports_thinking: bool,
    pub supports_tool_stream: bool,
    pub enabled: bool,
    pub sort_order: i32,
    pub price_cache_hit_per_mtok: Option<f64>,
    pub price_cache_miss_per_mtok: Option<f64>,
    pub price_output_per_mtok: Option<f64>,
    pub price_cache_write_per_mtok: Option<f64>,
    pub price_currency: Option<String>,
    pub reasoning: Option<Reasoning>,
    pub extra_body: Option<Map<String, Value>>,
    pub temperature: Option<f64>,
    pub provider_type: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Model {
    pub fn new(provider_id: &str, model_key: &str) -> Self {
        Self {
            id: format!("{provider_id}::{model_key}"),
            provider_id: provider_id.to_string(),
            model_key: model_key.to_string(),
            enabled: true,
            ..Self::default()
        }
    }

    /// The `providerId:modelKey` string conversations and the picker use.
    pub fn selection(&self) -> String {
        selection(&self.provider_id, &self.model_key)
    }

    pub fn display_label(&self) -> String {
        match self.label.as_deref().map(str::trim) {
            Some(label) if !label.is_empty() => label.to_string(),
            _ => crate::names::model_display_name(&self.model_key),
        }
    }
}

pub fn selection(provider_id: &str, model_key: &str) -> String {
    format!("{provider_id}:{model_key}")
}

/// Splits at the first `:`; model ids may hold more.
pub fn split_selection(selection: &str) -> Option<(&str, &str)> {
    selection
        .split_once(':')
        .filter(|(provider, model)| !provider.is_empty() && !model.is_empty())
}
