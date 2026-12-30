//! OpenAI's own API — the Responses API on a platform.openai.com key — as a
//! first-class provider.
//!
//! ## Why this is not the `openai-responses` type
//!
//! `openai-responses` is a WIRE: the Responses shape, spoken by OpenAI and by
//! gateways that copy it (a6api, Qwen's compatible mode, and the per-model
//! wires of kenari, Modal, Ark, Meta and DeepSeek). What this provider adds is
//! only safe against OpenAI itself — a gateway that does not know a field
//! answers 400 — so the first-party row carries its own type,
//! [`OPENAI_API_PROVIDER_TYPE`], and every `openai-responses` row keeps the
//! plain [`super::responses`] adapter it had.
//!
//! The wire work is shared, not copied: [`adapter`] builds the body with
//! `build_responses_body` and reads the stream with the same driver, then adds
//! what is OpenAI's alone. There is no Chat Completions path for this row:
//! measured 2026-11-07, OpenAI answers 400 to function tools on
//! `/chat/completions` for every current model (gpt-5.6-terra, gpt-6.1-sol,
//! gpt-6-astra — "use /v1/responses").
//!
//! ## What the first-party adapter adds
//!
//! - **Progress notes labelled as such** ([`takes_phase`]). An assistant message
//!   that came before a tool call is sent back with `phase: "commentary"`, the
//!   last answer of a turn with `phase: "final_answer"`. OpenAI's deployment
//!   guidance: the label keeps the model from treating its own progress note as
//!   the end of the work.
//! - **A 12-hour prompt cache** ([`wants_long_cache`], [`takes_cache_options`]).
//!   The default 30-minute cache needs no field; 12 hours is
//!   `prompt_cache_options.ttl: "12h"`, accepted only from GPT-5.6 on.
//! - **The model list a person can actually chat with** ([`models`]): OpenAI's
//!   `/v1/models` returns ~100 ids, most of them embeddings, voice, image and
//!   dated snapshots.

pub mod adapter;
pub mod models;

/// The provider type the frontend stores on the built-in OpenAI row.
pub const OPENAI_API_PROVIDER_TYPE: &str = "openai-api";

/// OpenAI's API root. The row's base URL is honoured — the settings page keeps
/// it editable for a proxy or a regional endpoint — but this is what the
/// preset seeds.
pub const OPENAI_API_BASE_URL: &str = "https://api.openai.com/v1";

/// The row setting for how long OpenAI keeps the prompt cache: absent or
/// `"30m"` is OpenAI's default, `"12h"` is twelve hours. An Aurora setting
/// carried in the row's custom params; `build_responses_body` skips it so it
/// never reaches the request body as a field of its own.
pub const PROMPT_CACHE_TTL_PARAM: &str = "prompt_cache_ttl";

/// Did the person pick the 12-hour cache on this row?
///
/// The trade, from OpenAI's pricing (2026-11-07): a 12-hour write costs 2.5x
/// input instead of 1.25x, reads cost the same, and a break longer than half
/// an hour no longer pays for the whole conversation again. Off by default.
#[must_use]
pub fn wants_long_cache(config: &crate::api::client::ProviderConfigSnapshot) -> bool {
    config
        .custom_params
        .as_ref()
        .and_then(|params| params.get(PROMPT_CACHE_TTL_PARAM))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|ttl| ttl.trim().eq_ignore_ascii_case("12h"))
}

/// A model id reduced to the part that names the model: lowercase, without a
/// `provider:` or path prefix.
fn normalized(model: &str) -> String {
    let lower = model.trim().to_ascii_lowercase();
    lower.rsplit(['/', ':']).next().unwrap_or("").to_string()
}

/// `(major, minor)` of a `gpt-N[.M][-variant]` id, or `None` for anything
/// else (`o3`, `chatgpt-image-latest`, a fine-tune).
fn gpt_version(model: &str) -> Option<(u32, u32)> {
    let id = normalized(model);
    let rest = id.strip_prefix("gpt-")?;
    let version: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

/// Does OpenAI accept `prompt_cache_options` for this model?
///
/// Measured 2026-11-07: 200 on gpt-5.6-* and gpt-6.x (with
/// `ttl: "12h"` on gpt-6.1-sol), 400 "prompt_cache_options is not supported on
/// this model" on gpt-5.5 and gpt-5.5-pro.
#[must_use]
pub fn takes_cache_options(model: &str) -> bool {
    gpt_version(model).is_some_and(|v| v >= (5, 6))
}

/// Does this model read the `phase` label on assistant messages?
///
/// OpenAI documents it for gpt-5.3-codex and later; measured 200 on gpt-5.5,
/// gpt-5.6-terra, gpt-6.1-sol and gpt-6-luna. Older or unrecognised ids get
/// nothing they might reject.
#[must_use]
pub fn takes_phase(model: &str) -> bool {
    gpt_version(model).is_some_and(|v| v >= (5, 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_from_every_id_shape() {
        assert_eq!(gpt_version("gpt-6.1-sol"), Some((6, 1)));
        assert_eq!(gpt_version("gpt-6-astra"), Some((6, 0)));
        assert_eq!(gpt_version("openai-responses:gpt-5.6-terra"), Some((5, 6)));
        assert_eq!(gpt_version("gpt-5.5-pro"), Some((5, 5)));
        assert_eq!(gpt_version("o3"), None);
        assert_eq!(gpt_version("chatgpt-image-latest"), None);
    }

    #[test]
    fn cache_options_only_from_gpt_5_6() {
        for model in ["gpt-5.6-sol", "gpt-5.6-luna", "gpt-6-astra", "gpt-6.1-terra", "gpt-6-luna"] {
            assert!(takes_cache_options(model), "{model}");
        }
        for model in ["gpt-5.5", "gpt-5.5-pro", "gpt-5.4", "o3", "gpt-4.1"] {
            assert!(!takes_cache_options(model), "{model}");
        }
    }

    #[test]
    fn phase_from_gpt_5_3() {
        assert!(takes_phase("gpt-5.5"));
        assert!(takes_phase("gpt-6.1-sol"));
        assert!(!takes_phase("gpt-5.2"));
        assert!(!takes_phase("gpt-4o"));
        assert!(!takes_phase("o3"));
    }

    #[test]
    fn the_long_cache_is_read_from_the_row() {
        let mut config = adapter::tests_support::config();
        assert!(!wants_long_cache(&config));
        config.custom_params = Some(
            [(PROMPT_CACHE_TTL_PARAM.to_string(), serde_json::json!("12h"))]
                .into_iter()
                .collect(),
        );
        assert!(wants_long_cache(&config));
    }
}
