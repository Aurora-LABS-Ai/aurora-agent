//! [`VerdaAdapter`]: chat completions on Verda Inference, one account at a
//! time, moving to the next account when Verda refuses the one in use.
//!
//! The wire is plain OpenAI chat completions, so the body, headers and stream
//! parser are the shared ones ([`build_openai_body`], [`build_openai_headers`],
//! [`drive_openai_stream_with_tools`]). What is Verda's own:
//!
//! - the key comes from the account list ([`super::accounts`]), never from the
//!   provider row, and the URL is pinned to [`INFERENCE_BASE`];
//! - thinking is switched with `reasoning_effort` (`low` / `high` / `max`, or
//!   `none`). Verda ignores DeepSeek's own `thinking` field, and Kimi thinks at
//!   `max` unless told otherwise, so the field is always sent;
//! - the HTTP status is read here, before any byte reaches the chat, so a
//!   refusal can move the request to another account without doubling text.
//!   Once the answer starts streaming it is never moved.

use std::collections::HashMap;

use async_trait::async_trait;
use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent_runtime::api_client::{ApiError, ApiRequest, StreamingApiClient, TurnUsage};
use crate::agent_runtime::events::AssistantEvent;
use crate::api::client::ProviderConfigSnapshot;
use crate::api::openai_compat::drive_openai_stream_with_tools;
use crate::api::provider_kernel_adapter::{
    build_openai_body, build_openai_headers, build_openai_url, map_reqwest_error,
    map_status_error_with_headers, parse_retry_after, unprefix_model, RequestOrigin,
};

use super::accounts::{self, StoredAccount};
use super::failover::{self, Reason};
use super::{INFERENCE_BASE, VERDA_PROVIDER_TYPE};

pub struct VerdaAdapter {
    config: ProviderConfigSnapshot,
    http: reqwest::Client,
}

impl VerdaAdapter {
    pub fn new(config: ProviderConfigSnapshot) -> Self {
        // The chat adapter's client shape: no compression (it breaks SSE chunk
        // timing) and keepalives instead of a timeout, because a long think is
        // legitimate silence.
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

    /// The row's config with this account's key, Verda's URL and the effort
    /// Verda understands.
    fn config_for(&self, account: &StoredAccount, request: &ApiRequest<'_>) -> ProviderConfigSnapshot {
        let mut cfg = self.config.clone();
        cfg.api_key = account.inference_key.clone().unwrap_or_default();
        cfg.api_keys = None;
        cfg.base_url = INFERENCE_BASE.to_string();
        cfg.provider_type = Some(VERDA_PROVIDER_TYPE.to_string());
        let mut params = cfg.custom_params.take().unwrap_or_default();
        params
            .entry("reasoning_effort".to_string())
            .or_insert_with(|| Value::String(verda_effort(request).to_string()));
        cfg.custom_params = Some(params);
        cfg
    }
}

/// Aurora's effort words mapped onto the three Verda accepts.
///
/// `none` when the request does not ask for reasoning: DeepSeek already
/// defaults to it, but Kimi K3.1 Pro defaults to `max`, so leaving the field
/// out would make a "thinking off" chat think as hard as it can.
pub fn verda_effort(request: &ApiRequest<'_>) -> &'static str {
    if !request.reasoning.enabled {
        return "none";
    }
    match request.reasoning.effort.map(str::to_ascii_lowercase).as_deref() {
        Some("none") | Some("off") => "none",
        Some("minimal") | Some("low") => "low",
        Some("xhigh") | Some("max") | Some("maximum") => "max",
        // `medium`, `high`, and an effortless "on".
        _ => "high",
    }
}

// ---------------------------------------------------------------------------
// The minute's limits, as the last reply reported them
// ---------------------------------------------------------------------------

/// `x-ratelimit-*` from the last reply of one account on one model.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveLimit {
    pub model: String,
    pub limit_requests: Option<u64>,
    pub remaining_requests: Option<u64>,
    pub limit_tokens: Option<u64>,
    pub remaining_tokens: Option<u64>,
    pub at_ms: i64,
}

static LIVE_LIMITS: Mutex<Option<HashMap<(String, String), LiveLimit>>> = Mutex::new(None);

fn record_limits(account_id: &str, model: &str, headers: &reqwest::header::HeaderMap) {
    let num = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
    };
    let limit = LiveLimit {
        model: model.to_string(),
        limit_requests: num("x-ratelimit-limit-requests"),
        remaining_requests: num("x-ratelimit-remaining-requests"),
        limit_tokens: num("x-ratelimit-limit-tokens"),
        remaining_tokens: num("x-ratelimit-remaining-tokens"),
        at_ms: accounts::now_ms(),
    };
    if limit.limit_requests.is_none() && limit.limit_tokens.is_none() {
        return;
    }
    LIVE_LIMITS
        .lock()
        .get_or_insert_with(HashMap::new)
        .insert((account_id.to_string(), model.to_string()), limit);
}

/// What the last replies said about one account's minute limits.
pub fn live_limits_for(account_id: &str) -> Vec<LiveLimit> {
    LIVE_LIMITS
        .lock()
        .as_ref()
        .map(|map| {
            map.iter()
                .filter(|((id, _), _)| id == account_id)
                .map(|(_, v)| v.clone())
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The request
// ---------------------------------------------------------------------------

/// What one attempt on one account came back with.
enum Outcome {
    Streaming(reqwest::Response),
    Refused {
        status: u16,
        body: String,
        headers: reqwest::header::HeaderMap,
    },
}

impl VerdaAdapter {
    async fn send(
        &self,
        account: &StoredAccount,
        request: &ApiRequest<'_>,
        cancel_token: &CancellationToken,
    ) -> Result<(Outcome, String), ApiError> {
        let cfg = self.config_for(account, request);
        let url = build_openai_url(&cfg.base_url);
        let headers = build_openai_headers(&cfg)?;
        let body = build_openai_body(request, &cfg);
        let response = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => return Err(ApiError::Cancelled),
            result = self.http.post(&url).headers(headers).json(&body).send() => match result {
                Ok(resp) => resp,
                Err(err) => return Err(map_reqwest_error(err)),
            }
        };
        let model = unprefix_model(request.model, &self.config.provider_id);
        record_limits(&account.id, model, response.headers());
        if response.status().is_success() {
            return Ok((Outcome::Streaming(response), url));
        }
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.text().await.unwrap_or_default();
        Ok((Outcome::Refused { status, body, headers }, url))
    }
}

#[async_trait]
impl StreamingApiClient for VerdaAdapter {
    async fn stream(
        &self,
        request: ApiRequest<'_>,
        event_sink: mpsc::Sender<AssistantEvent>,
        cancel_token: CancellationToken,
    ) -> Result<TurnUsage, ApiError> {
        if cancel_token.is_cancelled() {
            return Err(ApiError::Cancelled);
        }
        let model = unprefix_model(request.model, &self.config.provider_id).to_string();
        let store = tokio::task::spawn_blocking(accounts::load)
            .await
            .map_err(|err| ApiError::Provider(format!("Could not read the Verda accounts: {err}")))?;
        let Some(account) = store.pick(&model, accounts::now_ms()).cloned() else {
            return Err(ApiError::InvalidRequest(
                "No Verda account has an inference key yet. Add one in Settings \u{2192} Providers \u{2192} Verda."
                    .into(),
            ));
        };

        // One quiet retry on the same account for Verda's own trouble before
        // anything moves: a 5xx usually clears in a second.
        let mut retried_same = false;
        loop {
            let (outcome, url) = self.send(&account, &request, &cancel_token).await?;
            let (status, body, headers) = match outcome {
                Outcome::Streaming(response) => {
                    let bytes = response.bytes_stream().map(|chunk| {
                        chunk.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
                    });
                    return drive_openai_stream_with_tools(bytes, event_sink, cancel_token, request.tools)
                        .await;
                }
                Outcome::Refused { status, body, headers } => (status, body, headers),
            };

            let retry_after = parse_retry_after(&headers);
            let Some(decision) = failover::classify(status, &body, retry_after) else {
                // The request itself is at fault: every account would say the same.
                return Err(map_status_error_with_headers(
                    status,
                    body,
                    &headers,
                    RequestOrigin { url: &url, model: &model },
                ));
            };
            if decision.reason == Reason::Unavailable && !retried_same {
                retried_same = true;
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_millis(800)) => {}
                    _ = cancel_token.cancelled() => return Err(ApiError::Cancelled),
                }
                continue;
            }

            let said = failover::error_message(&body).unwrap_or_else(|| format!("HTTP {status}"));
            crate::logging::log_warn(
                "verda",
                &format!(
                    "account \u{201c}{}\u{201d} refused {model}: HTTP {status} {} ({said})",
                    account.label(),
                    failover::error_code(&body).unwrap_or_default(),
                ),
            );
            let (id, model_for_note, decision_for_note, said_for_note) =
                (account.id.clone(), model.clone(), decision.clone(), said.clone());
            let next = tokio::task::spawn_blocking(move || {
                accounts::note_refusal(&id, &model_for_note, &decision_for_note, &said_for_note)
            })
            .await
            .map_err(|err| ApiError::Provider(format!("Could not update the Verda accounts: {err}")))?
            .unwrap_or_else(|err| {
                crate::logging::log_warn("verda", &format!("could not record the refusal: {err}"));
                None
            });

            if let Some(next) = next {
                let message = format!(
                    "Verda account \u{201c}{}\u{201d} {}. Continuing on \u{201c}{}\u{201d}.",
                    account.label(),
                    decision.reason.describe(),
                    next.label()
                );
                crate::logging::log_warn("verda", &message);
                return Err(ApiError::AccountSwitched { message });
            }

            // Nothing else can serve this model. Say so in the account's terms,
            // keeping the kind of error the turn loop knows how to wait out.
            let plain = format!(
                "Verda account \u{201c}{}\u{201d} {}, and no other Verda account can serve {model} right now. ({said})",
                account.label(),
                decision.reason.describe(),
            );
            return Err(match decision.reason {
                Reason::RateLimited => ApiError::RateLimit {
                    retry_after_secs: retry_after,
                },
                Reason::Unavailable => ApiError::Provider(plain),
                Reason::KeyRejected => ApiError::Unauthorized(plain),
                _ => ApiError::InvalidRequest(plain),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::api_client::{
        ReasoningControl, ReasoningReplayMode, ReasoningRequest, ReasoningRequestMode,
    };

    fn request(enabled: bool, effort: Option<&'static str>) -> ApiRequest<'static> {
        ApiRequest {
            model: "deepseek-4-1-flash-1017",
            system_prompt: None,
            messages: &[],
            tools: &[],
            tool_choice: Default::default(),
            temperature: None,
            max_output_tokens: 1_000,
            reasoning: ReasoningRequest {
                enabled,
                control: ReasoningControl::Effort,
                effort,
                budget_tokens: None,
                request_mode: ReasoningRequestMode::Auto,
                replay: ReasoningReplayMode::Auto,
            },
            tool_bridge: None,
            session_key: None,
        }
    }

    #[test]
    fn thinking_off_is_sent_as_none() {
        assert_eq!(verda_effort(&request(false, Some("high"))), "none");
    }

    #[test]
    fn aurora_efforts_map_onto_verdas_three() {
        assert_eq!(verda_effort(&request(true, Some("low"))), "low");
        assert_eq!(verda_effort(&request(true, Some("medium"))), "high");
        assert_eq!(verda_effort(&request(true, Some("high"))), "high");
        assert_eq!(verda_effort(&request(true, Some("xhigh"))), "max");
        assert_eq!(verda_effort(&request(true, Some("max"))), "max");
        assert_eq!(verda_effort(&request(true, None)), "high");
    }
}
