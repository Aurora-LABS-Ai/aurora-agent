//! The models an OpenAI API key can chat with.
//!
//! OpenAI's `/v1/models` lists everything the key can reach — 96 ids on
//! 2026-11-07, among them embeddings, voice, transcription, image models,
//! moderation and a dated snapshot beside nearly every model. Offered as-is,
//! the "find models" list is mostly ids that answer 400 to a chat request.
//! This keeps the ones the Responses API can hold a conversation with.

use serde::Deserialize;

const LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Debug, Deserialize)]
struct ModelsPage {
    #[serde(default)]
    data: Vec<WireModel>,
}

#[derive(Debug, Deserialize)]
struct WireModel {
    id: Option<String>,
}

/// `(id, display name)` for every chat model the key can see. OpenAI publishes
/// no display names, so the second half is always `None`.
pub async fn list_models(base_url: &str, api_key: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("Paste an OpenAI API key first. Create one at platform.openai.com.".into());
    }
    let url = crate::api::provider_models::models_url(base_url);
    let client = reqwest::Client::builder()
        .timeout(LIST_TIMEOUT)
        .build()
        .map_err(|e| format!("Could not start the request: {e}"))?;
    let response = client
        .get(&url)
        .bearer_auth(key)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|err| {
            if err.is_timeout() {
                format!("OpenAI's model list did not answer within {}s.", LIST_TIMEOUT.as_secs())
            } else {
                format!("Could not reach OpenAI's model list: {err}")
            }
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(explain(status, &body));
    }
    let models = chat_models(&body)?;
    if models.is_empty() {
        return Err("OpenAI listed no chat models for this key. Add models by id instead.".into());
    }
    Ok(models.into_iter().map(|id| (id, None)).collect())
}

/// The chat-capable ids in a `/v1/models` body.
fn chat_models(body: &str) -> Result<Vec<String>, String> {
    let page: ModelsPage = serde_json::from_str(body)
        .map_err(|_| "OpenAI answered, but not with a model list Aurora could read.".to_string())?;
    Ok(page
        .data
        .into_iter()
        .filter_map(|m| m.id.map(|id| id.trim().to_string()))
        .filter(|id| is_chat_model(id))
        .collect())
}

/// Can this id hold a conversation on the Responses API?
fn is_chat_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let family = ["gpt-", "o3", "o4", "chat-latest"]
        .iter()
        .any(|prefix| id.starts_with(prefix));
    // Same model under a date: the plain id already covers it.
    let dated = id
        .rsplit('-')
        .take(3)
        .collect::<Vec<_>>()
        .iter()
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        && id.matches('-').count() >= 3;
    const NOT_CHAT: [&str; 12] = [
        "image", "audio", "realtime", "transcribe", "tts", "search", "embedding", "live",
        "moderation", "translate", "whisper", "oss",
    ];
    family && !dated && !NOT_CHAT.iter().any(|word| id.contains(word))
}

/// A failed list, as a sentence naming the next action.
fn explain(status: reqwest::StatusCode, body: &str) -> String {
    // OpenAI's error envelope: `{"error":{"message":…,"type":…,"code":…}}`.
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(str::to_string))
        .unwrap_or_default();
    let said = if message.is_empty() {
        String::new()
    } else {
        format!(" OpenAI said: {message}")
    };
    match status.as_u16() {
        401 | 403 => format!("OpenAI rejected the API key ({status}). Check the key on this row.{said}"),
        429 => format!("Rate-limited by OpenAI ({status}). Try again shortly.{said}"),
        _ => format!("OpenAI's model list answered {status}.{said}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chat_models_survive() {
        let body = r#"{"object":"list","data":[
            {"id":"gpt-6.1-sol"},{"id":"gpt-6-astra"},{"id":"gpt-5.5"},
            {"id":"gpt-5.5-2026-04-23"},{"id":"gpt-5.4-mini-2026-03-17"},{"id":"o3"},
            {"id":"gpt-image-2.6-flare"},{"id":"chatgpt-image-latest"},{"id":"gpt-realtime-2"},
            {"id":"text-embedding-3-small"},{"id":"gpt-4o-mini-transcribe"},{"id":"whisper-1"},
            {"id":"gpt-5-search-api"},{"id":"omni-moderation-latest"},{"id":"gpt-oss-120b"},
            {"id":"chat-latest"}]}"#;
        assert_eq!(
            chat_models(body).unwrap(),
            ["gpt-6.1-sol", "gpt-6-astra", "gpt-5.5", "o3", "chat-latest"]
        );
    }

    #[test]
    fn a_rejected_key_says_so_with_openais_reason() {
        let text = explain(
            reqwest::StatusCode::UNAUTHORIZED,
            r#"{"error":{"message":"Incorrect API key provided","type":"invalid_request_error"}}"#,
        );
        assert!(text.contains("rejected the API key"), "{text}");
        assert!(text.contains("Incorrect API key provided"), "{text}");
    }
}
