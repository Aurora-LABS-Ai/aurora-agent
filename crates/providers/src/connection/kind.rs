//! Which fields a provider's Connection tab has, the choices they offer and
//! what a choice writes (`ProvidersSettings.tsx` and `services/providers/`).
//! Plain Rust: nothing here draws.

use aurora_models::{Model, Provider};
use serde_json::Value;

use crate::wires::format_of;

const CACHE_TTL_PARAM: &str = "prompt_cache_ttl";

fn type_of(provider: &Provider) -> String {
    provider
        .provider_type
        .clone()
        .unwrap_or_default()
        .to_lowercase()
}

fn is_anthropic_api(p: &Provider) -> bool {
    p.provider_type.as_deref() == Some("anthropic-api")
}

fn is_openai_api(p: &Provider) -> bool {
    p.provider_type.as_deref() == Some("openai-api")
}

fn is_minimax(p: &Provider) -> bool {
    p.id == "minimax" || type_of(p) == "minimax"
}

fn is_kenari(p: &Provider) -> bool {
    p.id == "kenari" || type_of(p).starts_with("kenari")
}

fn is_ark(p: &Provider) -> bool {
    p.id == "ark" || type_of(p).starts_with("ark")
}

fn is_deepseek(p: &Provider) -> bool {
    p.id == "deepseek"
        || matches!(
            type_of(p).as_str(),
            "deepseek" | "deepseek-messages" | "deepseek-responses"
        )
}

/// Sign-ins and accounts that have no address or key to edit.
pub fn has_fields(provider: &Provider) -> bool {
    !matches!(
        provider.id.as_str(),
        "codex" | "claude-code" | "antigravity" | "cursor" | "modal" | "verda"
    )
}

/// The user's own line about a provider is on this tab only where no account
/// card takes its place.
pub fn has_about(provider: &Provider) -> bool {
    has_fields(provider)
        && !(matches!(provider.id.as_str(), "opencode-go" | "commandcode")
            || is_kenari(provider)
            || is_ark(provider)
            || is_minimax(provider)
            || is_deepseek(provider)
            || is_anthropic_api(provider))
}

/// The vendor fixes this address, so it waits folded under the key.
pub fn endpoint_is_folded(provider: &Provider) -> bool {
    is_minimax(provider) || is_anthropic_api(provider) || is_openai_api(provider)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    /// The address this choice also writes: its formats live on other paths.
    pub base_url: Option<&'static str>,
}

const fn choice(value: &'static str, label: &'static str, detail: &'static str) -> Choice {
    Choice {
        value,
        label,
        detail,
        base_url: None,
    }
}

const fn at(
    value: &'static str,
    label: &'static str,
    base_url: &'static str,
    detail: &'static str,
) -> Choice {
    Choice {
        value,
        label,
        detail,
        base_url: Some(base_url),
    }
}

const KENARI: [Choice; 3] = [
    choice("kenari", "Chat", "Recommended. Works with every kenari model."),
    choice("kenari-messages", "Messages", "Anthropic's format. Best for Claude models."),
    choice("kenari-responses", "Responses", "Made for Codex. Not every model works; test first."),
];

const ARK_V1: &str = "https://ark.cn-beijing.volces.com/api/coding/v1";
const ARK_V3: &str = "https://ark.cn-beijing.volces.com/api/coding/v3";

const ARK: [Choice; 3] = [
    at("ark-messages", "Messages", ARK_V1, "Recommended. Keeps the model's thinking between tools."),
    at("ark", "Chat completions", ARK_V3, "Loses the model's thinking between tools."),
    at("ark-responses", "Responses", ARK_V3, "Gives only a summary of the thinking, and no cache."),
];

const DEEPSEEK: [Choice; 3] = [
    at("deepseek", "Chat", "https://api.deepseek.com/v1", "DeepSeek's own format, the strictest with tools."),
    at("deepseek-messages", "Messages", "https://api.deepseek.com/anthropic/v1", "Anthropic's format. Keeps the thinking between tools."),
    at("deepseek-responses", "Responses", "https://api.deepseek.com/v1", "OpenAI's format."),
];

const AGENT_ROUTER: [Choice; 2] = [
    choice("openai", "Chat", "Recommended. Long chats stay cached, so they cost less."),
    choice("anthropic", "Messages", "Often without a cache, so long chats can cost more."),
];

const CUSTOM: [Choice; 3] = [
    choice("openai", "OpenAI compatible", ""),
    choice("openai-responses", "OpenAI Responses", ""),
    choice("anthropic", "Anthropic compatible", ""),
];

const ANTHROPIC_CACHE: [Choice; 2] = [
    choice("5m", "5 minutes", "Saving costs 1.25×. A longer break pays for it again."),
    choice("1h", "1 hour", "Saving costs 2×. Better if you take breaks."),
];

const OPENAI_CACHE: [Choice; 2] = [
    choice("30m", "30 minutes", "Saving costs 1.25×. A longer break pays for it again."),
    choice("12h", "12 hours", "Saving costs 2.5×. For GPT-5.6 and newer."),
];

/// A built-in provider's own "API format" picker, where it has one.
pub fn api_formats(provider: &Provider) -> Option<(&'static [Choice], &'static str)> {
    let kind = type_of(provider);
    let pick = |list: &'static [Choice], fallback: &'static str| {
        let chosen = list
            .iter()
            .find(|c| c.value == kind)
            .map_or(fallback, |c| c.value);
        Some((list, chosen))
    };
    if is_kenari(provider) {
        pick(&KENARI, "kenari")
    } else if is_ark(provider) {
        pick(&ARK, "ark-messages")
    } else if is_deepseek(provider) {
        pick(&DEEPSEEK, "deepseek")
    } else if provider.id == "agentrouter" {
        pick(&AGENT_ROUTER, "openai")
    } else {
        None
    }
}

pub fn set_api_format(provider: &mut Provider, value: &str) {
    let Some((list, _)) = api_formats(provider) else {
        return;
    };
    if let Some(found) = list.iter().find(|c| c.value == value) {
        provider.provider_type = Some(found.value.into());
        if let Some(url) = found.base_url {
            provider.base_url = url.into();
        }
    }
}

/// A custom provider's "API type".
pub fn custom_types(provider: &Provider) -> (&'static [Choice], &'static str) {
    let kind = type_of(provider);
    let chosen = CUSTOM
        .iter()
        .find(|c| c.value == kind)
        .map_or("openai", |c| c.value);
    (&CUSTOM, chosen)
}

/// The "Prompt cache" picker, on Anthropic and OpenAI.
pub fn cache_lengths(
    provider: &Provider,
) -> Option<(&'static [Choice], &'static str, &'static str)> {
    let stored = provider
        .custom_params
        .as_ref()
        .and_then(|p| p.get(CACHE_TTL_PARAM))
        .and_then(Value::as_str);
    if is_anthropic_api(provider) {
        let chosen = if stored == Some("1h") { "1h" } else { "5m" };
        Some((
            &ANTHROPIC_CACHE,
            chosen,
            "How long Anthropic keeps the prompt cache",
        ))
    } else if is_openai_api(provider) {
        let chosen = if stored == Some("12h") { "12h" } else { "30m" };
        Some((
            &OPENAI_CACHE,
            chosen,
            "How long OpenAI keeps the prompt cache",
        ))
    } else {
        None
    }
}

/// The default is stored as nothing at all.
pub fn set_cache_length(provider: &mut Provider, value: &str) {
    let mut params = provider.custom_params.take().unwrap_or_default();
    if matches!(value, "1h" | "12h") {
        params.insert(CACHE_TTL_PARAM.into(), Value::String(value.into()));
    } else {
        params.remove(CACHE_TTL_PARAM);
    }
    provider.custom_params = Some(params).filter(|p| !p.is_empty());
}

/// How many models ignore the provider's API type because they set their own.
pub fn own_format_note(provider: &Provider, models: &[&Model]) -> Option<String> {
    let format = format_of(provider.provider_type.as_deref());
    let own = models
        .iter()
        .filter(|m| {
            m.provider_type
                .as_deref()
                .is_some_and(|t| !t.is_empty() && format_of(Some(t)) != format)
        })
        .count();
    match own {
        0 => None,
        1 => Some("1 model below sets its own format and ignores this.".into()),
        n => Some(format!(
            "{n} models below set their own format and ignore this."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, kind: &str) -> Provider {
        Provider {
            id: id.into(),
            provider_type: Some(kind.into()),
            ..Provider::default()
        }
    }

    #[test]
    fn sign_ins_have_no_fields() {
        for id in [
            "codex",
            "claude-code",
            "antigravity",
            "cursor",
            "modal",
            "verda",
        ] {
            assert!(!has_fields(&provider(id, id)), "{id}");
        }
        assert!(has_fields(&provider("glm", "openai")));
    }

    #[test]
    fn an_account_card_takes_the_about_lines_place() {
        assert!(has_about(&provider("glm", "openai")));
        assert!(!has_about(&provider("kenari", "kenari")));
        assert!(!has_about(&provider("anthropic", "anthropic-api")));
        assert!(!has_about(&provider("opencode-go", "opencode-go-chat")));
    }

    #[test]
    fn choosing_a_format_writes_the_address_where_the_path_differs() {
        let mut ark = provider("ark", "ark-messages");
        set_api_format(&mut ark, "ark");
        assert_eq!(ark.base_url, ARK_V3);
        let mut deepseek = provider("deepseek", "deepseek");
        set_api_format(&mut deepseek, "deepseek-messages");
        assert_eq!(deepseek.base_url, "https://api.deepseek.com/anthropic/v1");
        let mut kenari = provider("kenari", "kenari");
        kenari.base_url = "https://mine".into();
        set_api_format(&mut kenari, "kenari-responses");
        assert_eq!(kenari.base_url, "https://mine");
    }

    #[test]
    fn an_unknown_type_shows_the_default_choice() {
        assert_eq!(
            api_formats(&provider("ark", "openai")).map(|c| c.1),
            Some("ark-messages")
        );
        assert_eq!(custom_types(&provider("mine", "something")).1, "openai");
    }

    #[test]
    fn the_default_cache_length_leaves_no_trace_and_keeps_other_params() {
        let mut p = provider("anthropic", "anthropic-api");
        set_cache_length(&mut p, "1h");
        assert_eq!(cache_lengths(&p).map(|c| c.1), Some("1h"));
        set_cache_length(&mut p, "5m");
        assert_eq!(p.custom_params, None);
        p.custom_params = serde_json::from_str(r#"{"top_p":0.9}"#).ok();
        set_cache_length(&mut p, "1h");
        set_cache_length(&mut p, "5m");
        assert_eq!(p.custom_params.map(|m| m.len()), Some(1));
    }

    #[test]
    fn only_a_different_format_counts_as_a_models_own() {
        let p = provider("mine", "openai");
        let same = Model {
            provider_type: Some("openai".into()),
            ..Model::default()
        };
        let other = Model {
            provider_type: Some("anthropic".into()),
            ..Model::default()
        };
        assert_eq!(own_format_note(&p, &[&same]), None);
        assert_eq!(
            own_format_note(&p, &[&same, &other]).as_deref(),
            Some("1 model below sets its own format and ignores this.")
        );
    }
}
