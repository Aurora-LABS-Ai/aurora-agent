//! OpenAI's own Images API — the built-in OpenAI image row.
//!
//! The endpoints are the ones [`ImageApiFormat::OpenaiImages`] already speaks
//! (`/images/generations` as JSON, `/images/edits` as multipart with the source
//! as a file part), and both were measured against OpenAI on 2026-11-07 in
//! Aurora's exact shape. What this adds is the part only OpenAI's GPT Image
//! models accept, which a reseller speaking the same shape may answer with 400:
//!
//! - `quality` — the call's own choice, else the row's default. Left unset,
//!   OpenAI picks `auto`, which measured `high`: 4,160 output tokens for a
//!   1024x1024 picture against 824 at `low`, about five times the price.
//! - `background` — `transparent` or `opaque`.
//! - `output_format` — `png`, `webp` or `jpeg`.
//!
//! Never `response_format`: GPT Image models always return `b64_json` and
//! answer 400 to the field.
//!
//! [`ImageApiFormat::OpenaiImages`]: super::config::ImageApiFormat::OpenaiImages

use serde_json::{json, Map, Value};

use super::config::{ImageApiFormat, ImagePictureDefaults, ImageProviderConfig};
use super::wire::{EditSource, GenerationCall, Multipart, RequestBody};

/// The language-provider row whose key this image row uses: the built-in
/// OpenAI row (`openai-responses` is its id; its type is `openai-api`).
pub const KEY_PROVIDER_ID: &str = "openai-responses";

/// The key a request on `provider` is sent with.
///
/// OpenAI's own image row has no key field. Like the ChatGPT row borrowing the
/// Codex sign-in, it uses the key the person already pasted under Providers →
/// OpenAI, read at the moment of the call, so a new key there is used at once
/// and nothing is copied into a second place to go stale. A key typed on the
/// image row itself (an older settings file) still wins. Every other format
/// uses its own row's key, unchanged.
pub fn key_for(provider: &ImageProviderConfig) -> Result<String, String> {
    let own = provider.api_key();
    if provider.api_format != ImageApiFormat::OpenaiApi || !own.is_empty() {
        return Ok(own.to_string());
    }
    let db = crate::db::Database::open_headless()
        .map_err(|e| format!("Aurora could not open its settings to read the OpenAI key ({e:?})."))?;
    let row = db
        .settings()
        .get_provider(KEY_PROVIDER_ID)
        .map_err(|e| format!("Aurora could not read the OpenAI provider ({e:?})."))?;
    let key = row.map(|r| r.api_key.trim().to_string()).unwrap_or_default();
    if key.is_empty() {
        return Err("No OpenAI API key yet. Paste one under Settings → Providers → OpenAI; \
                    the OpenAI image provider uses the same key."
            .into());
    }
    Ok(key)
}

/// The settings this request carries, call first, then the row.
fn options<'a>(call: &GenerationCall<'a>, defaults: &'a ImagePictureDefaults) -> Vec<(&'static str, &'a str)> {
    let pick = |value: Option<&'a str>| value.map(str::trim).filter(|v| !v.is_empty());
    let mut out = Vec::new();
    if let Some(quality) = pick(call.quality).or_else(|| pick(defaults.quality.as_deref())) {
        out.push(("quality", quality));
    }
    if let Some(background) = pick(defaults.background.as_deref()) {
        out.push(("background", background));
    }
    if let Some(format) = pick(defaults.output_format.as_deref()) {
        out.push(("output_format", format));
    }
    if let Some(size) = pick(call.size) {
        out.push(("size", size));
    }
    out
}

/// The JSON body of a generation.
#[must_use]
pub fn generation_body(call: GenerationCall<'_>, defaults: &ImagePictureDefaults) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(call.model));
    body.insert("prompt".into(), json!(call.prompt));
    body.insert("n".into(), json!(1));
    for (key, value) in options(&call, defaults) {
        body.insert(key.into(), Value::String(value.to_string()));
    }
    Value::Object(body)
}

/// The multipart body of an edit: the same fields as form fields, the source
/// picture as the `image` file part.
#[must_use]
pub fn edit_body(
    call: GenerationCall<'_>,
    source: EditSource<'_>,
    defaults: &ImagePictureDefaults,
) -> RequestBody {
    let mut form = Multipart::new();
    form.text("model", call.model);
    form.text("prompt", call.prompt);
    form.text("n", "1");
    for (key, value) in options(&call, defaults) {
        form.text(key, value);
    }
    form.file("image", source.file_name, source.media_type, source.bytes);
    let (content_type, bytes) = form.finish();
    RequestBody::Multipart { content_type, bytes }
}

/// Is `quality` one OpenAI's GPT Image models take? `xhigh` and `max` are GPT
/// Image 2.5 only; OpenAI says so itself if another model is asked.
#[must_use]
pub fn is_quality(value: &str) -> bool {
    matches!(value, "auto" | "low" | "medium" | "high" | "xhigh" | "max")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(quality: Option<&'static str>) -> GenerationCall<'static> {
        GenerationCall {
            model: "gpt-image-2.6-flare",
            prompt: "a red paper boat",
            size: Some("1024x1024"),
            format: None,
            quality,
        }
    }

    fn row(quality: Option<&str>) -> ImagePictureDefaults {
        ImagePictureDefaults {
            quality: quality.map(str::to_string),
            background: Some("transparent".into()),
            output_format: Some("webp".into()),
        }
    }

    #[test]
    fn the_row_default_is_sent_and_the_call_overrides_it() {
        let body = generation_body(call(None), &row(Some("medium")));
        assert_eq!(body["quality"], "medium");
        assert_eq!(body["background"], "transparent");
        assert_eq!(body["output_format"], "webp");
        assert_eq!(body["size"], "1024x1024");
        assert!(body.get("response_format").is_none(), "GPT Image answers 400 to it");

        let body = generation_body(call(Some("high")), &row(Some("medium")));
        assert_eq!(body["quality"], "high");
    }

    #[test]
    fn nothing_set_sends_nothing() {
        let body = generation_body(
            GenerationCall { size: None, ..call(None) },
            &ImagePictureDefaults::default(),
        );
        assert_eq!(body, json!({"model": "gpt-image-2.6-flare", "prompt": "a red paper boat", "n": 1}));
    }

    #[test]
    fn an_edit_carries_the_same_settings_as_form_fields() {
        let source = EditSource {
            bytes: b"PNG",
            media_type: "image/png",
            file_name: "001-generated.png",
            remote_url: None,
        };
        let RequestBody::Multipart { content_type, bytes } =
            edit_body(call(Some("low")), source, &row(None))
        else {
            panic!("an OpenAI edit is multipart");
        };
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let text = String::from_utf8_lossy(&bytes);
        for field in ["name=\"quality\"\r\n\r\nlow", "name=\"background\"\r\n\r\ntransparent",
                      "name=\"output_format\"\r\n\r\nwebp", "name=\"image\"; filename=\"001-generated.png\""] {
            assert!(text.contains(field), "missing {field}");
        }
    }

    #[test]
    fn qualities() {
        assert!(is_quality("low"));
        assert!(is_quality("max"));
        assert!(!is_quality("hd"));
    }
}
