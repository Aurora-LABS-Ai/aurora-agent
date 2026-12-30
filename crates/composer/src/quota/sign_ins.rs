//! The limits of the accounts Aurora signs in to: a Claude plan, the Google
//! account of Antigravity, and the credit behind an Anthropic key (today's
//! `claudeCodePlanView`, `antigravityPlanView` and `anthropicPlanView`).

use chrono::{DateTime, Local};
use serde_json::Value;

use super::{chrono_ms, duration, resets_in, share, Line, Plan};

pub(super) fn claude(found: &Value) -> Plan {
    let plan = found["plan"].as_str().map(|plan| {
        let words = plan.split(['_', '-']).filter(|word| !word.is_empty()).map(|word| {
            let (first, rest) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
            format!("{}{rest}", first.to_uppercase())
        });
        words.collect::<Vec<_>>().join(" ")
    });
    let mut out = Plan {
        title: match plan.filter(|plan| !plan.is_empty()) {
            Some(plan) => format!("Claude {plan} plan"),
            None => "Claude plan".into(),
        },
        ..Plan::default()
    };
    let mut windows = vec![
        ("Right now".to_string(), &found["fiveHour"]),
        ("This week".to_string(), &found["sevenDay"]),
        ("Opus this week".to_string(), &found["sevenDayOpus"]),
        ("Sonnet this week".to_string(), &found["sevenDaySonnet"]),
    ];
    for of_model in found["sevenDayModels"].as_array().into_iter().flatten() {
        let model = of_model["model"].as_str().unwrap_or("Another model");
        windows.push((format!("{model} this week"), &of_model["window"]));
    }
    for (name, window) in windows {
        if let Some(used) = window["usedPercent"].as_f64() {
            out.lines.push(share(name, used, window["resetsInSeconds"].as_f64().map(resets_in)));
        }
    }
    let extra = &found["extraUsage"];
    if extra["enabled"] == true {
        let billed = Some("billed on top of the plan".to_string());
        let limit = extra["monthlyLimit"].as_f64().filter(|limit| *limit > 0.0);
        if let Some((used, limit)) = extra["usedCredits"].as_f64().zip(limit) {
            let mut line = share("Extra usage", used / limit * 100.0, billed);
            line.value = format!("{} of {}", plain(used), plain(limit));
            out.lines.push(line);
        } else if let Some(used) = extra["usedPercent"].as_f64() {
            out.lines.push(share("Extra usage", used, billed));
        }
    }
    out
}

/// Up to two decimals, none that say nothing.
fn plain(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Claude and GPT models share one group of limits on Antigravity, and every
/// Gemini model the other.
pub(super) fn draws_from_the_other_group(pick: &str) -> bool {
    let model = pick.split_once(':').map_or(pick, |(_, model)| model).to_lowercase();
    model.contains("claude") || model.contains("gpt")
}

/// The week and the 5 hours of the one group the chat's model draws from.
pub(super) fn antigravity(found: &Value, pick: &str, now_ms: f64) -> Plan {
    let mut plan = Plan {
        title: match found["plan"].as_str() {
            Some(plan) => format!("Antigravity · {plan}"),
            None => "Antigravity plan".into(),
        },
        ..Plan::default()
    };
    let groups = found["groups"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is_gemini =
        |group: &&Value| group["name"].as_str().is_some_and(|name| name.to_lowercase().contains("gemini"));
    let gemini = groups.iter().find(is_gemini);
    let other = groups.iter().find(|group| !is_gemini(group));
    let group = if draws_from_the_other_group(pick) { other.or(gemini) } else { gemini.or(other) };
    let Some(group) = group else {
        return plan;
    };
    let whole = group["name"].as_str().unwrap_or("Models").trim();
    let name = match whole.len().checked_sub(" models".len()) {
        Some(at) if at > 0 && whole.is_char_boundary(at) && whole[at..].eq_ignore_ascii_case(" models") => {
            whole[..at].trim_end()
        }
        _ => whole,
    };
    for (window, words) in [("weekly", "this week"), ("5h", "5 hours")] {
        let bucket = group["buckets"].as_array().into_iter().flatten().find(|b| b["window"] == window);
        let Some(left) = bucket.and_then(|bucket| bucket["remainingPercent"].as_f64()) else {
            continue;
        };
        let resets = bucket
            .and_then(|bucket| bucket["resetsAt"].as_str())
            .and_then(chrono_ms)
            .map(|at| (at - now_ms) / 1000.0)
            .map(|left| if left <= 0.0 { "resets now".into() } else { format!("resets in {}", duration(left)) });
        plan.lines.push(share(format!("{name} · {words}"), 100.0 - left, resets));
    }
    plan
}

/// The credit first, because running out stops every request on the account;
/// the monthly cap second, the other hard stop.
pub(super) fn anthropic(found: &Value) -> Plan {
    let mut plan = Plan { title: "Anthropic account".into(), ..Plan::default() };
    // `ended` and `notConnected` are states, not readings.
    if found["state"] != "ready" {
        return plan;
    }
    let account = &found["account"];
    let currency = account["currency"].as_str().unwrap_or("USD");
    let money = |cents: f64| money(cents, currency);
    let round = |cents: f64| money(cents).replace(".00", "");
    let left = account["balanceCents"].as_f64().unwrap_or(0.0);
    let grants = account["grants"].as_array().map(Vec::as_slice).unwrap_or_default();
    let granted: f64 = grants.iter().filter_map(|grant| grant["grantedCents"].as_f64()).sum();
    let total = granted + account["purchasedCents"].as_f64().unwrap_or(0.0);
    if total > 0.0 {
        let soonest = grants
            .iter()
            .filter_map(|grant| Some((grant["expiresAt"].as_str()?, grant["name"].as_str().unwrap_or_default())))
            .min();
        let caption = soonest.map(|(ends, name)| match day(ends) {
            Some(day) if name.is_empty() => format!("ends {day}"),
            Some(day) => format!("{name} · ends {day}"),
            None => name.to_string(),
        });
        plan.lines.push(Line {
            value: format!("{} left of {}", money(left), round(total)),
            ..share("Credit", (total - left) / total * 100.0, caption)
        });
    } else {
        plan.balance = Some(("Credit".into(), money(left)));
    }
    if let Some(cap) = account["spendCapCents"].as_f64().filter(|cap| *cap > 0.0) {
        let spent = account["monthSpendCents"].as_f64().unwrap_or(0.0);
        let resets = account["monthResetsAt"].as_str().and_then(day).map(|day| format!("resets {day}"));
        plan.lines.push(Line {
            value: format!("{} of {}", money(spent), round(cap)),
            ..share("Monthly cap", spent / cap * 100.0, resets)
        });
    }
    if account["cacheWarning"] == true {
        plan.notice = Some(
            "Anthropic flags a prompt-cache problem on this account (Claude Console › Usage › Cache).".into(),
        );
    }
    plan.flag = (left <= 0.0).then_some("out of credit");
    plan
}

fn money(cents: f64, currency: &str) -> String {
    let value = format!("{:.2}", cents / 100.0);
    if currency == "USD" {
        format!("${value}")
    } else {
        format!("{value} {currency}")
    }
}

/// `2026-12-25T08:43:24Z` as "25 Dec", where the person is.
fn day(text: &str) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(text).ok()?;
    Some(at.with_timezone(&Local).format("%-d %b").to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::plan;

    #[test]
    fn a_claude_plan_reads_as_todays_ring_reads_it() {
        let found = json!({
            "plan": "max_20x",
            "fiveHour": { "usedPercent": 12.4, "resetsInSeconds": 5400 },
            "sevenDay": { "usedPercent": 61, "resetsInSeconds": null },
            "sevenDayModels": [{ "model": "Fable", "window": { "usedPercent": 5 } }],
            "extraUsage": { "enabled": true, "monthlyLimit": 50, "usedCredits": 12.5 },
        });
        let read = plan("claude_code_usage_get", &found, "claude-code:x", 0.0).expect("a plan");
        assert_eq!(read.title, "Claude Max 20x plan");
        let names: Vec<_> = read.lines.iter().map(|line| (line.name.as_str(), line.value.as_str())).collect();
        assert_eq!(
            names,
            [
                ("Right now", "12% used"),
                ("This week", "61% used"),
                ("Fable this week", "5% used"),
                ("Extra usage", "12.5 of 50"),
            ]
        );
        assert_eq!(read.lines[0].caption.as_deref(), Some("resets in 1h 30m"));
        assert_eq!(plan("claude_code_usage_get", &json!({ "plan": "max" }), "", 0.0), None);
    }

    #[test]
    fn antigravity_shows_the_group_the_chats_model_draws_from() {
        let buckets = |week: f64| {
            json!([
                { "window": "5h", "remainingPercent": 90, "resetsAt": "1970-01-01T01:00:00Z" },
                { "window": "weekly", "remainingPercent": week, "resetsAt": null },
            ])
        };
        let found = json!({ "plan": "Starter", "groups": [
            { "name": "Gemini Models", "buckets": buckets(75.0) },
            { "name": "Claude and GPT models", "buckets": buckets(20.0) },
        ]});
        let read = |pick: &str| plan("antigravity_quota_get", &found, pick, 0.0).expect("a plan");
        let gemini = read("antigravity:gemini-4-neon");
        assert_eq!(gemini.title, "Antigravity · Starter");
        assert_eq!(gemini.lines[0].name, "Gemini · this week");
        assert_eq!(gemini.lines[0].value, "25% used");
        assert_eq!(gemini.lines[1].name, "Gemini · 5 hours");
        assert_eq!(gemini.lines[1].caption.as_deref(), Some("resets in 1h"));
        let claude = read("antigravity:claude-opus");
        assert_eq!((claude.lines[0].name.as_str(), claude.lines[0].spent), ("Claude and GPT · this week", 80.0));
    }

    #[test]
    fn an_anthropic_account_leads_with_its_credit() {
        let account = |granted: i64| {
            json!({ "state": "ready", "account": {
                "currency": "USD", "balanceCents": 7810, "purchasedCents": 0,
                "grants": if granted > 0 {
                    json!([{ "name": "API credit (Max)", "grantedCents": granted, "expiresAt": "2026-12-25T12:00:00Z" }])
                } else { json!([]) },
                "spendCapCents": 50000, "monthSpendCents": 2500, "monthResetsAt": null, "cacheWarning": false,
            }})
        };
        let read = plan("anthropic_console_account", &account(10_000), "", 0.0).expect("a plan");
        assert_eq!(read.lines[0].value, "$78.10 left of $100");
        assert!(read.lines[0].caption.as_deref().is_some_and(|c| c.starts_with("API credit (Max) · ends 2")));
        assert_eq!(read.lines[1].value, "$25.00 of $500");
        assert_eq!((read.flag, read.balance), (None, None));
        let bare = plan("anthropic_console_account", &account(0), "", 0.0).expect("a plan");
        assert_eq!(bare.balance, Some(("Credit".into(), "$78.10".into())));
        assert_eq!(plan("anthropic_console_account", &json!({ "state": "ended" }), "", 0.0), None);
    }
}
