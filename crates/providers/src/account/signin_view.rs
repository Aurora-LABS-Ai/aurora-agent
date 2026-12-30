//! What a signed-in subscription's answers say: one shape for every provider
//! with accounts. Plain Rust (`ClaudeCodeProviderCard`, `CodexUsageCard`,
//! `CursorProviderCard`, `AntigravityProviderCard`).

use chrono::{DateTime, Utc};
use serde_json::Value;

pub use super::signin_gemini::{not_offered, notices, picker_tile};
use super::signin_gemini::{antigravity_tiles, gemini_windows};
use super::view::{ago, duration, Meter, Tile};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ClaudeCode,
    Codex,
    Cursor,
    Antigravity,
}

#[derive(Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub detail: String,
    /// Antigravity: this account's own week and 5 hours.
    pub meters: Vec<Meter>,
    pub main: bool,
    /// Codex: usage resets this account holds, when it is not the one in use
    /// (that one's are on the card, under its meters).
    pub resets: u64,
    /// Codex: set aside after a refused turn, until its window resets or the
    /// person says it is available again.
    pub spent: bool,
}

/// Antigravity's groups other than Gemini: one line, their meters behind Show.
#[derive(Debug, PartialEq)]
pub struct Other {
    pub line: String,
    pub meters: Vec<Meter>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Figures {
    pub plan: Option<String>,
    pub badge: Option<&'static str>,
    pub meters: Vec<Meter>,
    pub notes: Vec<String>,
    pub others: Vec<Other>,
    /// Antigravity: AI credits and saved resets.
    pub tiles: Vec<Tile>,
    /// `Updated 3m ago`.
    pub updated: Option<String>,
}

impl Kind {
    pub fn of(provider_type: Option<&str>) -> Option<Kind> {
        match provider_type? {
            "claude-code" => Some(Kind::ClaudeCode),
            "codex" => Some(Kind::Codex),
            "cursor" => Some(Kind::Cursor),
            "antigravity" => Some(Kind::Antigravity),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "Claude Code",
            Kind::Codex => "Codex",
            Kind::Cursor => "Cursor",
            Kind::Antigravity => "Antigravity",
        }
    }

    pub fn status(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "claude_code_auth_status",
            Kind::Codex => "codex_auth_status",
            Kind::Cursor => "cursor_auth_status",
            Kind::Antigravity => "antigravity_auth_status",
        }
    }

    pub fn usage(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "claude_code_usage_get",
            Kind::Codex => "codex_usage_get",
            Kind::Cursor => "cursor_usage_get",
            Kind::Antigravity => "antigravity_quota_get",
        }
    }

    pub fn accounts(self) -> Option<&'static str> {
        match self {
            Kind::ClaudeCode => Some("claude_code_accounts_list"),
            Kind::Codex => Some("codex_accounts_list"),
            Kind::Antigravity => Some("antigravity_accounts_list"),
            Kind::Cursor => None,
        }
    }

    /// `(command, argument name)` for making an account the one chats use.
    pub fn set_main(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::ClaudeCode => Some(("claude_code_account_set_main", "id")),
            Kind::Codex => Some(("codex_account_set_main", "accountId")),
            Kind::Antigravity => Some(("antigravity_account_set_main", "id")),
            Kind::Cursor => None,
        }
    }

    pub fn remove(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::ClaudeCode => Some(("claude_code_account_remove", "id")),
            Kind::Codex => Some(("codex_account_remove", "accountId")),
            Kind::Antigravity => Some(("antigravity_account_remove", "id")),
            Kind::Cursor => None,
        }
    }

    /// Copies the account another program on this PC is signed in to.
    pub fn import(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::ClaudeCode => Some(("claude_code_account_import_cli", "Import from Claude Code")),
            Kind::Codex => Some(("codex_account_import_cli", "Import from Codex CLI")),
            Kind::Antigravity => Some((
                "antigravity_account_import_ide",
                "Import from Antigravity IDE",
            )),
            Kind::Cursor => None,
        }
    }

    pub fn sign_out(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "claude_code_auth_logout",
            Kind::Codex => "codex_auth_logout",
            Kind::Cursor => "cursor_auth_sign_out",
            Kind::Antigravity => "antigravity_auth_logout",
        }
    }

    pub fn website(self) -> (&'static str, &'static str) {
        match self {
            Kind::ClaudeCode => (
                "Open your Claude usage page",
                "https://claude.ai/settings/usage",
            ),
            Kind::Codex => (
                "Open your ChatGPT usage page",
                "https://chatgpt.com/codex/settings/usage",
            ),
            Kind::Cursor => ("Open your Cursor dashboard", "https://cursor.com/dashboard"),
            Kind::Antigravity => ("Open Antigravity", "https://antigravity.google"),
        }
    }

    pub fn signed_out(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "Use your Claude plan. Sign in, then paste the code back here.",
            Kind::Codex => "Use your ChatGPT plan. Sign in, or import it from the Codex CLI.",
            Kind::Cursor => "Sign in to use the models in your Cursor plan.",
            Kind::Antigravity => "Use your Antigravity plan. Sign in, or import it from Antigravity.",
        }
    }
}

pub(super) fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// `max_5x` → `Max 5x`.
pub fn plan_label(plan: &str) -> Option<String> {
    let words: Vec<String> = plan
        .split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub(super) fn percent_meter(label: &str, used: f64, resets_in: Option<i64>) -> Meter {
    let used = used.clamp(0.0, 100.0);
    let mut meta = format!("{}% used", used.round());
    match resets_in {
        Some(s) if s <= 0 => meta.push_str(" · resets now"),
        Some(s) => meta.push_str(&format!(" · resets in {}", duration(s))),
        None => {}
    }
    Meter {
        label: label.into(),
        used: Some((used / 100.0) as f32),
        meta,
    }
}

/// How long the Cursor session lasts, from its status.
pub fn session_line(status: &Value) -> Option<String> {
    let mut words = Vec::new();
    let until = status["expiresAt"]
        .as_str()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .or_else(|| {
            status["expiresAt"]
                .as_i64()
                .and_then(DateTime::from_timestamp_millis)
                .map(|at| at.fixed_offset())
        });
    if let Some(at) = until {
        words.push(format!("Session valid until {}", at.format("%-d %b %Y")));
    }
    if status["hasRefreshToken"] == true {
        words.push("Renews automatically".to_string());
    }
    (!words.is_empty()).then(|| words.join(" · "))
}

/// A Codex account's credit balance, in the service's own words.
fn credits(value: &Value) -> Option<String> {
    if value["hasCredits"] != true {
        return None;
    }
    if value["unlimited"] == true {
        return Some("Unlimited".into());
    }
    text(&value["balance"]).map(str::to_string)
}

/// "1,240 credits across 3 of 4 accounts": the total says how many it covers.
pub fn credit_summary(list: &Value) -> Option<String> {
    let rows: Vec<&Value> = list["accounts"].as_array()?.iter().collect();
    let total = rows.len();
    let read: Vec<&Value> = rows
        .iter()
        .map(|r| &r["usage"]["credits"])
        .filter(|c| c["hasCredits"] == true)
        .collect();
    let unlimited = read.iter().any(|c| c["unlimited"] == true);
    let balances: Vec<f64> = read
        .iter()
        .filter_map(|c| c["balance"].as_str()?.replace(',', "").parse().ok())
        .collect();
    let sum: f64 = balances.iter().sum();
    Some(match (balances.is_empty(), unlimited) {
        (true, true) => "Unlimited credits".into(),
        (true, false) => return None,
        (false, true) => format!("{sum:.0} credits + unlimited on one account"),
        (false, false) if balances.len() < total => {
            format!("{sum:.0} credits across {} of {total} accounts", balances.len())
        }
        (false, false) if total == 1 => format!("{sum:.0} credits"),
        (false, false) => format!("{sum:.0} credits across {total} accounts"),
    })
}

fn updated(at: &Value, now: DateTime<Utc>) -> Option<String> {
    let at = at.as_i64()?;
    Some(format!("Updated {} ago", ago(at, now.timestamp_millis())))
}

/// The plan and its windows from the usage answer.
pub fn figures(kind: Kind, usage: &Value, now: DateTime<Utc>) -> Figures {
    let mut out = Figures {
        updated: updated(&usage["fetchedAtMs"], now),
        ..Figures::default()
    };
    let window = |out: &mut Figures, label: &str, w: &Value| {
        if let Some(used) = w["usedPercent"].as_f64() {
            out.meters
                .push(percent_meter(label, used, w["resetsInSeconds"].as_i64()));
        }
    };
    match kind {
        Kind::ClaudeCode => {
            out.plan = text(&usage["plan"]).and_then(plan_label);
            window(&mut out, "5-hour", &usage["fiveHour"]);
            window(&mut out, "Weekly", &usage["sevenDay"]);
            window(&mut out, "Weekly · Opus", &usage["sevenDayOpus"]);
            window(&mut out, "Weekly · Sonnet", &usage["sevenDaySonnet"]);
            for m in usage["sevenDayModels"].as_array().into_iter().flatten() {
                let label = format!("Weekly · {}", m["model"].as_str().unwrap_or("?"));
                window(&mut out, &label, &m["window"]);
            }
            let extra = &usage["extraUsage"];
            if extra["enabled"] == true {
                let spent = extra["usedCredits"].as_f64().unwrap_or(0.0);
                out.notes.push(match extra["monthlyLimit"].as_f64() {
                    Some(limit) => {
                        format!("Extra usage: {spent:.0} of {limit:.0} credits this month")
                    }
                    None => format!("Extra usage is on: {spent:.0} credits this month"),
                });
            }
            if out.meters.is_empty() {
                out.notes
                    .push("No usage reported yet for this plan.".into());
            }
        }
        Kind::Codex => {
            out.plan = text(&usage["planType"]).and_then(plan_label);
            out.badge = (usage["limitReached"] == true).then_some("Limit reached");
            for (key, fallback) in [("primary", "Short window"), ("secondary", "Long window")] {
                let w = &usage[key];
                let label = match w["windowMinutes"].as_u64() {
                    Some(m) if m >= 1440 => format!("{}-day window", m / 1440),
                    Some(m) if m >= 60 => format!("{}-hour window", m / 60),
                    _ => fallback.to_string(),
                };
                window(&mut out, &label, w);
            }
            if out.meters.is_empty() {
                out.notes.push("This plan reports no usage windows.".into());
            }
        }
        Kind::Cursor => {
            for w in usage["windows"].as_array().into_iter().flatten() {
                let label = w["label"].as_str().unwrap_or("Usage");
                if let Some(used) = w["usedPercent"].as_f64() {
                    let mut meter = percent_meter(label, used, None);
                    if let (Some(spent), Some(limit)) =
                        (w["usedUsd"].as_f64(), w["limitUsd"].as_f64())
                    {
                        meter.meta = format!("${spent:.2} of ${limit:.2} · {}", meter.meta);
                    }
                    out.meters.push(meter);
                }
            }
            if let Some(notice) = text(&usage["notice"]) {
                out.notes.push(notice.to_string());
            }
            if let Some(at) = usage["resetsAtMs"].as_i64() {
                let left = (at - now.timestamp_millis()) / 1000;
                out.notes.push(format!("Resets in {}.", duration(left)));
            }
            if let Some(total) = usage["totalPercentUsed"].as_f64() {
                out.notes
                    .push(format!("{}% of the included total used", total.round()));
            }
            // Free usage granted on top of the plan: money not spent.
            if let Some(bonus) = usage["bonusUsd"].as_f64() {
                out.notes.push(format!("${bonus:.2} of that covered by Cursor"));
            }
        }
        Kind::Antigravity => {
            out.plan = text(&usage["plan"]).map(str::to_string);
            // The plan is used for Gemini: its group leads, the others fold.
            let groups: Vec<&Value> = usage["groups"].as_array().into_iter().flatten().collect();
            let leading = groups
                .iter()
                .position(|g| g["name"].as_str().is_some_and(|n| n.contains("Gemini")))
                .unwrap_or(0);
            for (at, group) in groups.into_iter().enumerate() {
                let name = group["name"].as_str().unwrap_or("Models");
                let short = name.strip_suffix(" models").unwrap_or(name);
                let mut other = Other {
                    line: short.to_string(),
                    meters: Vec::new(),
                };
                let (mut five, mut week) = (None, None);
                for bucket in group["buckets"].as_array().into_iter().flatten() {
                    let Some(left) = bucket["remainingPercent"].as_f64() else {
                        continue;
                    };
                    let resets = bucket["resetsAt"]
                        .as_str()
                        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                        .map(|at| (at.with_timezone(&Utc) - now).num_seconds());
                    let window = bucket["label"].as_str().unwrap_or("");
                    let label = format!("{short} · {window}");
                    let meter = percent_meter(&label, 100.0 - left, resets);
                    if at == leading {
                        out.meters.push(meter);
                    } else {
                        let used = (100.0 - left.clamp(0.0, 100.0)).round();
                        // Five hours first, then the week, as today.
                        if window.to_ascii_lowercase().contains("week") {
                            week = Some(format!("{used}% of the week"));
                        } else {
                            five = Some(format!("{used}% of 5 hours used"));
                        }
                        other.meters.push(meter);
                    }
                }
                // Which models share the leading limits.
                if at == leading {
                    if let Some(models) = group["description"].as_str() {
                        let names = models
                            .trim()
                            .trim_start_matches("Models within this group:")
                            .trim();
                        if !names.is_empty() {
                            out.notes.push(format!("{short} limits cover {names}"));
                        }
                    }
                }
                for words in [five, week].into_iter().flatten() {
                    other.line.push_str(&format!(" · {words}"));
                }
                if at != leading && !other.meters.is_empty() {
                    out.others.push(other);
                }
            }
            out.tiles = antigravity_tiles(usage, now);
        }
    }
    out
}

/// The first usage reset that can be spent: its id and name.
pub fn first_reset(list: &Value) -> Option<(String, String)> {
    let credit = list["credits"]
        .as_array()?
        .iter()
        .find(|c| c["supportedByPlan"] != false)?;
    Some((
        credit["id"].as_str()?.to_string(),
        text(&credit["title"]).unwrap_or("Usage reset").to_string(),
    ))
}

/// The stored accounts, whichever shape the provider lists them in.
pub fn accounts(kind: Kind, list: &Value) -> Vec<Account> {
    let rows = match kind {
        Kind::Codex => &list["accounts"],
        _ => list,
    };
    rows.as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let status = &row["status"];
            let used = |v: &Value| {
                v["usedPercent"]
                    .as_f64()
                    .map(|p| format!("{}% used", p.round()))
            };
            let (id, name, detail) = match kind {
                Kind::Codex => (
                    &row["accountId"],
                    text(&row["email"]),
                    vec![
                        text(&row["planType"]).and_then(plan_label),
                        used(&row["usage"]["primary"]),
                        credits(&row["usage"]["credits"]).map(|c| format!("{c} credits")),
                        (row["spent"] == true).then(|| "Spent · waiting for reset".into()),
                        (row["isActive"] == true).then(|| "In use".into()),
                        text(&row["usageError"]).map(str::to_string),
                    ],
                ),
                Kind::ClaudeCode => (
                    &row["id"],
                    text(&status["email"]).or_else(|| text(&status["displayName"])),
                    vec![
                        text(&status["plan"]).and_then(plan_label),
                        used(&row["usage"]["fiveHour"]),
                        (row["source"] == "claudeCodeImport").then(|| "From Claude Code".into()),
                        (status["canInfer"] == false).then(|| "Can't chat".into()),
                        status["signInAgainInDays"]
                            .as_i64()
                            .map(|d| format!("Ends in {d} days")),
                        text(&row["usageError"]).map(|_| "Usage unavailable".into()),
                    ],
                ),
                _ => (
                    &row["id"],
                    text(&status["email"]).or_else(|| text(&status["name"])),
                    vec![
                        text(&status["tierName"]).map(str::to_string),
                        text(&row["quotaError"]).map(|_| "Couldn't read".into()),
                        None,
                        None,
                        None,
                    ],
                ),
            };
            Account {
                id: id.as_str().unwrap_or_default().to_string(),
                name: name.unwrap_or("Account").to_string(),
                detail: detail.into_iter().flatten().collect::<Vec<_>>().join(" · "),
                meters: match kind {
                    Kind::Antigravity => gemini_windows(&row["quota"]),
                    _ => Vec::new(),
                },
                main: row["isMain"] == true,
                resets: match kind {
                    Kind::Codex if row["isActive"] != true => {
                        row["usage"]["resetCredits"]["available"].as_u64().unwrap_or(0)
                    }
                    _ => 0,
                },
                spent: kind == Kind::Codex && row["spent"] == true,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{accounts, credit_summary, figures, plan_label, session_line, Kind};
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    fn now() -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn the_cursor_card_says_how_long_the_session_lasts_and_what_was_free() {
        assert_eq!(
            session_line(&json!({"expiresAt": "2027-03-05T10:00:00Z", "hasRefreshToken": true})).as_deref(),
            Some("Session valid until 5 Mar 2027 · Renews automatically")
        );
        assert_eq!(session_line(&json!({})), None);
        let f = figures(Kind::Cursor, &json!({"totalPercentUsed": 41.6, "bonusUsd": 2.5}), now());
        assert!(f.notes.contains(&"42% of the included total used".to_string()));
        assert!(f.notes.contains(&"$2.50 of that covered by Cursor".to_string()));
    }

    #[test]
    fn the_small_words_of_codex_and_antigravity() {
        let list = json!({"accounts": [
            {"accountId": "a", "isActive": true, "usage": {"credits": {"hasCredits": true, "balance": "1200"}, "resetCredits": {"available": 2}}},
            {"accountId": "b", "usage": {"credits": {"hasCredits": true, "balance": "40"}, "resetCredits": {"available": 1}}},
            {"accountId": "c"},
        ]});
        assert_eq!(credit_summary(&list).as_deref(), Some("1240 credits across 2 of 3 accounts"));
        let rows = accounts(Kind::Codex, &list);
        assert_eq!((rows[0].resets, rows[1].resets), (0, 1));
        let f = figures(
            Kind::Antigravity,
            &json!({"groups": [
                {"name": "Claude and GPT models", "buckets": [
                    {"label": "5-hour", "remainingPercent": 69}, {"label": "Weekly", "remainingPercent": 84}]},
                {"name": "Gemini models", "buckets": [{"label": "Weekly", "remainingPercent": 50}]},
            ]}),
            now(),
        );
        assert_eq!(f.meters.len(), 1);
        assert_eq!(f.meters[0].label, "Gemini · Weekly");
        assert_eq!(f.others[0].line, "Claude and GPT · 31% of 5 hours used · 16% of the week");
    }

    #[test]
    fn claude_windows_and_plan_read_like_todays() {
        assert_eq!(plan_label("max_5x").as_deref(), Some("Max 5x"));
        let f = figures(
            Kind::ClaudeCode,
            &json!({"plan": "max", "fiveHour": {"usedPercent": 34.4, "resetsInSeconds": 8100},
                    "sevenDayModels": [{"model": "Fable", "window": {"usedPercent": 101}}]}),
            now(),
        );
        assert_eq!(f.plan.as_deref(), Some("Max"));
        assert_eq!(f.meters[0].meta, "34% used · resets in 2h 15m");
        assert_eq!(f.meters[1].label, "Weekly · Fable");
        assert_eq!(f.meters[1].used, Some(1.0));
    }

    #[test]
    fn codex_names_its_windows_by_length() {
        let f = figures(
            Kind::Codex,
            &json!({"limitReached": true, "primary": {"usedPercent": 90, "windowMinutes": 300},
                    "secondary": {"usedPercent": 1, "windowMinutes": 10080}}),
            now(),
        );
        assert_eq!(f.badge, Some("Limit reached"));
        assert_eq!(f.meters[0].label, "5-hour window");
        assert_eq!(f.meters[1].label, "7-day window");
    }

    #[test]
    fn antigravity_turns_what_is_left_into_what_is_used() {
        let f = figures(
            Kind::Antigravity,
            &json!({"groups": [{"name": "Gemini", "buckets": [{"label": "This week", "remainingPercent": 75}]}],
                    "credits": [{"amount": 0, "minimumToUse": 50}]}),
            now(),
        );
        assert_eq!(f.meters[0].label, "Gemini · This week");
        assert_eq!(f.meters[0].meta, "25% used");
        let said: Vec<(&str, &str, &str)> = f
            .tiles
            .iter()
            .map(|t| (t.label.as_str(), t.value.as_str(), t.sub.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("AI credits", "0", "Usable from 50"),
                ("Saved resets", "None", "Shown here when Google saves one")
            ]
        );
    }

    #[test]
    fn saved_resets_and_the_picker_count_read_from_the_answers() {
        let f = figures(
            Kind::Antigravity,
            &json!({"bankedResets": [{"label": "Weekly reset", "count": 2,
                "expiresAt": "2026-12-26T12:00:00Z"}], "somethingNew": true}),
            now(),
        );
        assert_eq!(f.tiles[0].value, "2");
        assert_eq!(f.tiles[0].sub, "Weekly reset · expires in 3d");
        let catalogue = json!({"models": [{"id": "g-low"}, {"id": "g-high"}, {"id": "c"}]});
        assert_eq!(super::picker_tile(&catalogue).unwrap().value, "2 models");
        assert_eq!(super::picker_tile(&json!(null)), None);
    }

    #[test]
    fn accounts_are_read_from_each_shape() {
        let codex = accounts(
            Kind::Codex,
            &json!({"accounts": [{"accountId": "a", "email": "x@example.test", "planType": "plus", "isMain": true}]}),
        );
        assert_eq!(
            (codex[0].name.as_str(), codex[0].main),
            ("x@example.test", true)
        );
        let claude = accounts(
            Kind::ClaudeCode,
            &json!([{"id": "1", "source": "claudeCodeImport", "status": {"email": "y@example.test", "canInfer": false}}]),
        );
        assert_eq!(claude[0].detail, "From Claude Code · Can't chat");
    }
}

#[cfg(test)]
mod more_tests {
    use super::{first_reset, gemini_windows, not_offered, notices};
    use serde_json::json;

    #[test]
    fn models_the_account_dropped_are_found_past_their_levels() {
        let catalogue = json!({"models": [{"id": "gemini-4-high"}, {"id": "claude-x"}]});
        let saved = vec![
            ("gemini-4".to_string(), "Gemini 4".to_string()),
            ("claude-x".to_string(), "Claude".to_string()),
            ("gemini-3-low".to_string(), "Old".to_string()),
        ];
        let old = not_offered(&catalogue, &saved);
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].1, "Old");
        assert!(
            not_offered(&json!({}), &saved).is_empty(),
            "no list, no claim"
        );
    }

    #[test]
    fn notices_leave_out_advertising_and_repeats() {
        let catalogue = json!({"models": [
            {"noticeTitle": "New", "notice": "Try me"},
            {"noticeTitle": "Leaving", "notice": "Gone on the 1st"},
            {"noticeTitle": "Leaving", "notice": "Gone on the 1st"}
        ]});
        assert_eq!(notices(&catalogue), ["Leaving: Gone on the 1st"]);
    }

    #[test]
    fn each_account_shows_its_own_gemini_windows() {
        let quota = json!({"groups": [{"name": "Gemini Models", "buckets": [
            {"window": "weekly", "remainingPercent": 40},
            {"window": "5h", "remainingPercent": 100}]}]});
        let meters = gemini_windows(&quota);
        assert_eq!(meters[0].meta, "60% used");
        assert_eq!(meters[1].label, "5 hours");
        assert_eq!(gemini_windows(&json!(null))[0].meta, "Couldn't read");
        let none = gemini_windows(&json!({"groups": []}));
        assert_eq!(none[0].meta, "Not on this plan");
    }

    #[test]
    fn a_reset_the_plan_cannot_use_is_passed_over() {
        let list = json!({"credits": [
            {"id": "a", "supportedByPlan": false},
            {"id": "b", "title": "Full reset", "supportedByPlan": true}
        ]});
        assert_eq!(first_reset(&list), Some(("b".into(), "Full reset".into())));
    }
}
