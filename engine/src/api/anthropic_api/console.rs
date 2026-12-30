//! The Anthropic account behind the API key: credit left, the monthly spend
//! cap, auto top-up, cache health. Read from the Claude Console with a pasted
//! Console session, because no API key can read the balance.
//!
//! ## Why a Console session
//!
//! Checked 2026-12-01 with an organisation-scoped Admin key: the Admin API
//! reports usage and cost, but has no endpoint for the remaining credit, and its
//! Spend Limits API is Claude Enterprise only (`organization_type_not_supported`
//! on a Console organisation). The Console page itself reads the balance from
//! `platform.claude.com/api/organizations/{org}/…` with the browser's
//! `sessionKey` cookie, and that cookie ALONE answers every read below (tested
//! with and without the binding cookies and client headers: same replies).
//!
//! ## Read-only, and rarely
//!
//! The session is the person's Console login, so it is used for GETs only and
//! never for anything that changes the account. One reading serves every
//! caller (the provider card and the context ring) for [`READ_GRACE`]; the
//! refresh button passes `force`, and even that waits [`FORCE_MIN_GAP`] since
//! the last read so a run of clicks is one request.
//!
//! ## It replaces itself
//!
//! If a reply carries a new `sessionKey` in `Set-Cookie`, the stored one is
//! swapped for it, so a rotated login keeps working without a paste. In five
//! reads on 2026-12-01 none was sent (only Cloudflare's `__cf_bm`), so the
//! ordinary end of a session is a 401/403, reported as [`ConsoleRead::Ended`].

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::paths;

const CONSOLE_ORIGIN: &str = "https://platform.claude.com";

/// What a browser sends; Cloudflare in front of the Console is calmer with it.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

/// How long one reading serves every caller before the Console is asked again.
const READ_GRACE: Duration = Duration::from_secs(5 * 60);

/// The shortest gap between two reads, even when refresh is pressed.
const FORCE_MIN_GAP: Duration = Duration::from_secs(10);

// ── Stored session ───────────────────────────────────────────────────────────

/// Aurora's own file, so snake_case. Holds a login: kept in `auth/`, never
/// sent anywhere but `platform.claude.com`, never returned to the window whole.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSession {
    session_key: String,
    org_uuid: String,
    org_name: String,
    /// RFC3339. Shown only; an ended session is found by being refused.
    saved_at: String,
}

fn session_file() -> PathBuf {
    paths::auth_dir().join("anthropic-console.json")
}

fn read_session() -> Option<StoredSession> {
    let raw = std::fs::read_to_string(session_file()).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_session(session: &StoredSession) -> Result<(), String> {
    let body = serde_json::to_string_pretty(session)
        .map_err(|e| format!("Could not save the Console session: {e}"))?;
    std::fs::write(session_file(), body)
        .map_err(|e| format!("Could not save the Console session: {e}"))
}

/// `…AgAA`: enough to tell two pastes apart, never enough to use.
fn key_hint(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

// ── What the window sees ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStatus {
    pub connected: bool,
    pub org_name: Option<String>,
    pub saved_at: Option<String>,
    pub key_hint: Option<String>,
}

/// One block of credit: the plan's monthly API credit, a promotion, or bought.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditGrant {
    pub name: String,
    pub remaining_cents: i64,
    pub granted_cents: i64,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoReload {
    pub enabled: bool,
    pub threshold_cents: i64,
    pub target_cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleAccount {
    pub org_name: String,
    pub currency: String,
    /// Everything spendable now.
    pub balance_cents: i64,
    /// Bought credit (outside any grant). Auto top-up watches only this.
    pub purchased_cents: i64,
    pub grants: Vec<CreditGrant>,
    /// The tier's monthly cap. `None` when the Console did not say.
    pub spend_cap_cents: Option<i64>,
    /// How many spend limits the person set themselves.
    pub own_limits: usize,
    pub month_spend_cents: Option<i64>,
    pub month_resets_at: Option<String>,
    pub auto_reload: Option<AutoReload>,
    /// `ok`, or Anthropic's own word for a cache problem.
    pub cache_status: Option<String>,
    pub cache_warning: bool,
    pub fetched_at_ms: i64,
}

/// A read's outcome. `Ended` and `NotConnected` are states, not errors: the
/// card answers both with the paste field, not red text.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ConsoleRead {
    Ready { account: ConsoleAccount },
    NotConnected,
    Ended,
}

// ── Cache ────────────────────────────────────────────────────────────────────

struct Cached {
    at: Instant,
    account: ConsoleAccount,
}

static CACHE: LazyLock<Mutex<Option<Cached>>> = LazyLock::new(|| Mutex::new(None));

fn cached(max_age: Duration) -> Option<ConsoleAccount> {
    let guard = CACHE.lock().ok()?;
    let entry = guard.as_ref()?;
    (entry.at.elapsed() < max_age).then(|| entry.account.clone())
}

fn store_cache(account: &ConsoleAccount) {
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some(Cached {
            at: Instant::now(),
            account: account.clone(),
        });
    }
}

fn clear_cache() {
    if let Ok(mut guard) = CACHE.lock() {
        *guard = None;
    }
}

// ── HTTP ─────────────────────────────────────────────────────────────────────

enum ReadError {
    Ended,
    Other(String),
}

fn client() -> Result<reqwest::Client, ReadError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| ReadError::Other(format!("Could not start the request: {e}")))
}

/// A `sessionKey` in a `Set-Cookie` value, if the reply rotated it.
fn rotated_session_key(set_cookie: &str) -> Option<String> {
    let first = set_cookie.split(';').next()?.trim();
    let value = first.strip_prefix("sessionKey=")?.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// GET one Console path with the session and return its JSON. A rotated
/// `sessionKey` is written back to `session` (the caller saves it).
async fn get_json(
    http: &reqwest::Client,
    session: &mut String,
    path: &str,
) -> Result<serde_json::Value, ReadError> {
    let response = http
        .get(format!("{CONSOLE_ORIGIN}{path}"))
        .header("accept", "application/json")
        .header("user-agent", USER_AGENT)
        .header("cookie", format!("sessionKey={session}"))
        .send()
        .await
        .map_err(|e| ReadError::Other(format!("Could not reach the Claude Console: {e}")))?;

    for value in response.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Some(next) = value.to_str().ok().and_then(rotated_session_key) {
            if next != *session {
                crate::logging::log_info("anthropic.console", "the Console rotated the session; saved the new one");
                *session = next;
            }
        }
    }

    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        // Cloudflare's own block is also a 403, but as an HTML page. Calling
        // that "session ended" would send someone to paste a working login.
        if text.trim_start().starts_with('<') && status.as_u16() == 403 {
            return Err(ReadError::Other(
                "The Claude Console's firewall refused the request. Try again in a minute."
                    .to_string(),
            ));
        }
        return Err(ReadError::Ended);
    }
    if !status.is_success() {
        return Err(ReadError::Other(format!("The Claude Console answered {status}.")));
    }
    serde_json::from_str(&text)
        .map_err(|e| ReadError::Other(format!("The Claude Console sent something unreadable: {e}")))
}

/// The organisation that holds API credit: the one with the `api` capability.
/// A Max subscriber also has a chat organisation, which has no balance.
fn pick_api_org(orgs: &serde_json::Value) -> Option<(String, String)> {
    let list = orgs.as_array()?;
    let has_api = |org: &serde_json::Value| {
        org.get("capabilities")
            .and_then(|c| c.as_array())
            .is_some_and(|caps| caps.iter().any(|c| c.as_str() == Some("api")))
    };
    let org = list.iter().find(|o| has_api(o))?;
    let uuid = org.get("uuid")?.as_str()?.to_string();
    let name = org
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("Anthropic")
        .to_string();
    Some((uuid, name))
}

fn cents(value: Option<&serde_json::Value>) -> Option<i64> {
    value.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
}

/// One credit block, from either `promo_tranches[]` or `tranches[]`.
fn read_grant(raw: &serde_json::Value, fallback_name: &str) -> Option<CreditGrant> {
    let remaining = cents(raw.get("remaining_amount_minor_units"))
        .or_else(|| cents(raw.pointer("/remaining/credits/amount_minor")))?;
    Some(CreditGrant {
        name: raw
            .get("name")
            .and_then(|n| n.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(fallback_name)
            .to_string(),
        remaining_cents: remaining,
        granted_cents: cents(raw.get("granted_amount_minor_units"))
            .or_else(|| cents(raw.pointer("/granted/credits/amount_minor")))
            .unwrap_or(remaining),
        // The date the Console itself shows (`shown_expires_at`, 25 Dec on the
        // live account) before the hard cut-off (`expires_at`, 28 Dec), so the
        // card and the Billing page never disagree.
        expires_at: ["shown_expires_at", "expires_at"]
            .iter()
            .find_map(|k| raw.get(*k).and_then(|v| v.as_str()))
            .map(str::to_string),
    })
}

/// Everything the account card and the ring show, from five Console replies.
/// Only the credit read is required; the rest leave their field empty.
fn build_account(
    org_name: &str,
    credits: &serde_json::Value,
    limits: Option<&serde_json::Value>,
    spend: Option<&serde_json::Value>,
    reload: Option<&serde_json::Value>,
    cache: Option<&serde_json::Value>,
) -> ConsoleAccount {
    let mut grants = Vec::new();
    for raw in credits
        .get("promo_tranches")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        grants.extend(read_grant(raw, "Promotional credit"));
    }
    for raw in credits
        .get("tranches")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        grants.extend(read_grant(raw, "Credit"));
    }
    let cache_status = cache
        .and_then(|c| c.get("status"))
        .and_then(|s| s.as_str())
        .map(str::to_string);
    let cache_warning = cache.is_some_and(|c| {
        ["low_hit_rate", "regression"]
            .iter()
            .any(|k| c.get(*k).is_some_and(|v| !v.is_null()))
    });
    ConsoleAccount {
        org_name: org_name.to_string(),
        currency: credits
            .get("currency")
            .and_then(|v| v.as_str())
            .unwrap_or("USD")
            .to_string(),
        balance_cents: cents(credits.get("amount")).unwrap_or(0),
        purchased_cents: cents(credits.get("amount_without_scoped_credits")).unwrap_or(0),
        grants,
        // `enforced_limit_usd` is in CENTS despite the name: 50000 for the
        // Start tier, whose documented cap is $500.
        spend_cap_cents: limits.and_then(|l| cents(l.get("enforced_limit_usd"))),
        own_limits: limits
            .and_then(|l| l.get("spend_limits"))
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len),
        month_spend_cents: spend.and_then(|s| cents(s.get("amount"))),
        month_resets_at: spend
            .and_then(|s| s.get("resets_at"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        auto_reload: reload.map(|r| AutoReload {
            enabled: r.get("status").and_then(|s| s.as_str()) == Some("enabled"),
            threshold_cents: cents(r.get("threshold_amount")).unwrap_or(0),
            target_cents: cents(r.get("target_amount")).unwrap_or(0),
        }),
        cache_status,
        cache_warning,
        fetched_at_ms: chrono::Utc::now().timestamp_millis(),
    }
}

async fn read_account(stored: &mut StoredSession) -> Result<ConsoleAccount, ReadError> {
    let http = client()?;
    let base = format!("/api/organizations/{}", stored.org_uuid);
    let mut key = stored.session_key.clone();
    let credits = get_json(&http, &mut key, &format!("{base}/prepaid/credits")).await?;
    // Best-effort: a card with the balance and no cap is still worth drawing.
    // Sequential, so a rotated key from one reply is the one the next sends.
    let limits = get_json(&http, &mut key, &format!("{base}/spend_limits")).await.ok();
    let spend = get_json(&http, &mut key, &format!("{base}/current_spend")).await.ok();
    let reload = get_json(&http, &mut key, &format!("{base}/prepaid/auto_recharge")).await.ok();
    let cache = get_json(&http, &mut key, &format!("{base}/prompt_cache_status")).await.ok();
    if key != stored.session_key {
        stored.session_key = key;
        if let Err(e) = write_session(stored) {
            crate::logging::log_error("anthropic.console", &e);
        }
    }
    Ok(build_account(
        &stored.org_name,
        &credits,
        limits.as_ref(),
        spend.as_ref(),
        reload.as_ref(),
        cache.as_ref(),
    ))
}

// ── Commands ─────────────────────────────────────────────────────────────────

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn anthropic_console_status() -> Result<ConsoleStatus, String> {
    Ok(match read_session() {
        Some(s) => ConsoleStatus {
            connected: true,
            org_name: Some(s.org_name),
            saved_at: Some(s.saved_at),
            key_hint: Some(key_hint(&s.session_key)),
        },
        None => ConsoleStatus {
            connected: false,
            org_name: None,
            saved_at: None,
            key_hint: None,
        },
    })
}

/// Check a pasted `sessionKey` against the Console and keep it.
///
/// Proven before it is saved: a key that cannot list the organisations would
/// make a card that says "connected" over an account it cannot read.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn anthropic_console_connect(session_key: String) -> Result<ConsoleStatus, String> {
    let mut key = session_key.trim().trim_start_matches("sessionKey=").trim().to_string();
    if key.is_empty() {
        return Err("Paste the sessionKey value from the Claude Console's cookies.".to_string());
    }
    let http = client().map_err(read_error_text)?;
    let orgs = get_json(&http, &mut key, "/api/organizations")
        .await
        .map_err(|e| match e {
            ReadError::Ended => "The Console did not accept this sessionKey. Copy it again \
                                 from platform.claude.com (DevTools → Application → Cookies)."
                .to_string(),
            ReadError::Other(text) => text,
        })?;
    let (org_uuid, org_name) = pick_api_org(&orgs).ok_or_else(|| {
        "This login has no Console organisation with API access, so there is no \
         balance to read."
            .to_string()
    })?;
    let stored = StoredSession {
        session_key: key,
        org_uuid,
        org_name,
        saved_at: chrono::Utc::now().to_rfc3339(),
    };
    write_session(&stored)?;
    clear_cache();
    anthropic_console_status().await
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn anthropic_console_disconnect() -> Result<(), String> {
    clear_cache();
    match std::fs::remove_file(session_file()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove the Console session: {e}")),
    }
}

fn read_error_text(e: ReadError) -> String {
    match e {
        ReadError::Ended => "The Console session has ended.".to_string(),
        ReadError::Other(text) => text,
    }
}

/// The account, from the shared reading when it is fresh enough.
///
/// `force` is the refresh button: it skips the five-minute grace but not the
/// ten-second floor.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn anthropic_console_account(force: Option<bool>) -> Result<ConsoleRead, String> {
    let Some(mut stored) = read_session() else {
        return Ok(ConsoleRead::NotConnected);
    };
    let max_age = if force.unwrap_or(false) { FORCE_MIN_GAP } else { READ_GRACE };
    if let Some(account) = cached(max_age) {
        return Ok(ConsoleRead::Ready { account });
    }
    match read_account(&mut stored).await {
        Ok(account) => {
            // One line per real Console read, so "it reads rarely" can be
            // checked in aurora.log rather than taken on trust.
            crate::logging::log_info(
                "anthropic.console",
                &format!(
                    "read the account ({}): {} cents left",
                    if force.unwrap_or(false) { "refresh" } else { "grace expired" },
                    account.balance_cents
                ),
            );
            store_cache(&account);
            Ok(ConsoleRead::Ready { account })
        }
        Err(ReadError::Ended) => {
            clear_cache();
            crate::logging::log_info("anthropic.console", "the Console session ended (401/403)");
            Ok(ConsoleRead::Ended)
        }
        Err(ReadError::Other(text)) => {
            crate::logging::log_error("anthropic.console", &text);
            Err(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_api_org_is_picked_over_the_chat_org() {
        // The live `/api/organizations` reply, names made up, ids shortened.
        let orgs = json!([
            {"uuid": "9d4e", "name": "someone's Organization", "capabilities": ["claude_max", "chat"]},
            {"uuid": "1dea", "name": "Example Labs", "capabilities": ["api", "customer_terms:standard"]}
        ]);
        assert_eq!(pick_api_org(&orgs), Some(("1dea".to_string(), "Example Labs".to_string())));
        assert_eq!(pick_api_org(&json!([{"uuid": "x", "capabilities": ["chat"]}])), None);
    }

    #[test]
    fn the_live_replies_read_as_the_console_shows_them() {
        // The shapes of a live account's replies, 2026-12-01; name and amounts made up.
        let credits = json!({
            "amount": 4200, "currency": "USD", "amount_without_scoped_credits": 0, "tranches": [],
            "promo_tranches": [{
                "remaining_amount_minor_units": 4199, "currency": "USD",
                "expires_at": "2026-12-28T00:00:00Z", "shown_expires_at": "2026-12-25T08:43:24Z",
                "granted_amount_minor_units": 10000,
                "name": "API credit (Max)"
            }]
        });
        let limits = json!({"spend_limits": [], "enforced_limit_usd": 50000});
        let spend = json!({"amount": 0, "resets_at": "2027-01-01T00:00:00Z"});
        let reload = json!({"status": "disabled", "target_amount": 1500, "threshold_amount": 500});
        let cache = json!({"status": "ok", "low_hit_rate": null, "regression": null});

        let a = build_account("Example Labs", &credits, Some(&limits), Some(&spend), Some(&reload), Some(&cache));
        assert_eq!(a.balance_cents, 4200);
        assert_eq!(a.purchased_cents, 0);
        assert_eq!(
            a.grants,
            vec![CreditGrant {
                name: "API credit (Max)".to_string(),
                remaining_cents: 4199,
                granted_cents: 10000,
                expires_at: Some("2026-12-25T08:43:24Z".to_string()),
            }]
        );
        assert_eq!(a.spend_cap_cents, Some(50000));
        assert_eq!(a.own_limits, 0);
        assert_eq!(a.month_spend_cents, Some(0));
        assert_eq!(a.month_resets_at.as_deref(), Some("2027-01-01T00:00:00Z"));
        assert_eq!(
            a.auto_reload,
            Some(AutoReload { enabled: false, threshold_cents: 500, target_cents: 1500 })
        );
        assert_eq!(a.cache_status.as_deref(), Some("ok"));
        assert!(!a.cache_warning);
    }

    #[test]
    fn only_the_credit_read_is_required() {
        let a = build_account("Org", &json!({"amount": 120}), None, None, None, None);
        assert_eq!(a.balance_cents, 120);
        assert_eq!(a.spend_cap_cents, None);
        assert_eq!(a.auto_reload, None);
    }

    #[test]
    fn a_cache_problem_is_flagged() {
        let cache = json!({"status": "warning", "low_hit_rate": {"rate": 0.1}, "regression": null});
        let a = build_account("Org", &json!({"amount": 1}), None, None, None, Some(&cache));
        assert!(a.cache_warning);
    }

    #[test]
    fn a_rotated_session_key_is_read_from_set_cookie() {
        assert_eq!(
            rotated_session_key("sessionKey=sk-ant-sid-NEW; Path=/; HttpOnly; Secure"),
            Some("sk-ant-sid-NEW".to_string())
        );
        assert_eq!(rotated_session_key("__cf_bm=abc; HttpOnly"), None);
        assert_eq!(rotated_session_key("sessionKey=; Max-Age=0"), None);
    }

    #[test]
    fn the_hint_never_shows_the_whole_key() {
        assert_eq!(key_hint("sk-ant-sid01-abcdefAgAA"), "…AgAA");
    }

    /// The real reads against a real Console, in memory only: nothing is
    /// saved unless the Console rotates the key. Run with
    /// `ANTHROPIC_CONSOLE_SESSION=<sessionKey> cargo test --lib live_console -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs a live Console session"]
    async fn live_console_reads_the_account() {
        let Ok(mut key) = std::env::var("ANTHROPIC_CONSOLE_SESSION") else {
            panic!("set ANTHROPIC_CONSOLE_SESSION");
        };
        let http = client().unwrap_or_else(|_| panic!("client"));
        let orgs = match get_json(&http, &mut key, "/api/organizations").await {
            Ok(v) => v,
            Err(e) => panic!("organizations: {}", read_error_text(e)),
        };
        let (org_uuid, org_name) = pick_api_org(&orgs).expect("an api org");
        let mut stored = StoredSession {
            session_key: key,
            org_uuid,
            org_name,
            saved_at: String::new(),
        };
        let original = stored.session_key.clone();
        let account = match read_account(&mut stored).await {
            Ok(a) => a,
            Err(e) => panic!("account: {}", read_error_text(e)),
        };
        assert_eq!(stored.session_key, original, "the Console rotated the key during the test");
        println!("{account:#?}");
        assert!(account.spend_cap_cents.is_some());
    }
}
