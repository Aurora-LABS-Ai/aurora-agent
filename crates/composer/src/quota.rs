//! What the chat cost, and the plan limits of the chat's own provider, for the
//! context card (today's `cost.ts` and `plan-view.ts`). Figures come from the
//! engine's answers and the model's saved prices; nothing is estimated here.

mod sign_ins;

use aurora_models::{split_selection, Models, Provider};
use serde_json::{json, Value};

// ── Money ──────────────────────────────────────────────────────────────────

/// Dollars for the groups that could be priced, and the requests that could not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Cost {
    pub total: f64,
    pub fresh: f64,
    pub cached: f64,
    pub written: f64,
    pub output: f64,
    pub reported: f64,
    pub priced: u64,
    pub unpriced: u64,
    pub estimated: bool,
}

/// The rates of exactly this model: never another's, so a request whose model
/// is gone stays unpriced.
fn rates(models: &Models, pick: &str) -> Option<[f64; 4]> {
    let (provider_id, _) = split_selection(pick)?;
    models.read(|s| {
        let model = s.model_for(pick)?;
        let miss = model.price_cache_miss_per_mtok.filter(|p| p.is_finite())?;
        let output = model.price_output_per_mtok.filter(|p| p.is_finite())?;
        let hit = model.price_cache_hit_per_mtok.unwrap_or(miss);
        let mut write = model.price_cache_write_per_mtok;
        // A longer prompt cache makes writing dearer on these two.
        if let Some(provider) = s.provider(provider_id) {
            let ttl = provider
                .custom_params
                .as_ref()
                .and_then(|p| p.get("prompt_cache_ttl"))
                .and_then(Value::as_str);
            match (provider.provider_type.as_deref(), ttl) {
                (Some("anthropic-api"), Some("1h")) => write = Some(miss * 2.0),
                (Some("openai-api"), Some("12h")) => write = write.map(|w| w * 2.0),
                _ => {}
            }
        }
        Some([miss, output, hit, write.unwrap_or(miss)])
    })
}

pub(crate) fn cost(groups: &Value, models: &Models) -> Cost {
    let mut cost = Cost::default();
    for group in groups.as_array().into_iter().flatten() {
        let count = |name: &str| group[name].as_u64().unwrap_or(0);
        let requests = count("requests");
        // What the provider billed is used as it stands.
        let dollars = match group["reportedCostUsd"].as_f64().filter(|c| c.is_finite()) {
            Some(reported) => {
                cost.reported += reported.max(0.0);
                Some(reported.max(0.0))
            }
            None => group["model"]
                .as_str()
                .and_then(|pick| rates(models, pick))
                .map(|[miss, output, hit, write]| {
                    let fresh = count("inputTokens") as f64 * miss / 1_000_000.;
                    let cached = count("cacheReadTokens") as f64 * hit / 1_000_000.;
                    let written = count("cacheWriteTokens") as f64 * write / 1_000_000.;
                    let out = count("outputTokens") as f64 * output / 1_000_000.;
                    cost.fresh += fresh;
                    cost.cached += cached;
                    cost.written += written;
                    cost.output += out;
                    fresh + cached + written + out
                }),
        };
        match dollars {
            Some(dollars) => {
                cost.total += dollars;
                cost.priced += requests;
                cost.estimated |= count("estimatedRequests") > 0;
            }
            None => cost.unpriced += requests,
        }
    }
    cost
}

pub(crate) fn money(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        "$0".into()
    } else if value < 0.0001 {
        "<$0.0001".into()
    } else if value < 1.0 {
        format!("${value:.4}")
    } else if value < 100.0 {
        format!("${value:.3}")
    } else {
        format!("${value:.2}")
    }
}

// ── Plan limits ────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub name: String,
    /// 0 to 100, for the bar.
    pub spent: f64,
    pub value: String,
    pub caption: Option<String>,
    /// The provider says it is over, whatever the share.
    pub over: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    pub title: String,
    pub lines: Vec<Line>,
    pub balance: Option<(String, String)>,
    pub flag: Option<&'static str>,
    pub notice: Option<String>,
}

/// What the card does about the chat's provider.
pub(crate) enum Account {
    /// Ask the engine with this command.
    Read(&'static str, Value),
    /// Nothing to show.
    None,
}

/// What a read plan is kept under. Antigravity's one answer reads differently
/// for its two groups of models.
pub(crate) fn kept_as(provider: &str, pick: &str) -> String {
    if provider == "antigravity" && sign_ins::draws_from_the_other_group(pick) {
        "antigravity:others".into()
    } else {
        provider.to_string()
    }
}

/// Which read the chat's own provider has: those of today's ring.
pub(crate) fn account(provider: &Provider) -> Account {
    let key = || json!({ "apiKey": provider.api_key.clone() });
    let kind = provider.provider_type.as_deref().unwrap_or_default();
    match provider.id.as_str() {
        "claude-code" => Account::Read("claude_code_usage_get", json!({ "force": false })),
        "antigravity" => Account::Read("antigravity_quota_get", Value::Null),
        "codex" => Account::Read("codex_usage_get", Value::Null),
        "cursor" => Account::Read("cursor_usage_get", Value::Null),
        "commandcode" => Account::Read("commandcode_usage_get", key()),
        "opencode-go" => Account::Read("opencode_usage", key()),
        id if id == "kenari" || kind.starts_with("kenari") => Account::Read("kenari_usage", key()),
        id if id == "minimax" || kind.eq_ignore_ascii_case("minimax") => {
            Account::Read("minimax_usage_get", key())
        }
        _ if kind == "anthropic-api" => {
            Account::Read("anthropic_console_account", json!({ "force": false }))
        }
        _ => Account::None,
    }
}

fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (days, hours, minutes) = (s / 86_400, (s % 86_400) / 3_600, (s % 3_600) / 60);
    match (days, hours) {
        (0, 0) => format!("{}m", minutes.max(1)),
        (0, h) if minutes > 0 => format!("{h}h {minutes}m"),
        (0, h) => format!("{h}h"),
        (d, 0) => format!("{d}d"),
        (d, h) => format!("{d}d {h}h"),
    }
}

fn resets_in(seconds: f64) -> String {
    if seconds <= 0.0 {
        "resets now".into()
    } else {
        format!("resets in {}", duration(seconds))
    }
}

fn share(name: impl Into<String>, spent: f64, caption: Option<String>) -> Line {
    let spent = spent.clamp(0.0, 100.0);
    Line {
        name: name.into(),
        spent,
        value: format!("{}% used", spent.round()),
        caption,
        over: false,
    }
}

fn dollars(value: f64) -> String {
    if value == 0.0 {
        "$0".into()
    } else if value.abs() < 0.01 {
        format!("${value:.4}")
    } else {
        format!("${value:.2}")
    }
}

fn rupiah(value: f64) -> String {
    let digits = (value.round().abs() as u64).to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("Rp {out}")
}

fn codex(found: &Value) -> Plan {
    let mut plan = Plan {
        title: "ChatGPT plan".into(),
        ..Plan::default()
    };
    for (key, fallback) in [("primary", "5-hour limit"), ("secondary", "Weekly limit")] {
        let window = &found[key];
        let Some(used) = window["usedPercent"].as_f64() else {
            continue;
        };
        let name = match window["windowMinutes"].as_u64() {
            Some(m) if m > 0 && m % 10_080 == 0 && m == 10_080 => "Weekly limit".into(),
            Some(m) if m > 0 && m % 10_080 == 0 => format!("{}-week limit", m / 10_080),
            Some(m) if m > 0 && m % 60 == 0 => format!("{}-hour limit", m / 60),
            Some(m) if m > 0 => format!("{m}-minute limit"),
            _ => fallback.into(),
        };
        let caption = window["resetsInSeconds"]
            .as_f64()
            .map(|s| format!("resets in {}", duration(s)));
        plan.lines.push(share(name, used, caption));
    }
    let credits = &found["credits"];
    if credits["unlimited"] == true {
        plan.balance = Some(("Credits".into(), "Unlimited".into()));
    } else if let Some(left) = credits["balance"].as_str().map(str::trim) {
        let zero = left.parse::<f64>() == Ok(0.0) && credits["hasCredits"] != true;
        if !left.is_empty() && !zero {
            plan.balance = Some(("Credits".into(), left.to_string()));
        }
    }
    plan
}

fn cursor(found: &Value, now_ms: f64) -> Plan {
    let mut plan = Plan {
        title: "Cursor plan".into(),
        notice: found["notice"].as_str().map(str::to_string),
        ..Plan::default()
    };
    for window in found["windows"].as_array().into_iter().flatten() {
        let used = window["usedPercent"].as_f64().unwrap_or(0.0);
        let mut line = share(window["label"].as_str().unwrap_or("Usage"), used, None);
        if window["kind"] != "quota" {
            let spent = window["usedUsd"].as_f64();
            let limit = window["limitUsd"].as_f64();
            if let Some(spent) = spent.filter(|_| window["kind"] == "spend") {
                line.value = match limit {
                    Some(limit) => format!("{} of {}", dollars(spent), dollars(limit)),
                    None => dollars(spent),
                };
            }
            if spent.zip(limit).is_some_and(|(s, l)| s > l) {
                line.over = true;
                line.caption = Some("billed on top of the subscription".into());
            }
        }
        plan.lines.push(line);
    }
    let resets = found["resetsAtMs"].as_f64().map(|at| {
        let left = (at - now_ms) / 1000.0;
        match left {
            l if l <= 0.0 => "renewing now".to_string(),
            l if l >= 86_400.0 => format!("resets in {}d", (l / 86_400.0).floor()),
            l if l >= 3_600.0 => format!("resets in {}h", (l / 3_600.0).floor()),
            _ => "resets within the hour".into(),
        }
    });
    if let (Some(resets), Some(last)) = (resets, plan.lines.last_mut()) {
        last.caption = Some(resets);
    }
    if let Some(bonus) = found["bonusUsd"].as_f64().filter(|b| *b > 0.0) {
        plan.balance = Some(("Bonus".into(), dollars(bonus)));
    }
    plan
}

fn command_code(found: &Value, now_ms: f64) -> Plan {
    let mut plan = Plan {
        title: match found["planLabel"].as_str() {
            Some(label) => format!("Command Code {label}"),
            None => "Command Code plan".into(),
        },
        ..Plan::default()
    };
    if found["limited"] == true {
        for (key, name) in [("fiveHour", "Right now"), ("weekly", "This week")] {
            let window = &found[key];
            let (Some(used), Some(cap)) = (window["used"].as_f64(), window["cap"].as_f64()) else {
                continue;
            };
            let spent = if cap > 0.0 { used / cap * 100.0 } else { 0.0 };
            let caption = window["resetAtMs"]
                .as_f64()
                .map(|at| resets_in((at - now_ms) / 1000.0));
            let mut line = share(name, spent, caption);
            line.value = format!("{} of {}", dollars(used), dollars(cap));
            line.over = window["exceeded"] == true;
            plan.lines.push(line);
        }
    }
    let credits: f64 = ["monthly", "purchased", "free"]
        .iter()
        .filter_map(|k| found["credits"][k].as_f64())
        .sum();
    plan.balance = Some(("Credits".into(), format!("{} left", dollars(credits))));
    if found["credits"]["belowThreshold"] == true {
        plan.flag = Some("low credits");
    }
    plan
}

fn open_code(found: &Value, now_ms: f64) -> Plan {
    let mut plan = Plan {
        title: "OpenCode plan".into(),
        ..Plan::default()
    };
    for (key, name) in [("rolling", "Right now"), ("weekly", "This week"), ("monthly", "This month")] {
        let window = &found["usage"][key];
        if !window.is_object() {
            continue;
        }
        let caption = window["resetsAt"]
            .as_str()
            .and_then(|at| chrono_ms(at))
            .map(|at| resets_in((at - now_ms) / 1000.0));
        plan.lines.push(share(name, window["percent"].as_f64().unwrap_or(0.0), caption));
    }
    plan
}

/// `2026-12-23T10:00:00Z` as Unix milliseconds; offsets other than UTC are read
/// with their sign. `None` for anything else.
fn chrono_ms(text: &str) -> Option<f64> {
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (date.next()??, date.next()??, date.next()??);
    let (clock, offset) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], &time[at..]),
        None => (time, "Z"),
    };
    let mut clock = clock.split(':').map(|p| p.parse::<f64>().ok());
    let (h, min, s) = (clock.next()??, clock.next()??, clock.next().flatten().unwrap_or(0.0));
    let shift = match offset.get(..1) {
        Some("+") | Some("-") => {
            let (hours, minutes) = offset[1..].split_once(':')?;
            let total = hours.parse::<f64>().ok()? * 3600.0 + minutes.parse::<f64>().ok()? * 60.0;
            if offset.starts_with('+') {
                total
            } else {
                -total
            }
        }
        _ => 0.0,
    };
    // Days since 1970-01-01 (Howard Hinnant's civil-from-days, reversed).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days as f64 * 86_400.0 + h * 3600.0 + min * 60.0 + s - shift) * 1000.0)
}

fn kenari(found: &Value) -> Plan {
    let mut plan = Plan {
        title: match found["plan_name"].as_str().filter(|n| !n.is_empty()) {
            Some(name) => format!("{name} plan"),
            None => "kenari plan".into(),
        },
        ..Plan::default()
    };
    for (key, name) in [("window_5h", "Right now"), ("window_week", "This week"), ("window_month", "This month")] {
        let window = &found[key];
        let Some(used) = window["used_frac"].as_f64() else {
            continue;
        };
        let parts: Vec<String> = [
            window["remaining_rp"].as_f64().map(|rp| format!("{} left", rupiah(rp))),
            window["resets_in_secs"].as_f64().map(resets_in),
        ]
        .into_iter()
        .flatten()
        .collect();
        plan.lines.push(share(name, used * 100.0, (!parts.is_empty()).then(|| parts.join(" · "))));
    }
    let coupon = &found["coupon"];
    if coupon.is_object() {
        let label = coupon["name"]
            .as_str()
            .map_or_else(|| "Coupon".to_string(), |n| format!("Coupon · {n}"));
        let value = coupon["remaining_rp"]
            .as_f64()
            .map_or_else(|| "No limit".to_string(), |rp| format!("{} left", rupiah(rp)));
        plan.balance = Some((label, value));
    }
    if found["near_limit"] == true {
        plan.flag = Some("near limit");
    }
    plan
}

fn minimax(found: &Value) -> Plan {
    let mut plan = Plan {
        title: "MiniMax Token Plan".into(),
        ..Plan::default()
    };
    let general = found["quotas"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|q| q["modelName"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("general")));
    let Some(general) = general else {
        return plan;
    };
    for (left, resets, name) in [
        ("intervalRemainingPercent", "intervalResetsInMs", "Right now"),
        ("weeklyRemainingPercent", "weeklyResetsInMs", "This week"),
    ] {
        if let Some(remaining) = general[left].as_f64() {
            let caption = general[resets].as_f64().map(|ms| resets_in(ms / 1000.0));
            plan.lines.push(share(name, 100.0 - remaining, caption));
        }
    }
    plan
}

/// `None` when the answer holds nothing to show. `pick` is the chat's model.
pub(crate) fn plan(command: &str, found: &Value, pick: &str, now_ms: f64) -> Option<Plan> {
    if !found.is_object() {
        return None;
    }
    let plan = match command {
        "codex_usage_get" => codex(found),
        "cursor_usage_get" => cursor(found, now_ms),
        "commandcode_usage_get" => command_code(found, now_ms),
        "opencode_usage" => open_code(found, now_ms),
        "kenari_usage" => kenari(found),
        "minimax_usage_get" => minimax(found),
        "claude_code_usage_get" => sign_ins::claude(found),
        "antigravity_quota_get" => sign_ins::antigravity(found, pick, now_ms),
        "anthropic_console_account" => sign_ins::anthropic(found),
        _ => return None,
    };
    (!plan.lines.is_empty() || plan.balance.is_some()).then_some(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_reads_as_todays_ring_reads_it() {
        let found = json!({ "primary": { "usedPercent": 62.4, "windowMinutes": 300, "resetsInSeconds": 5400 },
            "secondary": { "usedPercent": 140, "windowMinutes": 10080 }, "credits": { "balance": "0", "hasCredits": false } });
        let plan = plan("codex_usage_get", &found, "", 0.0).unwrap();
        assert_eq!(plan.lines[0].name, "5-hour limit");
        assert_eq!(plan.lines[0].value, "62% used");
        assert_eq!(plan.lines[0].caption.as_deref(), Some("resets in 1h 30m"));
        assert_eq!((plan.lines[1].name.as_str(), plan.lines[1].spent), ("Weekly limit", 100.0));
        assert_eq!(plan.balance, None, "no credits is not a row");
        assert_eq!(super::plan("codex_usage_get", &json!(null), "", 0.0), None);
    }

    #[test]
    fn the_other_shapes_read_too() {
        let kenari = json!({ "plan_name": "Studio", "window_week": { "used_frac": 0.5, "remaining_rp": 1234567.0, "resets_in_secs": 90000 } });
        let read = plan("kenari_usage", &kenari, "", 0.0).unwrap();
        assert_eq!(read.lines[0].caption.as_deref(), Some("Rp 1,234,567 left · resets in 1d 1h"));
        let open = json!({ "usage": { "weekly": { "percent": 10, "resetsAt": "1970-01-02T00:00:00Z" } } });
        let read = plan("opencode_usage", &open, "", 0.0).unwrap();
        assert_eq!(read.lines[0].caption.as_deref(), Some("resets in 1d"));
        assert_eq!(chrono_ms("1970-01-01T01:00:00+01:00"), Some(0.0));
    }
}
