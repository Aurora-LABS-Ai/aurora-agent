//! Which Verda refusals move a request to another account, and for how long
//! the refused account sits out.
//!
//! The table is Verda's own (`docs.verda.com/inference/openai-compatibility`,
//! "Errors"), read 2026-11-16:
//!
//! | Status | Code | Meaning | Here |
//! |---|---|---|---|
//! | 401 | `invalid_api_key` | key missing, wrong or deleted | account out until its key is changed or a refresh accepts it |
//! | 402 | — | balance too low, inference paused | account out 30 min, or until a refresh shows it active |
//! | 403 | `subscription_required` | model not turned on for the project | that MODEL out on that account, 30 min or until a refresh shows it on |
//! | 403 | `model_access_denied` | project may not use this model | that model out, 30 min |
//! | 403 | `tenant_suspended` | inference suspended for the project | account out 30 min |
//! | 429 | `rate_limit_exceeded` | minute limit reached, or model busy | that model out for `Retry-After` (60 s without one) |
//! | 5xx | — | Verda's side | retried once on the same account, then that model out 5 min |
//! | 400 / 404 / 413 | — | the request itself | **never** moves: every account would refuse it the same way |
//!
//! Rate limits are per project and per model ("each model is counted
//! separately and projects don't share limits"), which is why a 429 benches a
//! model and not the account, and why moving to another account gets round it.

use serde::{Deserialize, Serialize};

/// Why an account (or one of its models) is sitting out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// 402: the project balance is too low and inference is paused.
    NoBalance,
    /// 403 `subscription_required`: the model is not turned on.
    ModelOff,
    /// 403 `model_access_denied`: the project may not use this model.
    ModelDenied,
    /// 403 `tenant_suspended` (or an unexplained 403): inference is suspended.
    Suspended,
    /// 401: the inference key is wrong or was deleted.
    KeyRejected,
    /// 429: the minute's requests or tokens are used up.
    RateLimited,
    /// 5xx: a temporary problem on Verda's side.
    Unavailable,
}

impl Reason {
    /// The words the chat's retry line and the card use. Plain, and about the
    /// account rather than about HTTP.
    pub fn describe(self) -> &'static str {
        match self {
            Reason::NoBalance => "is out of balance",
            Reason::ModelOff => "does not have this model turned on",
            Reason::ModelDenied => "may not use this model",
            Reason::Suspended => "has inference suspended",
            Reason::KeyRejected => "had its inference key refused",
            Reason::RateLimited => "reached its per-minute limit",
            Reason::Unavailable => "is not answering right now",
        }
    }
}

/// What a refusal costs the account that received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub reason: Reason,
    /// `true` when only the requested model sits out; `false` for the whole
    /// account.
    pub model_only: bool,
    /// How long it sits out. `None` = until the user changes the key or a
    /// refresh from the card shows it can serve again.
    pub sit_out_secs: Option<u64>,
}

const HALF_HOUR: u64 = 30 * 60;
const FIVE_MINUTES: u64 = 5 * 60;
/// Verda's limits "reset at the start of every minute".
const RATE_LIMIT_FALLBACK: u64 = 60;

/// `error.code` from Verda's OpenAI-shaped error body, when there is one.
pub fn error_code(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .pointer("/error/code")
        .and_then(|c| c.as_str())
        .map(str::to_string)
}

/// `error.message`, for the log and the card.
pub fn error_message(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .pointer("/error/message")
        .and_then(|c| c.as_str())
        .map(str::to_string)
}

/// Whether this refusal should move the request to another account.
///
/// `None` means it should not: the request is at fault, and another account
/// would refuse it identically. 5xx is returned as a decision here; the
/// adapter retries the same account once before acting on it.
pub fn classify(status: u16, body: &str, retry_after_secs: Option<u64>) -> Option<Decision> {
    let code = error_code(body);
    let code = code.as_deref().unwrap_or("");
    match status {
        401 => Some(Decision {
            reason: Reason::KeyRejected,
            model_only: false,
            sit_out_secs: None,
        }),
        402 => Some(Decision {
            reason: Reason::NoBalance,
            model_only: false,
            sit_out_secs: Some(HALF_HOUR),
        }),
        403 => Some(match code {
            "subscription_required" => Decision {
                reason: Reason::ModelOff,
                model_only: true,
                sit_out_secs: Some(HALF_HOUR),
            },
            "model_access_denied" => Decision {
                reason: Reason::ModelDenied,
                model_only: true,
                sit_out_secs: Some(HALF_HOUR),
            },
            // `tenant_suspended`, and any 403 Verda did not explain: a
            // refusal of the project rather than of one request.
            _ => Decision {
                reason: Reason::Suspended,
                model_only: false,
                sit_out_secs: Some(HALF_HOUR),
            },
        }),
        429 => Some(Decision {
            reason: Reason::RateLimited,
            model_only: true,
            sit_out_secs: Some(retry_after_secs.filter(|s| *s > 0).unwrap_or(RATE_LIMIT_FALLBACK)),
        }),
        500..=599 => Some(Decision {
            reason: Reason::Unavailable,
            model_only: true,
            sit_out_secs: Some(FIVE_MINUTES),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(code: &str) -> String {
        format!(r#"{{"error":{{"type":"x","code":"{code}","message":"m"}}}}"#)
    }

    #[test]
    fn request_faults_never_move_the_request() {
        for status in [400, 404, 413, 422] {
            assert_eq!(
                classify(status, &body("invalid_request"), None),
                None,
                "HTTP {status} would be refused by every account alike"
            );
        }
    }

    #[test]
    fn an_empty_balance_benches_the_whole_account() {
        let d = classify(402, "", None).unwrap();
        assert_eq!(d.reason, Reason::NoBalance);
        assert!(!d.model_only);
        assert_eq!(d.sit_out_secs, Some(HALF_HOUR));
    }

    /// The case seen live on 2026-11-16: a key whose project had Kimi but not
    /// DeepSeek. Only DeepSeek may leave that account; Kimi still runs there.
    #[test]
    fn a_model_that_is_not_turned_on_benches_only_that_model() {
        let d = classify(403, &body("subscription_required"), None).unwrap();
        assert_eq!(d.reason, Reason::ModelOff);
        assert!(d.model_only);
    }

    #[test]
    fn a_suspended_project_benches_the_whole_account() {
        let d = classify(403, &body("tenant_suspended"), None).unwrap();
        assert_eq!(d.reason, Reason::Suspended);
        assert!(!d.model_only);
        let unexplained = classify(403, "<html>forbidden</html>", None).unwrap();
        assert_eq!(unexplained.reason, Reason::Suspended);
    }

    #[test]
    fn a_rejected_key_sits_out_until_the_user_acts() {
        let d = classify(401, &body("invalid_api_key"), None).unwrap();
        assert_eq!(d.reason, Reason::KeyRejected);
        assert_eq!(d.sit_out_secs, None);
    }

    #[test]
    fn a_rate_limit_waits_exactly_what_verda_asked() {
        assert_eq!(classify(429, "", Some(7)).unwrap().sit_out_secs, Some(7));
        assert_eq!(
            classify(429, "", None).unwrap().sit_out_secs,
            Some(RATE_LIMIT_FALLBACK),
            "the minute window resets on its own"
        );
        assert!(classify(429, "", None).unwrap().model_only);
    }

    #[test]
    fn verda_trouble_benches_the_model_briefly() {
        let d = classify(503, "", None).unwrap();
        assert_eq!(d.reason, Reason::Unavailable);
        assert_eq!(d.sit_out_secs, Some(FIVE_MINUTES));
    }

    #[test]
    fn error_code_reads_verdas_body() {
        let raw = r#"{"error":{"type":"permission_error","code":"subscription_required","message":"this project is not subscribed to model \"deepseek-4-1-flash-1017\" at service tier \"standard\"","request_id":"01a1","retry_after_s":null}}"#;
        assert_eq!(error_code(raw).as_deref(), Some("subscription_required"));
        assert!(error_message(raw).unwrap().starts_with("this project is not subscribed"));
        assert_eq!(error_code("not json"), None);
    }
}
