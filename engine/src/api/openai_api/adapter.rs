//! [`OpenAiApiAdapter`] — Responses streaming against OpenAI's own API.
//!
//! Reuses the Responses builders wholesale ([`build_responses_body`],
//! [`build_openai_headers`], [`drive_responses_stream`]); what is first-party is
//! confined to [`build_openai_api_body`]. See the module root for why each
//! addition exists.

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent_runtime::api_client::{ApiError, ApiRequest, StreamingApiClient, TurnUsage};
use crate::agent_runtime::events::AssistantEvent;

use super::{takes_cache_options, takes_phase, wants_long_cache};
use crate::api::client::ProviderConfigSnapshot;
use crate::api::provider_kernel_adapter::{
    build_openai_headers, map_reqwest_error, map_status_error_with_headers, unprefix_model,
    RequestOrigin,
};
use crate::api::responses::{
    build_responses_body, build_responses_url, describe_rejected_body, drive_responses_stream,
};

pub struct OpenAiApiAdapter {
    config: ProviderConfigSnapshot,
    http: reqwest::Client,
}

impl OpenAiApiAdapter {
    pub fn new(config: ProviderConfigSnapshot) -> Self {
        // Same client shape as the Responses adapter: no compression (it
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

/// The Responses body for OpenAI's own API.
///
/// Anything the person set by hand in the row's extra request fields has
/// already been merged by `build_responses_body` and wins: a field that is
/// already present is left alone.
pub(crate) fn build_openai_api_body(
    request: &ApiRequest<'_>,
    config: &ProviderConfigSnapshot,
) -> Value {
    let mut body = build_responses_body(request, config);
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(request.model)
        .to_string();
    let Some(obj) = body.as_object_mut() else {
        return body;
    };

    if takes_phase(&model) {
        if let Some(Value::Array(items)) = obj.get_mut("input") {
            label_assistant_phases(items);
        }
    }

    if wants_long_cache(config) && takes_cache_options(&model) {
        let options = obj
            .entry("prompt_cache_options")
            .or_insert_with(|| json!({}));
        if let Some(options) = options.as_object_mut() {
            options
                .entry("ttl")
                .or_insert_with(|| Value::String("12h".into()));
        }
    }

    body
}

/// Mark each assistant message in the history as a progress note or a final
/// answer.
///
/// Aurora does not store the label; it is read off the history, which says it
/// exactly: an assistant message followed by a tool call before the next user
/// message was said on the way to that call (`commentary`), anything else
/// closed its turn (`final_answer`). Deterministic, so the same history always
/// produces the same bytes and the prompt cache still matches.
fn label_assistant_phases(items: &mut [Value]) {
    for index in 0..items.len() {
        let is_assistant_message = items[index].get("type").and_then(Value::as_str) == Some("message")
            && items[index].get("role").and_then(Value::as_str) == Some("assistant");
        if !is_assistant_message || items[index].get("phase").is_some() {
            continue;
        }
        let mut phase = "final_answer";
        for later in &items[index + 1..] {
            if later.get("type").and_then(Value::as_str) == Some("function_call") {
                phase = "commentary";
                break;
            }
            if later.get("role").and_then(Value::as_str) == Some("user") {
                break;
            }
        }
        if let Some(obj) = items[index].as_object_mut() {
            obj.insert("phase".to_string(), Value::String(phase.into()));
        }
    }
}

#[async_trait::async_trait]
impl StreamingApiClient for OpenAiApiAdapter {
    async fn stream(
        &self,
        request: ApiRequest<'_>,
        event_sink: mpsc::Sender<AssistantEvent>,
        cancel_token: CancellationToken,
    ) -> Result<TurnUsage, ApiError> {
        if cancel_token.is_cancelled() {
            return Err(ApiError::Cancelled);
        }

        let url = build_responses_url(&self.config.base_url);
        let headers = build_openai_headers(&self.config)?;
        let body = build_openai_api_body(&request, &self.config);
        let model = unprefix_model(request.model, &self.config.provider_id);

        let response = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => return Err(ApiError::Cancelled),
            result = self.http.post(&url).headers(headers).json(&body).send() => match result {
                Ok(resp) => resp,
                Err(err) => return Err(map_reqwest_error(err)),
            }
        };

        let status = response.status();
        if !status.is_success() {
            // Cloned before `text()` consumes the response: on a 429 the
            // `Retry-After` header is the wait OpenAI actually asked for.
            let headers = response.headers().clone();
            let error_body = response.text().await.unwrap_or_default();
            // OpenAI names the offending field; quote that part of what was
            // sent, the same way the shared Responses adapter does.
            let sent = serde_json::to_string(&body).unwrap_or_default();
            let detail = describe_rejected_body(&sent, &error_body);
            return Err(map_status_error_with_headers(
                status.as_u16(),
                format!("{error_body}{detail}"),
                &headers,
                RequestOrigin { url: &url, model },
            ));
        }

        let bytes_stream = response
            .bytes_stream()
            .map(|chunk| chunk.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e)));

        drive_responses_stream(bytes_stream, event_sink, cancel_token).await
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use crate::api::client::ProviderConfigSnapshot;

    pub(crate) fn config() -> ProviderConfigSnapshot {
        ProviderConfigSnapshot {
            provider_id: "openai-responses".into(),
            provider_type: Some(super::super::OPENAI_API_PROVIDER_TYPE.into()),
            base_url: super::super::OPENAI_API_BASE_URL.into(),
            api_key: "sk-proj-test".into(),
            api_keys: None,
            model: "gpt-6.1-sol".into(),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::api_client::ReasoningRequest;
    use crate::agent_runtime::types::{ContentBlock, ConversationMessage, MessageRole};
    use super::tests_support::config;

    fn request<'a>(model: &'a str, messages: &'a [ConversationMessage]) -> ApiRequest<'a> {
        ApiRequest {
            model,
            system_prompt: Some("You are Aurora Agent."),
            messages,
            tools: &[],
            tool_choice: Default::default(),
            temperature: None,
            max_output_tokens: 8_000,
            reasoning: ReasoningRequest::disabled(),
            tool_bridge: None,
            session_key: Some("thread-1"),
        }
    }

    fn tool_turn() -> Vec<ConversationMessage> {
        vec![
            ConversationMessage::user_text("check the readme", 0),
            ConversationMessage::assistant(
                vec![
                    ContentBlock::Text { text: "Reading README.md now.".into() },
                    ContentBlock::ToolUse {
                        id: "call_1".into(),
                        name: "file_read".into(),
                        input: json!({ "path": "README.md" }),
                    },
                ],
                1,
            ),
            {
                let mut result = ConversationMessage::assistant(
                    vec![ContentBlock::ToolResult {
                        tool_use_id: "call_1".into(),
                        content: "# Demo".into(),
                        is_error: None,
                    }],
                    2,
                );
                result.role = MessageRole::Tool;
                result
            },
            ConversationMessage::assistant(
                vec![ContentBlock::Text { text: "It is a demo project.".into() }],
                3,
            ),
            ConversationMessage::user_text("thanks", 4),
        ]
    }

    fn phases(body: &Value) -> Vec<String> {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "assistant")
            .map(|item| item["phase"].as_str().unwrap_or("-").to_string())
            .collect()
    }

    #[test]
    fn a_note_before_a_tool_call_is_commentary_and_the_answer_is_final() {
        let messages = tool_turn();
        let body = build_openai_api_body(&request("gpt-6.1-sol", &messages), &config());
        assert_eq!(phases(&body), ["commentary", "final_answer"]);
    }

    #[test]
    fn an_old_model_gets_no_phase() {
        let messages = tool_turn();
        let body = build_openai_api_body(&request("gpt-4.1", &messages), &config());
        assert_eq!(phases(&body), ["-", "-"]);
    }

    #[test]
    fn the_long_cache_reaches_only_models_that_take_it() {
        let messages = [ConversationMessage::user_text("hi", 0)];
        let mut long = config();
        long.custom_params = Some(
            [(super::super::PROMPT_CACHE_TTL_PARAM.to_string(), json!("12h"))]
                .into_iter()
                .collect(),
        );

        let body = build_openai_api_body(&request("gpt-6.1-sol", &messages), &long);
        assert_eq!(body["prompt_cache_options"]["ttl"], "12h");
        // The setting itself never travels as a field.
        assert!(body.get("prompt_cache_ttl").is_none());

        // GPT-5.5 answers 400 to the whole object.
        let body = build_openai_api_body(&request("gpt-5.5", &messages), &long);
        assert!(body.get("prompt_cache_options").is_none());

        // The default 30 minutes needs no field at all.
        let body = build_openai_api_body(&request("gpt-6.1-sol", &messages), &config());
        assert!(body.get("prompt_cache_options").is_none());
    }

    #[test]
    fn gpt_6_never_gets_a_temperature() {
        let messages = [ConversationMessage::user_text("hi", 0)];
        let mut warm = config();
        warm.default_temperature = Some(0.7);
        let body = build_openai_api_body(&request("gpt-6-luna", &messages), &warm);
        assert!(body.get("temperature").is_none());
    }
}
