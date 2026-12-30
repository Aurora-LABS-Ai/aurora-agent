//! [`ClaudeCodeAdapter`] — Anthropic Messages streaming with a subscription
//! token.
//!
//! Reuses the Anthropic builders wholesale ([`build_anthropic_body`] /
//! [`drive_anthropic_stream`]); what's subscription-specific is confined to:
//!
//! - auth: a fresh OAuth access token per call as `Authorization: Bearer`
//!   (refreshed on expiry, and force-refreshed once on a 401 in case the
//!   token was revoked early) — never `x-api-key`,
//! - headers: Claude Code's beta set, chosen per model the way 9router's
//!   `selectAnthropicBeta` does ([`select_betas`]), and Claude Code's own
//!   user agent,
//! - body: the Claude Code identity sentence as the first system block,
//!   ahead of Aurora's prompt, and the tool and system cache breakpoints
//!   held for an hour instead of five minutes,
//! - URL: fixed to `api.anthropic.com/v1/messages?beta=true`; the provider
//!   row's base URL is ignored on purpose so a stale preset can't misroute.
//! - identification, as Claude Code itself sends it (`services/api/client.ts`,
//!   `getAPIMetadata`): the conversation's id as `x-claude-code-session-id`,
//!   a fresh `x-client-request-id` per request, and `metadata.user_id` with
//!   this install's own device id, the account's real uuid and the session.
//!   Every value is true; none is derived from the token or borrowed.
//!
//! Deliberately NOT taken from 9router: its "cloaking" (a forged billing
//! header, fabricated device/account ids, renamed tools plus decoy tools,
//! faked SDK fingerprint headers). Those exist to defeat Anthropic's
//! detection of unlicensed subscription use, not to make requests work.

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent_runtime::api_client::{ApiError, ApiRequest, StreamingApiClient, TurnUsage};
use crate::agent_runtime::events::AssistantEvent;

use super::auth::{self, ClaudeCodeAccess};
use super::{
    CLAUDE_API_BASE, CLAUDE_CODE_BETA, CLAUDE_CODE_IDENTITY, CLAUDE_CODE_USER_AGENT,
    CLIENT_REQUEST_ID_HEADER, OAUTH_BETA, SESSION_ID_HEADER,
};
use crate::api::anthropic::drive_anthropic_stream;
use crate::api::client::ProviderConfigSnapshot;
use crate::api::provider_kernel_adapter::{
    build_anthropic_body, build_anthropic_url, map_reqwest_error, map_status_error_with_headers,
    unprefix_model, RequestOrigin,
};

pub struct ClaudeCodeAdapter {
    config: ProviderConfigSnapshot,
    http: reqwest::Client,
}

impl ClaudeCodeAdapter {
    pub fn new(config: ProviderConfigSnapshot) -> Self {
        // Same client shape as the Anthropic adapter: no compression (it
        // breaks SSE chunk timing) and keepalives instead of a request
        // timeout, because a long think is legitimate silence.
        let http = reqwest::Client::builder()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .http2_keep_alive_interval(std::time::Duration::from_secs(20))
            .http2_keep_alive_timeout(std::time::Duration::from_secs(20))
            .http2_keep_alive_while_idle(true)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { config, http }
    }
}

/// The endpoint every request goes to. The row's base URL is not consulted.
/// `?beta=true` is how Claude Code (and 9router's `claude` provider) address
/// the Messages API when beta flags ride along.
pub fn messages_url() -> String {
    format!("{}?beta=true", build_anthropic_url(&format!("{CLAUDE_API_BASE}/v1")))
}

/// Beta flags sent with every request, in 9router's order
/// (`open-sse/providers/shared.js`, `ANTHROPIC_BETA_BASE`).
const BETA_BASE: &[&str] = &[
    CLAUDE_CODE_BETA,
    OAUTH_BETA,
    "interleaved-thinking-2025-05-14",
    "context-management-2025-06-27",
    "prompt-caching-scope-2026-01-05",
    "structured-outputs-2025-12-15",
    "fast-mode-2026-02-01",
    REDACT_THINKING_BETA,
    "token-efficient-tools-2026-03-28",
];

/// Added for Opus and Sonnet only (9router: `ANTHROPIC_BETA_HEAVY_AGENT`).
const BETA_HEAVY_AGENT: &[&str] = &["advanced-tool-use-2025-11-20", "effort-2025-11-24"];

/// Asks for signature-only thinking. Dropped whenever the request asks for
/// readable summaries (`thinking.display: "summarized"`), which it would
/// otherwise blank — Aurora asks for them on every Claude 5 model.
const REDACT_THINKING_BETA: &str = "redact-thinking-2026-02-12";

/// 9router's `selectAnthropicBeta(model, body)`.
fn select_betas(model: &str, body: &Value) -> String {
    let wants_summaries = body
        .pointer("/thinking/display")
        .and_then(Value::as_str)
        == Some("summarized");
    let mut flags: Vec<&str> = BETA_BASE
        .iter()
        .copied()
        .filter(|flag| *flag != REDACT_THINKING_BETA || !wants_summaries)
        .collect();
    let id = model.trim().to_ascii_lowercase();
    if id.starts_with("claude-opus") || id.starts_with("claude-sonnet") {
        flags.extend_from_slice(BETA_HEAVY_AGENT);
    }
    flags.join(",")
}

/// Who is asking, for one request: the conversation it belongs to and this
/// send's own id.
struct RequestIds<'a> {
    session_id: &'a str,
    request_id: &'a str,
}

/// Headers for one subscription call. `betas` comes from [`select_betas`].
fn build_claude_code_headers(
    access: &ClaudeCodeAccess,
    betas: &str,
    ids: &RequestIds<'_>,
) -> Result<HeaderMap, ApiError> {
    let mut headers = HeaderMap::new();
    for (name, value) in [
        (SESSION_ID_HEADER, ids.session_id),
        (CLIENT_REQUEST_ID_HEADER, ids.request_id),
    ] {
        headers.insert(
            name,
            HeaderValue::from_str(value)
                .map_err(|e| ApiError::InvalidRequest(format!("invalid {name} header: {e}")))?,
        );
    }
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    headers.insert(USER_AGENT, HeaderValue::from_static(CLAUDE_CODE_USER_AGENT));
    headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    headers.insert("x-app", HeaderValue::from_static("cli"));
    headers.insert(
        "anthropic-beta",
        HeaderValue::from_str(betas)
            .map_err(|e| ApiError::InvalidRequest(format!("invalid beta header: {e}")))?,
    );
    let bearer = format!("Bearer {}", access.access_token);
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&bearer)
            .map_err(|e| ApiError::InvalidRequest(format!("invalid access token header: {e}")))?,
    );
    Ok(headers)
}

/// Standard Messages body with the Claude Code identity in front of the
/// system prompt.
///
/// `build_anthropic_body` writes `system` as a plain string when prompt
/// caching is off and as an array of blocks when it is on; both are
/// promoted to the block form so the identity can sit first. An absent
/// system prompt still gets the identity — it is about the request, not
/// about what Aurora had to say.
fn build_claude_code_body(request: &ApiRequest<'_>, config: &ProviderConfigSnapshot) -> Value {
    let mut body = build_anthropic_body(request, config);
    let identity = json!({ "type": "text", "text": CLAUDE_CODE_IDENTITY });
    let Some(obj) = body.as_object_mut() else {
        return body;
    };
    let system = match obj.remove("system") {
        Some(Value::Array(mut blocks)) => {
            blocks.insert(0, identity);
            blocks
        }
        Some(Value::String(text)) if !text.is_empty() => {
            vec![identity, json!({ "type": "text", "text": text })]
        }
        _ => vec![identity],
    };
    obj.insert("system".to_string(), Value::Array(system));
    extend_prefix_cache_to_one_hour(&mut body);
    body
}

/// `metadata.user_id`, as Claude Code sends it. Set on the body once per call;
/// it does not change between the 401 retry and the first send.
fn attach_user_metadata(
    body: &mut Value,
    device_id: &str,
    access: &ClaudeCodeAccess,
    session_id: &str,
) {
    if let Some(obj) = body.as_object_mut() {
        let user_id = super::device::user_id_metadata(
            device_id,
            access.account_uuid.as_deref(),
            session_id,
        );
        obj.insert("metadata".to_string(), json!({ "user_id": user_id }));
    }
}

/// One line naming both ids of a refused request, so it can be traced on
/// Anthropic's side: ours (`x-client-request-id`) and theirs (`request-id`).
fn log_refused_request(status: u16, headers: &HeaderMap, ids: &RequestIds<'_>) {
    let server_id = headers
        .get("request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("none");
    let should_retry = headers
        .get("x-should-retry")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unset");
    crate::logging::log_warn(
        "claude_code.request",
        &format!(
            "HTTP {status} · request-id {server_id} · x-client-request-id {} · session {} · x-should-retry {should_retry}",
            ids.request_id, ids.session_id
        ),
    );
}

/// Every cache breakpoint lives an hour (`cache_control: {type: "ephemeral",
/// ttl: "1h"}`): the tool list, the static half of the system prompt AND the
/// conversation. Aurora's builder already chose WHERE the breakpoints go
/// (`build_anthropic_body`); this only lengthens how long they live.
///
/// The message breakpoint used to keep the five-minute default (as 9router
/// does). Measured on 2026-11-01 in a 380K-token chat: every pause of 4
/// minutes or less hit the cache, every pause of 6 or more re-wrote the whole
/// conversation (161K, 349K tokens), about $1.70 a time at list prices. An
/// hour's write costs 2× input instead of 1.25×, but only on the few thousand
/// new tokens of each request.
///
/// All one hour, so Anthropic's rule that one-hour breakpoints come before
/// five-minute ones holds trivially.
fn extend_prefix_cache_to_one_hour(body: &mut Value) {
    fn mark(blocks: &mut [Value]) {
        for block in blocks {
            if let Some(cache) = block.get_mut("cache_control").and_then(Value::as_object_mut) {
                cache.insert("ttl".to_string(), Value::String("1h".into()));
            }
        }
    }
    for key in ["tools", "system"] {
        if let Some(Value::Array(blocks)) = body.get_mut(key) {
            mark(blocks);
        }
    }
    if let Some(Value::Array(messages)) = body.get_mut("messages") {
        for message in messages {
            if let Some(Value::Array(content)) = message.get_mut("content") {
                mark(content);
            }
        }
    }
}

#[async_trait::async_trait]
impl StreamingApiClient for ClaudeCodeAdapter {
    async fn stream(
        &self,
        request: ApiRequest<'_>,
        event_sink: mpsc::Sender<AssistantEvent>,
        cancel_token: CancellationToken,
    ) -> Result<TurnUsage, ApiError> {
        if cancel_token.is_cancelled() {
            return Err(ApiError::Cancelled);
        }

        let mut access = auth::fresh_access().await.map_err(ApiError::Provider)?;

        let url = messages_url();
        // The conversation is the session. A one-off request (a title, a
        // summary) has no thread, so it is its own session.
        let one_off_session;
        let session_id = match request.session_key {
            Some(key) if !key.trim().is_empty() => key,
            _ => {
                one_off_session = uuid::Uuid::new_v4().to_string();
                one_off_session.as_str()
            }
        };
        let mut body = build_claude_code_body(&request, &self.config);
        attach_user_metadata(&mut body, super::device::device_id(), &access, session_id);
        let betas = select_betas(
            body.get("model").and_then(Value::as_str).unwrap_or(request.model),
            &body,
        );

        // One retry on 401: an unexpired-but-revoked token (password change,
        // session invalidation) only reveals itself here.
        let mut refreshed_once = false;
        let mut request_id;
        let response = loop {
            request_id = uuid::Uuid::new_v4().to_string();
            let ids = RequestIds { session_id, request_id: &request_id };
            let headers = build_claude_code_headers(&access, &betas, &ids)?;
            let response = tokio::select! {
                biased;
                _ = cancel_token.cancelled() => return Err(ApiError::Cancelled),
                result = self.http.post(&url).headers(headers).json(&body).send() => match result {
                    Ok(resp) => resp,
                    Err(err) => return Err(map_reqwest_error(err)),
                }
            };

            if response.status().as_u16() == 401 && !refreshed_once {
                log_refused_request(401, response.headers(), &ids);
                refreshed_once = true;
                access = auth::access_after_rejection(&access)
                    .await
                    .map_err(ApiError::Provider)?;
                continue;
            }
            break response;
        };

        // Every reply, refused ones included, carries the plan's usage
        // windows; keeping them is what lets the card and ring skip the
        // rate-limited usage endpoint.
        super::usage::record_headers(&access.account_id, response.headers());

        let status = response.status();
        if !status.is_success() {
            let headers = response.headers().clone();
            log_refused_request(
                status.as_u16(),
                &headers,
                &RequestIds { session_id, request_id: &request_id },
            );
            let body = response.text().await.unwrap_or_default();
            return Err(map_status_error_with_headers(
                status.as_u16(),
                body,
                &headers,
                RequestOrigin {
                    url: &url,
                    model: unprefix_model(request.model, &self.config.provider_id),
                },
            ));
        }

        let bytes_stream = response
            .bytes_stream()
            .map(|chunk| chunk.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e)));

        drive_anthropic_stream(bytes_stream, event_sink, cancel_token).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::api_client::ToolSchema;

    fn config() -> ProviderConfigSnapshot {
        ProviderConfigSnapshot {
            provider_id: "claude-code".into(),
            provider_type: Some("claude-code".into()),
            base_url: "https://example.invalid/should-be-ignored".into(),
            api_key: String::new(),
            api_keys: None,
            model: "claude-sonnet-5".into(),
            custom_headers: None,
            custom_params: None,
            default_temperature: None,
            default_max_tokens: None,
            supports_thinking: true,
            reasoning: None,
            supports_vision: true,
            tool_images_in_result: false,
        }
    }

    fn request<'a>(tools: &'a [ToolSchema], system: Option<&'a str>) -> ApiRequest<'a> {
        ApiRequest {
            model: "claude-code:claude-sonnet-5",
            system_prompt: system,
            messages: &[],
            tools,
            tool_choice: Default::default(),
            temperature: None,
            max_output_tokens: 8192,
            reasoning: crate::agent_runtime::api_client::ReasoningRequest::disabled(),
            tool_bridge: None,
            session_key: None,
        }
    }

    fn access() -> ClaudeCodeAccess {
        ClaudeCodeAccess {
            account_id: "acc-1".into(),
            access_token: "sk-ant-oat01-abc".into(),
            account_uuid: Some("8f1c2d3e-0000-4000-8000-000000000001".into()),
        }
    }

    /// Claude Code's `getAPIMetadata`: a JSON string of device, account uuid
    /// and session, in that order, with the real account uuid.
    #[test]
    fn metadata_names_this_device_the_real_account_and_the_conversation() {
        let mut body = build_claude_code_body(&request(&[], Some("You are Aurora.")), &config());
        attach_user_metadata(&mut body, &"a".repeat(64), &access(), "thread-1");
        let user_id = body["metadata"]["user_id"].as_str().expect("a JSON string");
        let parsed: Value = serde_json::from_str(user_id).expect("valid JSON");
        assert_eq!(parsed["account_uuid"], "8f1c2d3e-0000-4000-8000-000000000001");
        assert_eq!(parsed["session_id"], "thread-1");
        assert_eq!(parsed["device_id"].as_str().map(str::len), Some(64));
        assert!(user_id.starts_with(r#"{"device_id":"#), "Claude Code's key order: {user_id}");
    }

    #[test]
    fn identity_leads_the_system_prompt_in_block_form() {
        let body = build_claude_code_body(&request(&[], Some("You are Aurora.")), &config());
        let system = body["system"].as_array().expect("block form");
        assert_eq!(system[0]["text"], CLAUDE_CODE_IDENTITY);
        assert!(
            system
                .iter()
                .skip(1)
                .any(|b| b["text"].as_str().unwrap_or("").contains("You are Aurora.")),
            "Aurora's prompt follows the identity"
        );
        assert_eq!(body["model"], "claude-sonnet-5", "row prefix stripped");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn identity_is_present_even_without_a_system_prompt() {
        let body = build_claude_code_body(&request(&[], None), &config());
        let system = body["system"].as_array().expect("block form");
        assert_eq!(system.len(), 1);
        assert_eq!(system[0]["text"], CLAUDE_CODE_IDENTITY);
    }

    #[test]
    fn headers_carry_bearer_and_the_oauth_beta_and_never_an_api_key() {
        let access = access();
        let betas = select_betas("claude-sonnet-5", &json!({}));
        let ids = RequestIds { session_id: "thread-1", request_id: "req-1" };
        let headers = build_claude_code_headers(&access, &betas, &ids).expect("headers");
        assert_eq!(headers.get(SESSION_ID_HEADER).unwrap(), "thread-1");
        assert_eq!(headers.get(CLIENT_REQUEST_ID_HEADER).unwrap(), "req-1");
        assert_eq!(headers.get(AUTHORIZATION).unwrap(), "Bearer sk-ant-oat01-abc");
        assert!(headers.get("x-api-key").is_none());
        let betas = headers.get("anthropic-beta").unwrap().to_str().unwrap();
        assert!(betas.split(',').any(|b| b == OAUTH_BETA));
        assert!(betas.split(',').any(|b| b == CLAUDE_CODE_BETA));
        assert_eq!(headers.get("anthropic-version").unwrap(), "2023-06-01");
        assert_eq!(headers.get(USER_AGENT).unwrap(), CLAUDE_CODE_USER_AGENT);
        assert_eq!(headers.get(ACCEPT).unwrap(), "text/event-stream");
    }

    #[test]
    fn url_is_pinned_to_anthropic_regardless_of_the_row() {
        assert_eq!(messages_url(), "https://api.anthropic.com/v1/messages?beta=true");
    }

    /// 9router's `selectAnthropicBeta`: the base list for every model, the
    /// heavy-agent pair only for Opus and Sonnet, and `redact-thinking`
    /// withheld when summaries were asked for.
    #[test]
    fn betas_follow_9routers_selection() {
        let plain = json!({});
        let summarized = json!({ "thinking": { "type": "adaptive", "display": "summarized" } });

        let sonnet = select_betas("claude-sonnet-5", &plain);
        assert_eq!(
            sonnet,
            "claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14,\
             context-management-2025-06-27,prompt-caching-scope-2026-01-05,\
             structured-outputs-2025-12-15,fast-mode-2026-02-01,redact-thinking-2026-02-12,\
             token-efficient-tools-2026-03-28,advanced-tool-use-2025-11-20,effort-2025-11-24"
        );

        let fable = select_betas("claude-fable-5-1", &summarized);
        assert!(!fable.contains("advanced-tool-use"), "heavy-agent flags are Opus/Sonnet only");
        assert!(!fable.contains("effort-2025-11-24"));
        assert!(!fable.contains(REDACT_THINKING_BETA), "would blank the requested summaries");
        assert!(fable.contains(OAUTH_BETA));

        assert!(select_betas("claude-opus-5", &summarized).contains("effort-2025-11-24"));
        assert!(select_betas("claude-haiku-4-5-20251001", &plain).contains(REDACT_THINKING_BETA));
    }

    /// Every breakpoint lives an hour, the conversation's included: with the
    /// message one at five minutes a 6-minute pause re-wrote a 349K-token chat
    /// (2026-11-01).
    #[test]
    fn every_cache_breakpoint_lives_an_hour() {
        let mut body = json!({
            "tools": [
                { "name": "a" },
                { "name": "b", "cache_control": { "type": "ephemeral" } }
            ],
            "system": [
                { "type": "text", "text": "id" },
                { "type": "text", "text": "static", "cache_control": { "type": "ephemeral" } },
                { "type": "text", "text": "dynamic" }
            ],
            "messages": [
                { "role": "user", "content": [
                    { "type": "text", "text": "hi", "cache_control": { "type": "ephemeral" } }
                ]}
            ]
        });
        extend_prefix_cache_to_one_hour(&mut body);
        assert_eq!(body["tools"][1]["cache_control"], json!({ "type": "ephemeral", "ttl": "1h" }));
        assert!(body["tools"][0].get("cache_control").is_none(), "no new breakpoints added");
        assert_eq!(body["system"][1]["cache_control"], json!({ "type": "ephemeral", "ttl": "1h" }));
        assert!(body["system"][2].get("cache_control").is_none());
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"],
            json!({ "type": "ephemeral", "ttl": "1h" }),
            "the conversation's breakpoint lives an hour too"
        );
    }

    /// Live: one minimal reply on the stored main account carries the usage
    /// headers, and they become a reading. Spends one Haiku token.
    ///
    /// `cargo test --lib claude_code::adapter::tests::live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "live: needs a Claude Code account in Aurora, spends a request"]
    async fn live_reply_headers_carry_plan_usage() {
        let access = auth::fresh_access().await.expect("signed in");
        let model = "claude-haiku-4-5-20251001";
        let body = json!({
            "model": model,
            "max_tokens": 1,
            "system": [{ "type": "text", "text": CLAUDE_CODE_IDENTITY }],
            "messages": [{ "role": "user", "content": "Say hi." }],
        });
        let request_id = uuid::Uuid::new_v4().to_string();
        let ids = RequestIds { session_id: "live-test", request_id: &request_id };
        let headers =
            build_claude_code_headers(&access, &select_betas(model, &body), &ids).unwrap();
        let response = reqwest::Client::new()
            .post(messages_url())
            .headers(headers)
            .json(&body)
            .send()
            .await
            .expect("send");
        println!("HTTP {}", response.status());
        for (name, value) in response.headers() {
            if name.as_str().starts_with("anthropic-ratelimit-unified") {
                println!("  {name}: {}", value.to_str().unwrap_or("?"));
            }
        }
        super::super::usage::record_headers(&access.account_id, response.headers());
        let snap = super::super::usage::fetch_usage_for(&access.account_id, false)
            .await
            .expect("served from the reply");
        println!("5h {:?}\n7d {:?}", snap.five_hour, snap.seven_day);
        assert!(snap.five_hour.is_some() || snap.seven_day.is_some());
    }
}
