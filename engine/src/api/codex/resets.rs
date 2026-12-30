//! Usage-limit resets on a ChatGPT plan: the credits an account holds, and
//! spending one.
//!
//! OpenAI grants these from time to time ("Thanks for using Codex! You've been
//! granted one free rate limit reset"). Spending one restores the plan's
//! windows at once. Until this module the only place to do that was the Codex
//! app, so an account that hit its limit while Aurora was using it stayed
//! spent until the user opened another program.
//!
//! Two calls, both read out of the Codex desktop app's own bundle (26.1013,
//! `app.asar`) and checked against the live backend on 2026-11-13:
//!
//! - `GET /wham/rate-limit-reset-credits` →
//!   `{credits: [{id, title, description, status, reset_type, expires_at,
//!   is_supported_by_plan, …}], available_count, history_enabled, …}`
//! - `POST /wham/rate-limit-reset-credits/consume` with
//!   `{credit_id, redeem_request_id}` → `{code, credit?}`, where `code` is
//!   `reset`, `already_redeemed`, `no_credit` or `nothing_to_reset`.
//!
//! `redeem_request_id` is the caller's own id for one attempt. The app keeps
//! it across a retry after a dropped connection, so a request that did land
//! answers `already_redeemed` instead of spending a second credit; the window
//! passes its id in for the same reason.
//!
//! The count shown before anything is opened comes with the usage reading
//! (`usage::CodexResetCount`). Parsing is defensive for the same reason the
//! usage parser is: none of this is documented.

use serde::Serialize;
use serde_json::{json, Value};

use super::auth::{self, CodexAccess};
use super::{CODEX_BACKEND_BASE, CODEX_ORIGINATOR, CODEX_USER_AGENT};

const CREDITS_PATH: &str = "/wham/rate-limit-reset-credits";

/// One reset the account holds or has held.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodexResetCredit {
    pub id: String,
    /// The backend's name for it ("Full reset").
    pub title: Option<String>,
    /// Why it was granted, in the backend's words.
    pub description: Option<String>,
    /// Unix millis. A credit past this is gone.
    pub expires_at_ms: Option<i64>,
    /// False for a credit the account's current plan cannot spend.
    pub supported_by_plan: bool,
}

/// The resets an account can spend now, soonest to expire first.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodexResetCredits {
    pub credits: Vec<CodexResetCredit>,
}

/// What the backend said to one spend.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodexResetOutcome {
    /// The limits were restored (now, or by this same attempt earlier).
    pub reset: bool,
    /// The backend's code, kept for the log and for a code not known here.
    pub code: String,
    /// One sentence for the card.
    pub message: String,
}

async fn access_for(account_id: Option<&str>) -> Result<CodexAccess, String> {
    match account_id {
        Some(id) => auth::fresh_access_for(id, false).await,
        None => auth::fresh_access(false).await,
    }
}

fn request(access: &CodexAccess, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
    let mut request = reqwest::Client::new()
        .request(method, format!("{CODEX_BACKEND_BASE}{path}"))
        .bearer_auth(&access.access_token)
        .header("User-Agent", CODEX_USER_AGENT)
        .header("originator", CODEX_ORIGINATOR)
        .header("Accept", "application/json");
    if let Some(account_id) = &access.account_id {
        request = request.header("ChatGPT-Account-Id", account_id);
    }
    request
}

async fn read_json(response: reqwest::Response, what: &str) -> Result<Value, String> {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "{what} failed (HTTP {status}): {}",
            body.chars().take(160).collect::<String>()
        ));
    }
    serde_json::from_str(&body).map_err(|err| format!("{what}: the answer was not JSON: {err}"))
}

/// The resets `account_id` (or the account serving requests) can spend now.
pub async fn list(account_id: Option<&str>) -> Result<CodexResetCredits, String> {
    let access = access_for(account_id).await?;
    let response = request(&access, reqwest::Method::GET, CREDITS_PATH)
        .send()
        .await
        .map_err(|err| format!("Couldn't load usage resets: {err}"))?;
    let value = read_json(response, "Loading usage resets").await?;
    Ok(parse_credits(&value, chrono::Utc::now().timestamp_millis()))
}

/// Spend one reset. On success everything held about the account's usage is
/// dropped, and its "spent" mark is cleared, so the next request uses it.
pub async fn consume(
    account_id: Option<&str>,
    credit_id: &str,
    redeem_request_id: &str,
) -> Result<CodexResetOutcome, String> {
    let access = access_for(account_id).await?;
    let response = request(&access, reqwest::Method::POST, &format!("{CREDITS_PATH}/consume"))
        .json(&json!({ "credit_id": credit_id, "redeem_request_id": redeem_request_id }))
        .send()
        .await
        .map_err(|err| format!("Couldn't reach ChatGPT to use the reset: {err}"))?;
    let value = read_json(response, "Using the reset").await?;
    let outcome = outcome_of(&value);
    crate::logging::log_info(
        "codex.resets",
        &format!(
            "spend answered `{}` for account {}",
            outcome.code,
            access.account_id.as_deref().unwrap_or("(main)")
        ),
    );
    if outcome.reset {
        super::usage::forget(access.account_id.as_deref());
        if let Some(id) = access.account_id.clone() {
            // Aurora may have set this account aside as spent; it no longer is.
            let cleared = tokio::task::spawn_blocking(move || super::accounts::clear_exhausted(&id))
                .await
                .map_err(|err| err.to_string())
                .and_then(|result| result);
            if let Err(err) = cleared {
                crate::logging::log_warn(
                    "codex.resets",
                    &format!("the reset worked, but the account is still marked spent: {err}"),
                );
            }
        }
    }
    Ok(outcome)
}

/// The credits worth offering: not used, not expired, spendable on this plan.
/// Soonest to expire first, so the one about to lapse is the one offered.
pub(crate) fn parse_credits(root: &Value, now_ms: i64) -> CodexResetCredits {
    let mut credits: Vec<CodexResetCredit> = root
        .get("credits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|credit| credit.get("status").and_then(Value::as_str) == Some("available"))
        .filter_map(|credit| {
            let text = |key: &str| {
                credit
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            };
            Some(CodexResetCredit {
                id: text("id")?,
                title: text("title"),
                description: text("description"),
                expires_at_ms: credit
                    .get("expires_at")
                    .and_then(Value::as_str)
                    .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                    .map(|at| at.timestamp_millis()),
                // Absent means the backend did not say; only an explicit
                // `false` rules a credit out.
                supported_by_plan: credit
                    .get("is_supported_by_plan")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            })
        })
        .filter(|credit| credit.supported_by_plan)
        .filter(|credit| credit.expires_at_ms.is_none_or(|at| at > now_ms))
        .collect();
    credits.sort_by_key(|credit| credit.expires_at_ms.unwrap_or(i64::MAX));
    CodexResetCredits { credits }
}

/// The backend's code as an outcome the card can state. The sentences are the
/// Codex app's own for the same codes.
pub(crate) fn outcome_of(root: &Value) -> CodexResetOutcome {
    let code = root
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let (reset, message) = match code.as_str() {
        "reset" => (true, "Usage limits reset.".to_string()),
        "already_redeemed" => (false, "This reset was already used.".to_string()),
        "no_credit" => (false, "No resets are available.".to_string()),
        "nothing_to_reset" => (false, "Your usage does not need a reset right now.".to_string()),
        other => (false, format!("ChatGPT did not reset the limits ({other}).")),
    };
    CodexResetOutcome { reset, code, message }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live list of 2026-11-13, ids shortened.
    fn live_list() -> Value {
        json!({
            "credits": [
                {
                    "id": "RateLimitResetCredit_b", "reset_type": "codex_rate_limits",
                    "is_supported_by_plan": true, "status": "available",
                    "expires_at": "2026-12-01T23:05:06.666954Z", "redeemed_at": null,
                    "title": "Full reset",
                    "description": "Thanks for using Codex! You've been granted one free rate limit reset."
                },
                {
                    "id": "RateLimitResetCredit_a", "reset_type": "codex_rate_limits",
                    "is_supported_by_plan": true, "status": "available",
                    "expires_at": "2026-11-30T20:34:54.027400Z", "redeemed_at": null,
                    "title": "Full reset", "description": ""
                }
            ],
            "available_count": 2, "history_enabled": true
        })
    }

    #[test]
    fn lists_what_can_be_spent_soonest_to_expire_first() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-13T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        let parsed = parse_credits(&live_list(), now);
        let ids: Vec<&str> = parsed.credits.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["RateLimitResetCredit_a", "RateLimitResetCredit_b"]);
        assert_eq!(parsed.credits[0].title.as_deref(), Some("Full reset"));
        assert_eq!(parsed.credits[0].description, None, "an empty description is none");
        assert_eq!(
            parsed.credits[0].expires_at_ms,
            Some(
                chrono::DateTime::parse_from_rfc3339("2026-11-30T20:34:54.027400Z")
                    .unwrap()
                    .timestamp_millis()
            )
        );
    }

    #[test]
    fn leaves_out_what_cannot_be_spent() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        let mut list = live_list();
        let credits = list["credits"].as_array_mut().unwrap();
        credits.push(json!({"id": "used", "status": "redeemed", "title": "Full reset"}));
        credits.push(json!({"id": "other-plan", "status": "available", "is_supported_by_plan": false}));
        credits.push(json!({"status": "available", "title": "no id"}));
        let parsed = parse_credits(&list, now);
        // `_a` expired on 30 November; `_b` is the only one left to offer.
        let ids: Vec<&str> = parsed.credits.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["RateLimitResetCredit_b"]);
        assert!(parse_credits(&json!({}), now).credits.is_empty());
    }

    #[test]
    fn states_each_answer_the_backend_gives() {
        let reset = outcome_of(&json!({"code": "reset", "credit": {"id": "x"}}));
        assert!(reset.reset);
        assert_eq!(reset.message, "Usage limits reset.");
        for (code, sentence) in [
            ("already_redeemed", "This reset was already used."),
            ("no_credit", "No resets are available."),
            ("nothing_to_reset", "Your usage does not need a reset right now."),
        ] {
            let outcome = outcome_of(&json!({ "code": code }));
            assert!(!outcome.reset, "{code}");
            assert_eq!(outcome.message, sentence);
        }
        // A code this build has not seen is reported, never read as success.
        let unknown = outcome_of(&json!({"code": "plan_not_eligible"}));
        assert!(!unknown.reset);
        assert!(unknown.message.contains("plan_not_eligible"), "{}", unknown.message);
        assert_eq!(outcome_of(&json!({})).code, "unknown");
    }
}
