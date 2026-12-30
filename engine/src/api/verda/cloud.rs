//! Verda's Cloud API (`api.verda.com/v1`) and the inference key check.
//!
//! Every call here is a read, except [`enable_model`]. Shapes are from the
//! live spec (`https://api.verda.com/v1/openapi.json`, read 2026-11-16) and
//! from real answers on the user's accounts the same day:
//!
//! - `GET /balance` → `{"amount": 83.97999, "currency": "usd"}`
//! - `GET /inference/subscriptions/status` → `{"status": "active",
//!   "is_manual_suspend": false, "suspend_reason": null, "public_comment":
//!   null, "has_minimum_balance": true}`
//! - `GET /inference/subscriptions` → `[{model_code, service_tier, …}]`
//! - `GET /inference/rate-limits` → `{"tier": 1, "rate_limits": [{model_code,
//!   service_tier, rpm, tpm}]}`
//! - `GET /inference/usage` → `{rows: [...], totals: {requests, input_tokens,
//!   cache_read_tokens, output_tokens}, range}` (last 30 days by default)
//! - `GET /inference/models` → `{data: [{code, name, status,
//!   accept_new_subscriptions, pricing: {input, cache_read, output}, …}]}`,
//!   prices per token as decimal strings.
//! - `GET /inference/api-keys` → `[{id, label, masked_key: "dc_710c...8507",
//!   created_at}]`
//! - `GET /inference/tiers` → `[{tier, rate_limits: [...]}]`, every tier
//!
//! Writes, each one the user asks for on the card: [`enable_model`],
//! [`disable_model`], [`create_key`] and [`delete_key`]. Creating a key was
//! tried live on 2026-11-28: `201` with the full key once (`dc_`, 259 chars),
//! usable at once; deleting it answered `204` and dropped it from the list,
//! but the deleted key still answered `/v1/models` right after.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;

use super::{CLOUD_BASE, INFERENCE_BASE, SERVICE_TIER};

const TIMEOUT: Duration = Duration::from_secs(20);

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

// ---------------------------------------------------------------------------
// Sign-in
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

/// Tokens by Client ID. They live 590 s; reusing one saves a sign-in on every
/// refresh of the card.
static TOKENS: Mutex<Option<HashMap<String, CachedToken>>> = Mutex::new(None);

/// Who the token says the account is.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub email: Option<String>,
    pub project_id: Option<String>,
}

/// The claims are read for display only; nothing here trusts them.
fn identity_from_token(token: &str) -> Identity {
    use base64::Engine;
    let claims = token
        .split('.')
        .nth(1)
        .and_then(|part| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let text = |key: &str| {
        claims
            .as_ref()
            .and_then(|c| c.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    };
    Identity {
        email: text("email"),
        project_id: text("project_id"),
    }
}

/// A Cloud API token for this Client ID, from the cache or a fresh sign-in.
pub async fn token(client_id: &str, client_secret: &str) -> Result<(String, Identity), String> {
    if let Some(cached) = TOKENS
        .lock()
        .get_or_insert_with(HashMap::new)
        .get(client_id)
        .filter(|t| t.expires_at > Instant::now())
        .cloned()
    {
        let identity = identity_from_token(&cached.access_token);
        return Ok((cached.access_token, identity));
    }

    let response = http()
        .post(format!("{CLOUD_BASE}/oauth2/token"))
        .json(&serde_json::json!({
            "grant_type": "client_credentials",
            "client_id": client_id,
            "client_secret": client_secret,
        }))
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda to sign in: {err}"))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let said = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no reason given");
        return Err(if status.as_u16() == 401 {
            format!("Verda did not accept this Client ID and Secret ({said}).")
        } else {
            format!("Verda refused the sign-in: HTTP {} ({said}).", status.as_u16())
        });
    }
    let access_token = body
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or("Verda's sign-in answer had no token.")?
        .to_string();
    let lifetime = body.get("expires_in").and_then(Value::as_u64).unwrap_or(300);
    // Renew a little early so a token never expires between the check and
    // the request.
    let expires_at = Instant::now() + Duration::from_secs(lifetime.saturating_sub(30).max(30));
    TOKENS.lock().get_or_insert_with(HashMap::new).insert(
        client_id.to_string(),
        CachedToken {
            access_token: access_token.clone(),
            expires_at,
        },
    );
    let identity = identity_from_token(&access_token);
    Ok((access_token, identity))
}

/// Drop a cached token (after the credentials changed).
pub fn forget_token(client_id: &str) {
    if let Some(map) = TOKENS.lock().as_mut() {
        map.remove(client_id);
    }
}

async fn get(token: &str, path: &str) -> Result<Value, String> {
    let response = http()
        .get(format!("{CLOUD_BASE}{path}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda: {err}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Verda answered {path} with HTTP {}: {}",
            status.as_u16(),
            text.chars().take(200).collect::<String>()
        ));
    }
    serde_json::from_str(&text).map_err(|err| format!("Verda's answer to {path} was not JSON: {err}"))
}

// ---------------------------------------------------------------------------
// What the card shows
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub amount: f64,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InferenceStatus {
    /// `active` or `suspended`.
    pub status: String,
    pub has_minimum_balance: bool,
    pub suspend_reason: Option<String>,
    pub public_comment: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimit {
    pub model: String,
    pub rpm: Option<u64>,
    pub tpm: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub requests: u64,
    pub input_tokens: u64,
    pub cache_read_tokens: u64,
    pub output_tokens: u64,
}

/// Everything the Cloud API says about one account. Each part is read on its
/// own: one route failing does not blank the others.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudOverview {
    pub balance: Option<Balance>,
    pub status: Option<InferenceStatus>,
    /// Model codes turned on for the project (`standard` tier).
    pub models_on: Option<Vec<String>>,
    pub quota_tier: Option<u64>,
    pub rate_limits: Vec<RateLimit>,
    /// The last 30 days, Verda's default range.
    pub usage: Option<UsageTotals>,
    /// The project's chat keys, masked by Verda.
    pub api_keys: Option<Vec<ApiKey>>,
    /// The first part that failed, said plainly.
    pub error: Option<String>,
}

/// One chat key of a project, as Verda lists it. The full key is never
/// listed; Verda sends it once, when the key is made.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKey {
    pub id: String,
    pub label: String,
    /// `dc_710c...8507`: the first and last few characters.
    pub masked_key: String,
    pub created_at: String,
    /// Set by the overview: this is the key Aurora holds for the account.
    pub used_by_aurora: bool,
}

/// One quota tier and the limits it gives each model.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    pub tier: u64,
    pub rate_limits: Vec<RateLimit>,
}

/// Whether Verda's masked form (`dc_710c...8507`) is this full key. Both ends
/// must match; a mask with no `...` never matches.
pub fn masked_matches(masked: &str, key: &str) -> bool {
    let key = key.trim();
    match masked.split_once("...") {
        Some((head, tail)) if !head.is_empty() && !tail.is_empty() => {
            key.len() > head.len() + tail.len() && key.starts_with(head) && key.ends_with(tail)
        }
        _ => false,
    }
}

fn parse_api_keys(v: &Value) -> Option<Vec<ApiKey>> {
    let rows = v.as_array()?;
    Some(
        rows.iter()
            .filter_map(|r| {
                let text = |key: &str| r.get(key).and_then(Value::as_str).map(str::to_string);
                Some(ApiKey {
                    id: text("id")?,
                    label: text("label").unwrap_or_default(),
                    masked_key: text("masked_key")?,
                    created_at: text("created_at").unwrap_or_default(),
                    used_by_aurora: false,
                })
            })
            .collect(),
    )
}

fn parse_tiers(v: &Value) -> Vec<Tier> {
    v.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(Tier {
                        tier: r.get("tier")?.as_u64()?,
                        rate_limits: parse_rate_limits(r).1,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_balance(v: &Value) -> Option<Balance> {
    Some(Balance {
        amount: v.get("amount")?.as_f64()?,
        currency: v.get("currency")?.as_str()?.to_string(),
    })
}

fn parse_status(v: &Value) -> Option<InferenceStatus> {
    let text = |key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    };
    Some(InferenceStatus {
        status: text("status")?,
        has_minimum_balance: v.get("has_minimum_balance").and_then(Value::as_bool).unwrap_or(true),
        suspend_reason: text("suspend_reason"),
        public_comment: text("public_comment"),
    })
}

fn parse_models_on(v: &Value) -> Option<Vec<String>> {
    let rows = v.as_array()?;
    Some(
        rows.iter()
            .filter(|r| {
                r.get("service_tier").and_then(Value::as_str).unwrap_or(SERVICE_TIER) == SERVICE_TIER
            })
            .filter_map(|r| r.get("model_code").and_then(Value::as_str).map(str::to_string))
            .collect(),
    )
}

fn parse_rate_limits(v: &Value) -> (Option<u64>, Vec<RateLimit>) {
    let tier = v.get("tier").and_then(Value::as_u64);
    let limits = v
        .get("rate_limits")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|r| {
                    r.get("service_tier").and_then(Value::as_str).unwrap_or(SERVICE_TIER)
                        == SERVICE_TIER
                })
                .filter_map(|r| {
                    Some(RateLimit {
                        model: r.get("model_code")?.as_str()?.to_string(),
                        rpm: r.get("rpm").and_then(Value::as_u64),
                        tpm: r.get("tpm").and_then(Value::as_u64),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (tier, limits)
}

fn parse_usage(v: &Value) -> Option<UsageTotals> {
    let t = v.get("totals")?;
    let n = |key: &str| t.get(key).and_then(Value::as_u64).unwrap_or(0);
    Some(UsageTotals {
        requests: n("requests"),
        input_tokens: n("input_tokens"),
        cache_read_tokens: n("cache_read_tokens"),
        output_tokens: n("output_tokens"),
    })
}

/// Read everything the card shows for one account. The six reads run at
/// once; serially the card would wait six round trips per account.
pub async fn overview(token: &str) -> CloudOverview {
    let (balance, status, subs, limits, usage, keys) = tokio::join!(
        get(token, "/balance"),
        get(token, "/inference/subscriptions/status"),
        get(token, "/inference/subscriptions"),
        get(token, "/inference/rate-limits"),
        get(token, "/inference/usage"),
        get(token, "/inference/api-keys"),
    );
    let mut out = CloudOverview::default();
    let mut first_error: Option<String> = None;
    let mut note = |e: String| {
        if first_error.is_none() {
            first_error = Some(e);
        }
    };
    match balance {
        Ok(v) => out.balance = parse_balance(&v),
        Err(e) => note(e),
    }
    match status {
        Ok(v) => out.status = parse_status(&v),
        Err(e) => note(e),
    }
    match subs {
        Ok(v) => out.models_on = parse_models_on(&v),
        Err(e) => note(e),
    }
    match limits {
        Ok(v) => {
            let (tier, rows) = parse_rate_limits(&v);
            out.quota_tier = tier;
            out.rate_limits = rows;
        }
        Err(e) => note(e),
    }
    match usage {
        Ok(v) => out.usage = parse_usage(&v),
        Err(e) => note(e),
    }
    match keys {
        Ok(v) => out.api_keys = parse_api_keys(&v),
        Err(e) => note(e),
    }
    out.error = first_error;
    out
}

/// The project's chat keys alone.
pub async fn api_keys(token: &str) -> Result<Vec<ApiKey>, String> {
    parse_api_keys(&get(token, "/inference/api-keys").await?)
        .ok_or_else(|| "Verda's key list was not a list.".to_string())
}

/// The limits of every quota tier. Read once per card refresh.
pub async fn tiers(token: &str) -> Result<Vec<Tier>, String> {
    Ok(parse_tiers(&get(token, "/inference/tiers").await?))
}

/// One model in Verda's catalogue.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    pub code: String,
    pub name: String,
    /// `available`, or whatever Verda says otherwise.
    pub status: String,
    /// `false` = "Out of capacity": not open to new projects right now.
    pub accepts_new: bool,
    /// USD per 1M tokens.
    pub input_per_mtok: Option<f64>,
    pub cache_read_per_mtok: Option<f64>,
    pub output_per_mtok: Option<f64>,
    pub deprecation_date: Option<String>,
    pub replacement_code: Option<String>,
}

/// A per-token price string (`"0.00000015"`) as dollars per 1M tokens.
fn per_mtok(v: Option<&Value>) -> Option<f64> {
    let raw = v?;
    let per_token = raw
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| raw.as_f64())?;
    // Round off float noise (0.15000000000000002) at 6 decimals.
    Some((per_token * 1_000_000.0 * 1e6).round() / 1e6)
}

fn parse_catalog(v: &Value) -> Vec<CatalogModel> {
    v.get("data")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let code = r.get("code")?.as_str()?.to_string();
                    let text = |key: &str| {
                        r.get(key)
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .filter(|s| !s.is_empty())
                    };
                    let pricing = r.get("pricing");
                    Some(CatalogModel {
                        name: text("name").unwrap_or_else(|| code.clone()),
                        status: text("status").unwrap_or_else(|| "available".into()),
                        accepts_new: r
                            .get("accept_new_subscriptions")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                        input_per_mtok: per_mtok(pricing.and_then(|p| p.get("input"))),
                        cache_read_per_mtok: per_mtok(pricing.and_then(|p| p.get("cache_read"))),
                        output_per_mtok: per_mtok(pricing.and_then(|p| p.get("output"))),
                        deprecation_date: text("deprecation_date"),
                        replacement_code: text("replacement_code"),
                        code,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub async fn catalog(token: &str) -> Result<Vec<CatalogModel>, String> {
    Ok(parse_catalog(&get(token, "/inference/models").await?))
}

/// Turn a model on for the account's project. Verda needs at least $1 in the
/// project; it says why when it refuses (`insufficient_balance`,
/// `model_out_of_capacity`).
pub async fn enable_model(token: &str, model_code: &str) -> Result<(), String> {
    let response = http()
        .put(format!(
            "{CLOUD_BASE}/inference/subscriptions/{model_code}/{SERVICE_TIER}"
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda: {err}"))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let (code, said) = refusal(response).await;
    Err(match code.as_str() {
        "insufficient_balance" | "insufficient_funds" => {
            "Verda needs at least $1 in this account before a model can be turned on.".into()
        }
        "model_out_of_capacity" => {
            "This model is full right now and not open to new projects. Try again later.".into()
        }
        _ => refused_text("did not turn the model on", status.as_u16(), &said),
    })
}

/// Turn a model off for the account's project. A model that was already off
/// (`404`) counts as done.
pub async fn disable_model(token: &str, model_code: &str) -> Result<(), String> {
    let response = http()
        .delete(format!(
            "{CLOUD_BASE}/inference/subscriptions/{model_code}/{SERVICE_TIER}"
        ))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda: {err}"))?;
    let status = response.status();
    if status.is_success() || status.as_u16() == 404 {
        return Ok(());
    }
    let (_, said) = refusal(response).await;
    Err(refused_text("did not turn the model off", status.as_u16(), &said))
}

/// A new chat key, with the full key Verda sends only this once.
pub struct CreatedKey {
    pub key: String,
    pub masked_key: String,
}

pub async fn create_key(token: &str, label: &str) -> Result<CreatedKey, String> {
    let response = http()
        .post(format!("{CLOUD_BASE}/inference/api-keys"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "label": label }))
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        let (_, said) = refusal(response).await;
        return Err(refused_text("did not make a chat key", status.as_u16(), &said));
    }
    let body: Value = response
        .json()
        .await
        .map_err(|err| format!("Verda's answer to the new key was not JSON: {err}"))?;
    let text = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
    let key = text("key")
        .filter(|k| !k.trim().is_empty())
        .ok_or("Verda made the key but did not send it back. Delete it in Verda and try again.")?;
    Ok(CreatedKey {
        masked_key: text("masked_key").unwrap_or_default(),
        key,
    })
}

/// Delete a chat key. A key that is already gone (`404`) counts as done.
pub async fn delete_key(token: &str, key_id: &str) -> Result<(), String> {
    if key_id.is_empty() || !key_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("That key id is not one Verda would give.".into());
    }
    let response = http()
        .delete(format!("{CLOUD_BASE}/inference/api-keys/{key_id}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| format!("Could not reach Verda: {err}"))?;
    let status = response.status();
    if status.is_success() || status.as_u16() == 404 {
        return Ok(());
    }
    let (_, said) = refusal(response).await;
    Err(refused_text("did not delete the key", status.as_u16(), &said))
}

/// The error code and message of a refusal, in either of Verda's two shapes
/// (`{error: {code, message}}` on inference, `{code, message}` on the Cloud API).
async fn refusal(response: reqwest::Response) -> (String, String) {
    let body: Value = response.json().await.unwrap_or(Value::Null);
    error_parts(&body)
}

fn error_parts(body: &Value) -> (String, String) {
    let pick = |a: &str, b: &str| {
        body.pointer(a)
            .or_else(|| body.get(b))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    (pick("/error/code", "code"), pick("/error/message", "message"))
}

fn refused_text(what: &str, status: u16, said: &str) -> String {
    if said.is_empty() {
        format!("Verda {what}: HTTP {status}.")
    } else {
        format!("Verda {what}: HTTP {status} ({said}).")
    }
}

// ---------------------------------------------------------------------------
// The inference key
// ---------------------------------------------------------------------------

/// What `GET inference.verda.com/v1/models` says about a key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCheck {
    pub ok: bool,
    /// The model ids the key's project can call.
    pub models: Vec<String>,
    pub error: Option<String>,
    /// Verda's error code when refused: `tenant_suspended` means the whole
    /// project is stopped, not that the key is wrong.
    pub code: Option<String>,
}

pub async fn check_key(key: &str) -> KeyCheck {
    let result = http()
        .get(format!("{INFERENCE_BASE}/models"))
        .bearer_auth(key)
        .send()
        .await;
    let response = match result {
        Ok(r) => r,
        Err(err) => {
            return KeyCheck {
                ok: false,
                models: Vec::new(),
                error: Some(format!("Could not reach Verda: {err}")),
                code: None,
            }
        }
    };
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let (code, said) = error_parts(&body);
        return KeyCheck {
            ok: false,
            models: Vec::new(),
            error: Some(key_refusal_text(status.as_u16(), &code, &said)),
            code: Some(code).filter(|c| !c.is_empty()),
        };
    }
    let models = body
        .get("data")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    KeyCheck {
        ok: true,
        models,
        error: None,
        code: None,
    }
}

/// Why Verda refused a key, by its real cause. A suspended project refuses
/// every key it has, so the key itself is not the problem then.
fn key_refusal_text(status: u16, code: &str, said: &str) -> String {
    match (status, code) {
        (_, "tenant_suspended") => {
            "Verda suspended this account's project, so it refuses every key it has.".into()
        }
        (401, _) => "Verda did not accept this chat key. It may have been deleted.".into(),
        _ if !said.is_empty() => format!("Verda refused this chat key: {said} (HTTP {status})."),
        _ => format!("Verda answered HTTP {status} for this chat key."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prices_become_dollars_per_million_tokens() {
        assert_eq!(per_mtok(Some(&json!("0.00000015"))), Some(0.15));
        assert_eq!(per_mtok(Some(&json!("0.000000006"))), Some(0.006));
        assert_eq!(per_mtok(Some(&json!("0.00001"))), Some(10.0));
        assert_eq!(per_mtok(None), None);
    }

    #[test]
    fn reads_the_real_catalogue_shape() {
        let v = json!({"data":[{"code":"deepseek-4-1-flash-1017","name":"DeepSeek V4.1 Flash 1017","status":"available","accept_new_subscriptions":true,"pricing":{"cache_read":"0.000000006","input":"0.00000015","output":"0.0000006"}}]});
        let models = parse_catalog(&v);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].output_per_mtok, Some(0.6));
        assert!(models[0].accepts_new);
    }

    #[test]
    fn reads_the_real_status_and_limits_shapes() {
        let status = parse_status(&json!({"status":"active","is_manual_suspend":false,"suspend_reason":null,"public_comment":null,"has_minimum_balance":true})).unwrap();
        assert_eq!(status.status, "active");
        assert!(status.suspend_reason.is_none());
        let (tier, limits) = parse_rate_limits(&json!({"tier":1,"rate_limits":[{"model_code":"kimi-k3-1-pro","service_tier":"standard","rpm":40,"tpm":3000000,"max_enqueued_tokens":null}]}));
        assert_eq!(tier, Some(1));
        assert_eq!(limits[0].rpm, Some(40));
    }

    #[test]
    fn an_empty_subscription_list_means_no_models_on() {
        assert_eq!(parse_models_on(&json!([])), Some(vec![]));
        let on = parse_models_on(&json!([{"model_code":"kimi-k3-1-pro","service_tier":"standard"},{"model_code":"x","service_tier":"batch"}])).unwrap();
        assert_eq!(on, vec!["kimi-k3-1-pro".to_string()]);
    }

    #[test]
    fn a_masked_key_matches_only_its_own_full_key() {
        let key = format!("dc_710c{}8507", "a".repeat(250));
        assert!(masked_matches("dc_710c...8507", &key));
        assert!(!masked_matches("dc_710c...8508", &key));
        assert!(!masked_matches("dc_8e62...8507", &key));
        assert!(!masked_matches("dc_710c8507", &key));
        assert!(!masked_matches("...8507", &key));
        assert!(!masked_matches("dc_710c...8507", "dc_710c8507"));
    }

    #[test]
    fn reads_the_real_key_list_and_tier_shapes() {
        let keys = parse_api_keys(&json!([{"id":"1227974952734130177","label":"inference-key-2026-11-16-14:43","masked_key":"dc_710c...8507","created_at":"2026-11-16T08:43:35.551Z"},{"id":"x","label":"","masked_key":"dc_2e04...caf0","created_at":"2026-02-09"}])).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].masked_key, "dc_710c...8507");
        assert!(!keys[0].used_by_aurora);
        let tiers = parse_tiers(&json!([{"tier":1,"rate_limits":[{"model_code":"kimi-k3-1-pro","service_tier":"standard","rpm":60,"tpm":3000000}]},{"tier":2,"rate_limits":[{"model_code":"kimi-k3-1-pro","service_tier":"standard","rpm":150,"tpm":6000000}]}]));
        assert_eq!(tiers.len(), 2);
        assert_eq!(tiers[1].rate_limits[0].rpm, Some(150));
    }

    #[test]
    fn a_suspended_project_is_not_called_a_bad_key() {
        let (code, said) = error_parts(&json!({"error":{"type":"permission_error","code":"tenant_suspended","message":"project is suspended"}}));
        assert_eq!(code, "tenant_suspended");
        let text = key_refusal_text(403, &code, &said);
        assert!(text.contains("suspended"), "{text}");
        assert!(!text.contains("did not accept"), "{text}");
        assert!(key_refusal_text(401, "", "").contains("did not accept"));
        assert_eq!(error_parts(&json!({"code":"insufficient_balance","message":"low"})).0, "insufficient_balance");
    }

    #[test]
    fn identity_is_read_from_the_token_claims() {
        use base64::Engine;
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(br#"{"email":"someone@example.com","project_id":"p1"}"#);
        let id = identity_from_token(&format!("h.{claims}.s"));
        assert_eq!(id.email.as_deref(), Some("someone@example.com"));
        assert_eq!(id.project_id.as_deref(), Some("p1"));
        assert!(identity_from_token("not-a-jwt").email.is_none());
    }
}
