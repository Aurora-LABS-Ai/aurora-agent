//! Picture-making providers, stored whole in the `imageProviders` setting
//! (`services/providers/image-providers.ts`).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use crate::rows;

use crate::types::Extra;

pub const IMAGE_ID_PREFIX: &str = "img-";
pub const CODEX_DEFAULT_CARRIER_MODEL: &str = "gpt-5.6-terra";
pub const FORMATS: [&str; 6] =
    ["openai-images", "a6api", "minimax-native", "qwen-dashscope", "codex-responses", "openai-api"];
const CODEX_URL: &str = "https://chatgpt.com/backend-api/codex/responses";
const OPENAI_BASE: &str = "https://api.openai.com/v1";

pub fn format_label(format: &str) -> &str {
    match format {
        "openai-images" => "OpenAI images",
        "a6api" => "a6api",
        "minimax-native" => "MiniMax native",
        "qwen-dashscope" => "Qwen (DashScope)",
        "codex-responses" => "ChatGPT (Codex)",
        "openai-api" => "OpenAI",
        other => other,
    }
}

/// Codex and OpenAI borrow a sign-in or key from the language provider.
pub fn format_uses_key(format: &str) -> bool {
    format != "codex-responses" && format != "openai-api"
}

/// `(generation, edit)`.
pub fn default_paths(format: &str) -> (String, String) {
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    match format {
        "minimax-native" => pair("/v1/image_generation", "/v1/image_generation"),
        "qwen-dashscope" => pair(
            "/api/v1/services/aigc/multimodal-generation/generation",
            "/api/v1/services/aigc/multimodal-generation/generation",
        ),
        "codex-responses" => pair(CODEX_URL, CODEX_URL),
        "openai-api" => (
            format!("{OPENAI_BASE}/images/generations"),
            format!("{OPENAI_BASE}/images/edits"),
        ),
        _ => pair("/images/generations", "/images/edits"),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageModel {
    pub id: String,
    pub provider_id: String,
    pub model_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub can_edit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sizes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_per_image: Option<f64>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub api_format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_path: Option<String>,
    /// `Some("")` means "cannot edit"; `None` means the format's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carrier_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture_defaults: Option<Value>,
    pub enabled: bool,
    pub models: Vec<ImageModel>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub built_in: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl fmt::Debug for ImageProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageProvider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("api_format", &self.api_format)
            .field("enabled", &self.enabled)
            .finish()
    }
}

fn join_url(base: &str, path: &str) -> String {
    let left = base.trim().trim_end_matches('/');
    let right = path.trim().trim_start_matches('/');
    if right.is_empty() {
        left.to_string()
    } else {
        format!("{left}/{right}")
    }
}

impl ImageProvider {
    pub fn generation_url(&self) -> String {
        let default = default_paths(&self.api_format).0;
        if !format_uses_key(&self.api_format) {
            return default;
        }
        let path = self.generation_path.as_deref().map(str::trim).filter(|p| !p.is_empty());
        join_url(&self.base_url, path.unwrap_or(&default))
    }

    pub fn edit_url(&self) -> Option<String> {
        let default = default_paths(&self.api_format).1;
        if !format_uses_key(&self.api_format) {
            return Some(default);
        }
        let configured = self.edit_path.as_deref().map(str::trim);
        if configured == Some("") {
            return None;
        }
        Some(join_url(&self.base_url, configured.unwrap_or(&default)))
    }

    pub fn can_edit_with(&self, model: &ImageModel) -> bool {
        model.can_edit && self.edit_url().is_some()
    }

    /// Switched on and, for key formats, addressed and holding a key.
    pub fn is_ready(&self) -> bool {
        self.enabled
            && (!format_uses_key(&self.api_format)
                || (!self.base_url.trim().is_empty()
                    && self.api_key.as_deref().is_some_and(|k| !k.trim().is_empty())))
    }
}

pub fn is_image_selection(selection: &str) -> bool {
    selection.starts_with(IMAGE_ID_PREFIX)
}

const SIZES_OPENAI: [&str; 3] = ["1024x1024", "1536x1024", "1024x1536"];
const SIZES_CODEX: [&str; 3] = ["1024x1024", "1024x1536", "1536x1024"];
const SIZES_QWEN: [&str; 7] =
    ["1328x1328", "1024x1024", "1664x928", "1472x1104", "1104x1472", "928x1664", "2048x2048"];
const SIZES_MINIMAX: [&str; 8] =
    ["1024x1024", "1280x720", "1152x864", "1248x832", "832x1248", "864x1152", "720x1280", "1344x576"];

fn model(provider: &str, key: &str, label: Option<&str>, sizes: &[&str], default: &str) -> ImageModel {
    ImageModel {
        id: format!("{provider}:{key}"),
        provider_id: provider.into(),
        model_key: key.into(),
        label: label.map(str::to_string),
        can_edit: true,
        sizes: Some(sizes.iter().map(|s| s.to_string()).collect()),
        default_size: Some(default.into()),
        ..ImageModel::default()
    }
}

fn preset(id: &str, name: &str, base: &str, format: &str, models: Vec<ImageModel>) -> ImageProvider {
    ImageProvider {
        id: id.into(),
        name: name.into(),
        base_url: base.into(),
        api_format: format.into(),
        enabled: true,
        built_in: true,
        models,
        ..ImageProvider::default()
    }
}

fn built_ins() -> Vec<ImageProvider> {
    let mut openai = preset(
        "img-openai",
        "OpenAI",
        OPENAI_BASE,
        "openai-api",
        [
            ("gpt-image-2.6-flare", "GPT Image 2.6 Flare"),
            ("gpt-image-2.6-sunburst", "GPT Image 2.6 Sunburst"),
            ("gpt-image-2.5-flare", "GPT Image 2.5 Flare"),
            ("gpt-image-2.5-sunburst", "GPT Image 2.5 Sunburst"),
            ("gpt-image-2", "GPT Image 2"),
            ("gpt-image-1.5", "GPT Image 1.5"),
            ("gpt-image-1-mini", "GPT Image 1 Mini"),
        ]
        .into_iter()
        .map(|(k, l)| model("img-openai", k, Some(l), &SIZES_OPENAI, "1024x1024"))
        .collect(),
    );
    openai.picture_defaults = Some(json!({"quality": "medium"}));
    vec![
        preset("img-a6api", "a6api", "https://api.a6api.com/v1", "a6api", vec![]),
        preset(
            "img-minimax",
            "MiniMax",
            "https://api.minimax.io",
            "minimax-native",
            vec![model("img-minimax", "image-01", None, &SIZES_MINIMAX, "1024x1024")],
        ),
        preset(
            "img-qwen",
            "Qwen",
            "https://dashscope-intl.aliyuncs.com",
            "qwen-dashscope",
            [("qwen-image-3.0-pro", "Qwen Image 3.0 Pro"), ("qwen-image-3.0", "Qwen Image 3.0")]
                .into_iter()
                .map(|(k, l)| model("img-qwen", k, Some(l), &SIZES_QWEN, "1328x1328"))
                .collect(),
        ),
        preset(
            "img-codex",
            "ChatGPT",
            "",
            "codex-responses",
            [("gpt-image-2.5", "GPT Image 2.5"), ("gpt-image-2", "GPT Image 2"), ("gpt-image-1.5", "GPT Image 1.5")]
                .into_iter()
                .map(|(k, l)| model("img-codex", k, Some(l), &SIZES_CODEX, "1024x1024"))
                .collect(),
        ),
        openai,
    ]
}

/// One line for each stored row [`normalize`] has to drop.
pub fn unreadable(stored: &Value) -> Vec<String> {
    stored
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| rows::read_row::<ImageProvider>(entry.clone()).err())
        .map(|bad| format!("A saved picture provider could not be read and is left out: {}.", bad.why))
        .collect()
}

/// The stored value made whole: bad rows dropped, unknown formats read as
/// OpenAI images, built-in rows present (a6api first).
pub fn normalize(stored: &Value) -> Vec<ImageProvider> {
    let mut rows: Vec<ImageProvider> = stored
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let mut object = rows::without_nulls(entry.clone()).as_object()?.clone();
                    // Absent means on.
                    object.entry("enabled").or_insert(Value::Bool(true));
                    let mut row: ImageProvider = serde_json::from_value(Value::Object(object)).ok()?;
                    if row.id.trim().is_empty() || row.name.trim().is_empty() {
                        return None;
                    }
                    if !FORMATS.contains(&row.api_format.as_str()) {
                        row.api_format = "openai-images".into();
                    }
                    row.models.retain(|m| !m.model_key.trim().is_empty());
                    for m in &mut row.models {
                        if m.id.is_empty() {
                            m.id = format!("{}:{}", row.id, m.model_key);
                        }
                        m.provider_id = row.id.clone();
                    }
                    Some(row)
                })
                .collect()
        })
        .unwrap_or_default();
    for built in built_ins() {
        match rows.iter_mut().find(|r| r.id == built.id) {
            Some(row) => row.built_in = true,
            None if built.id == "img-a6api" => rows.insert(0, built),
            None => rows.push(built),
        }
    }
    rows
}

/// Adds the shipped third-party rows once; a deleted one stays deleted.
/// Returns whether anything changed.
pub fn seed(rows: &mut Vec<ImageProvider>, seeded: &mut Vec<String>) -> bool {
    const APIKL: &str = "img-apikl";
    if seeded.iter().any(|id| id == APIKL) {
        return false;
    }
    seeded.push(APIKL.into());
    if rows.iter().any(|r| r.id == APIKL) {
        return true;
    }
    let mut apikl = preset(
        APIKL,
        "apikl",
        "https://api.apikl.ai/v1",
        "openai-images",
        vec![model(APIKL, "gpt-image-2-pro", None, &["1024x1024"], "1024x1024")],
    );
    apikl.built_in = false;
    apikl.request_format = Some("url".into());
    rows.push(apikl);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_ins_are_there_once_and_a_deleted_seed_stays_deleted() {
        let mut rows = normalize(&Value::Null);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].id, "img-a6api");
        let mut seeded = Vec::new();
        assert!(seed(&mut rows, &mut seeded));
        assert_eq!(rows.len(), 6);
        rows.retain(|r| r.id != "img-apikl");
        assert!(!seed(&mut rows, &mut seeded));
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn urls_and_readiness() {
        let mut p = ImageProvider {
            base_url: "https://x.test/v1/".into(),
            api_format: "openai-images".into(),
            enabled: true,
            ..ImageProvider::default()
        };
        assert_eq!(p.generation_url(), "https://x.test/v1/images/generations");
        assert_eq!(p.edit_url().as_deref(), Some("https://x.test/v1/images/edits"));
        p.edit_path = Some("".into());
        assert_eq!(p.edit_url(), None);
        assert!(!p.is_ready());
        p.api_key = Some("k".into());
        assert!(p.is_ready());
        p.api_format = "codex-responses".into();
        assert!(p.is_ready());
    }
}
