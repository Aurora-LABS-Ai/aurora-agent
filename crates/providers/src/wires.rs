//! The request formats ("wires"): which one a provider or model row uses and
//! which choices the screens offer (`ProvidersSettings.tsx`, `opencode.ts`,
//! `tool-image-placement.ts`).

use aurora_models::{Model, Provider};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Chat,
    Responses,
    Messages,
    /// Codex, Cursor, Antigravity: their own shape.
    Native,
}

impl Format {
    pub fn key(self) -> &'static str {
        match self {
            Format::Chat => "chat",
            Format::Responses => "responses",
            Format::Messages => "messages",
            Format::Native => "native",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Chat => "Chat",
            Format::Responses => "Responses",
            Format::Messages => "Messages",
            Format::Native => "Native",
        }
    }
}

/// The editor's three-way view of a provider type.
pub fn format_of(provider_type: Option<&str>) -> Format {
    match provider_type.unwrap_or("").to_lowercase().as_str() {
        "anthropic"
        | "anthropic-api"
        | "claude-code"
        | "minimax"
        | "kenari-messages"
        | "opencode-go-messages"
        | "modal-messages"
        | "deepseek-messages" => Format::Messages,
        "openai-responses" | "openai-api" | "kenari-responses" | "opencode-go" | "codex"
        | "modal-responses" | "deepseek-responses" => Format::Responses,
        _ => Format::Chat,
    }
}

/// A gateway keeps its own dialect when only the format changes.
pub fn type_for_format(provider_type: Option<&str>, format: Format) -> String {
    let owner = provider_type.unwrap_or("custom").to_lowercase();
    let family = |chat: &str, responses: &str, messages: &str| match format {
        Format::Responses => responses.to_string(),
        Format::Messages => messages.to_string(),
        _ => chat.to_string(),
    };
    if owner.starts_with("kenari") {
        family("kenari", "kenari-responses", "kenari-messages")
    } else if owner.starts_with("modal") {
        family("modal", "modal-responses", "modal-messages")
    } else if owner.starts_with("opencode-go") {
        family("opencode-go-chat", "opencode-go", "opencode-go-messages")
    } else {
        match format {
            Format::Responses => "openai-responses".into(),
            Format::Messages => "anthropic".into(),
            _ if format_of(Some(&owner)) == Format::Chat => owner,
            _ => "openai".into(),
        }
    }
}

/// Providers with exactly one format, where a per-model choice only breaks.
pub fn has_pinned_wire(provider_type: Option<&str>) -> bool {
    matches!(
        provider_type.unwrap_or("").to_lowercase().as_str(),
        "anthropic-api"
            | "openai-api"
            | "antigravity"
            | "codex"
            | "claude-code"
            | "cursor"
            | "verda"
            | "minimax"
            | "deepseek"
            | "deepseek-messages"
            | "deepseek-responses"
    )
}

pub fn is_opencode(provider: &Provider) -> bool {
    provider.id == "opencode-go"
}

/// The format an OpenCode Go model defaults to; each id answers on one only.
pub fn default_opencode_wire(model_key: &str) -> &'static str {
    let id = model_key.trim().to_lowercase();
    let id = id.strip_suffix("-free").unwrap_or(&id);
    match id {
        "grok-4.5" | "gpt-5.6-luna" | "muse-spark-1.2-contributor" => "opencode-go",
        "minimax-m3" | "minimax-m2.7" | "minimax-m2.5" | "qwen3.8-max" | "qwen3.7-max"
        | "qwen3.7-plus" | "qwen3.6-plus" => "opencode-go-messages",
        _ if id.starts_with("qwen") || id.starts_with("minimax") => "opencode-go-messages",
        _ if ["gpt", "grok", "muse"].iter().any(|p| id.starts_with(p)) => "opencode-go",
        _ => "opencode-go-chat",
    }
}

/// The format a model row will actually use.
pub fn opencode_wire(model: &Model) -> &str {
    match model.provider_type.as_deref() {
        Some(chosen @ ("opencode-go" | "opencode-go-chat" | "opencode-go-messages")) => chosen,
        _ => default_opencode_wire(&model.model_key),
    }
}

/// The format of a row on the wire, for the gateway section of the editor.
pub fn model_format(provider: &Provider, model: &Model) -> Format {
    let kind = if is_opencode(provider) {
        opencode_wire(model).to_string()
    } else {
        model
            .provider_type
            .clone()
            .or_else(|| provider.provider_type.clone())
            .unwrap_or_default()
    };
    match kind.to_lowercase().as_str() {
        "codex" | "cursor" | "antigravity" => Format::Native,
        "codex-responses" => Format::Native,
        other => format_of(Some(other)),
    }
}

/// How a tool-result image is delivered; only Chat and Responses offer the choice.
fn image_wire(provider_type: &str) -> Format {
    match provider_type.trim() {
        "anthropic"
        | "anthropic-api"
        | "minimax"
        | "kenari-messages"
        | "opencode-go-messages"
        | "modal-messages"
        | "ark-messages"
        | "meta-messages"
        | "deepseek-messages" => Format::Messages,
        "openai-responses" | "openai_responses" | "openai-api" | "kenari-responses"
        | "opencode-go" | "modal-responses" | "ark-responses" | "meta-responses"
        | "deepseek-responses" => Format::Responses,
        "codex" | "claude-code" | "cursor" | "commandcode" | "command-code" | "antigravity" => {
            Format::Native
        }
        _ => Format::Chat,
    }
}

/// Whether "Images inside tool results" means anything for this provider.
pub fn offers_tool_images(provider: &Provider, models: &[Model]) -> bool {
    let row = provider.provider_type.as_deref().unwrap_or("");
    models.iter().filter(|m| m.supports_vision).any(|m| {
        let kind = if row.starts_with("opencode-go") {
            opencode_wire(m)
        } else {
            m.provider_type.as_deref().unwrap_or(row)
        };
        matches!(image_wire(kind), Format::Chat | Format::Responses)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_keeps_the_gateways_dialect() {
        assert_eq!(
            type_for_format(Some("kenari"), Format::Messages),
            "kenari-messages"
        );
        assert_eq!(
            type_for_format(Some("modal-responses"), Format::Chat),
            "modal"
        );
        assert_eq!(
            type_for_format(Some("opencode-go-chat"), Format::Responses),
            "opencode-go"
        );
        assert_eq!(
            type_for_format(Some("fireworks"), Format::Chat),
            "fireworks"
        );
        assert_eq!(type_for_format(Some("anthropic"), Format::Chat), "openai");
        assert_eq!(type_for_format(None, Format::Messages), "anthropic");
    }

    #[test]
    fn opencode_models_pick_their_own() {
        assert_eq!(
            default_opencode_wire("qwen3.5-plus"),
            "opencode-go-messages"
        );
        assert_eq!(default_opencode_wire("GPT-5.6-Luna"), "opencode-go");
        assert_eq!(default_opencode_wire("kimi-k2.5-free"), "opencode-go-chat");
        let mut model = Model::new("opencode-go", "glm-5.3");
        assert_eq!(opencode_wire(&model), "opencode-go-chat");
        model.provider_type = Some("opencode-go".into());
        assert_eq!(opencode_wire(&model), "opencode-go");
    }

    #[test]
    fn the_image_switch_needs_a_vision_model_on_chat_or_responses() {
        let provider = |t: &str| Provider {
            provider_type: Some(t.into()),
            ..Provider::default()
        };
        let mut model = Model::new("p", "m");
        assert!(!offers_tool_images(
            &provider("openai"),
            std::slice::from_ref(&model)
        ));
        model.supports_vision = true;
        assert!(offers_tool_images(
            &provider("openai"),
            std::slice::from_ref(&model)
        ));
        assert!(!offers_tool_images(
            &provider("anthropic"),
            std::slice::from_ref(&model)
        ));
        model.provider_type = Some("openai-responses".into());
        assert!(offers_tool_images(&provider("anthropic"), &[model]));
    }
}
