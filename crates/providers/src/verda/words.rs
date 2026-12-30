//! The sentences on the Verda card (`verda-view.ts`, parts of `verda.ts` and
//! `VerdaAccountDetail.tsx`).

use std::collections::HashMap;

use chrono::{DateTime, Datelike};

use super::data::{Account, CatalogModel, ModelState, Overview, RateLimit, Usage};
use crate::format::{grouped, money};

pub fn model_name<'a>(code: &'a str, catalog: &'a [CatalogModel]) -> &'a str {
    catalog
        .iter()
        .find(|m| m.code == code)
        .map_or(code, |m| &m.name)
}

/// `in 40 s`, `in 5 min`, `in 2 h`.
pub fn until(until_ms: Option<i64>, now_ms: i64) -> Option<String> {
    let secs = (((until_ms? - now_ms) as f64 / 1000.0).round() as i64).max(0);
    if secs < 60 {
        return Some(format!("in {secs} s"));
    }
    let mins = (secs as f64 / 60.0).round() as i64;
    if mins < 60 {
        return Some(format!("in {mins} min"));
    }
    Some(format!("in {} h", (mins as f64 / 60.0).round() as i64))
}

/// `5,881` in full below ten thousand, then `35.4M`.
pub fn count(n: f64) -> String {
    let short = |value: f64, unit: &str| {
        let text = if value >= 100.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.1}")
        };
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    if n >= 1e9 {
        short(n / 1e9, "B")
    } else if n >= 1e6 {
        short(n / 1e6, "M")
    } else if n >= 10_000.0 {
        short(n / 1e3, "K")
    } else {
        grouped(n.round() as i64)
    }
}

fn price(per_mtok: f64) -> String {
    if per_mtok.fract() == 0.0 {
        return format!("${per_mtok}");
    }
    if per_mtok < 0.01 {
        let text = format!("{per_mtok:.4}");
        return format!("${}", text.trim_end_matches('0'));
    }
    format!("${per_mtok:.2}")
}

pub fn price_line(model: &CatalogModel) -> Option<String> {
    Some(format!(
        "{} in · {} out / 1M",
        price(model.input_per_mtok?),
        price(model.output_per_mtok?)
    ))
}

/// Verda's own verdict on the project, over what a refused key says.
pub fn stopped(row: &Account) -> Option<Option<String>> {
    let status = row.cloud.as_ref().and_then(|c| c.status.as_ref());
    let by_status = status.is_some_and(|s| s.status != "active");
    let by_key = row.key_check.as_ref().and_then(|k| k.code.as_deref()) == Some("tenant_suspended");
    if !by_status && !by_key {
        return None;
    }
    let why = status.and_then(|s| {
        s.public_comment.clone().or_else(|| {
            s.suspend_reason
                .as_ref()
                .map(|r| r.replace(['_', '-'], " ").to_lowercase())
        })
    });
    let negative = row.balance().is_some_and(|b| b.amount < 0.0);
    Some(why.or_else(|| negative.then(|| "balance below zero".to_string())))
}

fn can_serve(row: &Account) -> bool {
    row.has_key && row.key_check.as_ref().is_none_or(|k| k.ok) && row.account_benches.is_empty()
}

pub fn can_run(row: &Account, code: &str) -> bool {
    can_serve(row)
        && stopped(row).is_none()
        && row
            .models
            .iter()
            .any(|m| m.code == code && m.state == ModelState::On && m.bench.is_none())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    Here,
    Full,
    NeedsClientId,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModelUse {
    Routed {
        first: String,
        then: Vec<String>,
        moved_from: Option<String>,
    },
    Off(Fix),
    Nobody,
    NotRead,
}

fn label(overview: &Overview, id: Option<&str>) -> String {
    overview
        .accounts
        .iter()
        .find(|a| Some(a.id.as_str()) == id)
        .map(|a| a.label.clone())
        .unwrap_or_default()
}

pub fn model_use(code: &str, overview: &Overview) -> ModelUse {
    let route = overview.routes.iter().find(|r| r.model == code);
    if let Some(account) = route.and_then(|r| r.account_id.as_deref()) {
        return ModelUse::Routed {
            first: label(overview, Some(account)),
            then: overview
                .accounts
                .iter()
                .filter(|a| a.id != account && can_run(a, code))
                .map(|a| a.label.clone())
                .collect(),
            moved_from: route
                .filter(|r| r.moved)
                .map(|_| label(overview, overview.main_id.as_deref()))
                .filter(|l| !l.is_empty()),
        };
    }
    let states: Vec<(&Account, ModelState)> = overview
        .accounts
        .iter()
        .map(|a| {
            (
                a,
                a.models
                    .iter()
                    .find(|m| m.code == code)
                    .map_or(ModelState::Unknown, |m| m.state),
            )
        })
        .collect();
    if states.iter().any(|(_, s)| *s == ModelState::On) {
        ModelUse::Nobody
    } else if states.iter().all(|(_, s)| *s == ModelState::Unknown) {
        ModelUse::NotRead
    } else if states
        .iter()
        .any(|(a, s)| *s == ModelState::Off && a.has_cloud && stopped(a).is_none())
    {
        ModelUse::Off(Fix::Here)
    } else if states.iter().any(|(_, s)| *s == ModelState::Full) {
        ModelUse::Off(Fix::Full)
    } else {
        ModelUse::Off(Fix::NeedsClientId)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandingTone {
    Good,
    Bad,
    Warn,
    Quiet,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub text: String,
    pub tone: StandingTone,
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The one line under each account's name.
pub fn standings(overview: &Overview, now_ms: i64) -> HashMap<String, Standing> {
    let served: Vec<_> = overview
        .routes
        .iter()
        .filter(|r| r.account_id.is_some())
        .collect();
    let mut backups = 0;
    let mut out = HashMap::new();
    for row in &overview.accounts {
        let say = |text: String, tone| Standing { text, tone };
        let mine: Vec<_> = served
            .iter()
            .filter(|r| r.account_id.as_deref() == Some(&row.id))
            .collect();
        let standing = if let Some(why) = stopped(row) {
            let why = why.map(|w| format!(": {w}")).unwrap_or_default();
            say(format!("Suspended by Verda{why}"), StandingTone::Bad)
        } else if !row.has_key {
            say(
                "No chat key, so chats skip this account".into(),
                StandingTone::Warn,
            )
        } else if let Some(check) = row.key_check.as_ref().filter(|k| !k.ok) {
            if check
                .error
                .as_deref()
                .unwrap_or("")
                .starts_with("Could not reach")
            {
                say(
                    "Could not reach Verda to check the chat key".into(),
                    StandingTone::Warn,
                )
            } else {
                say("Chat key refused".into(), StandingTone::Bad)
            }
        } else if let Some(bench) = row.account_benches.first() {
            let back = until(bench.until_ms, now_ms)
                .map(|u| format!(" · back {u}"))
                .unwrap_or_default();
            say(
                format!("{}{back}", capitalise(&bench.text)),
                StandingTone::Bad,
            )
        } else if row
            .cloud
            .as_ref()
            .and_then(|c| c.status.as_ref())
            .is_some_and(|s| !s.has_minimum_balance)
        {
            say("Balance below Verda's minimum".into(), StandingTone::Warn)
        } else if !mine.is_empty() {
            let names: Vec<&str> = mine
                .iter()
                .map(|r| model_name(&r.model, &overview.catalog))
                .collect();
            let text = if mine.len() == served.len() {
                "Chats use this one".to_string()
            } else {
                format!("Chats use this one for {}", names.join(" and "))
            };
            say(text, StandingTone::Good)
        } else if row.cloud_error.is_some() {
            say(
                "Client ID refused, so the balance is not read".into(),
                StandingTone::Warn,
            )
        } else if row.models.iter().any(|m| m.state == ModelState::On) {
            backups += 1;
            let unused = row
                .cloud
                .as_ref()
                .and_then(|c| c.usage.as_ref())
                .is_some_and(|u| u.requests == 0.0);
            let never = if unused { " · never used" } else { "" };
            say(format!("Backup {backups}{never}"), StandingTone::Quiet)
        } else {
            say("No model is on here".into(), StandingTone::Quiet)
        };
        out.insert(row.id.clone(), standing);
    }
    out
}

/// Everything wrong with an account, each with what mends it.
pub fn problems(row: &Account, overview: &Overview, now_ms: i64) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(why) = stopped(row) {
        let why = why.map(|w| format!(" ({w})")).unwrap_or_default();
        let money = if row.balance().is_some_and(|b| b.amount < 0.0) {
            " Add money in Verda, then read the accounts again."
        } else {
            ""
        };
        out.push(format!("Verda suspended this account{why}.{money}"));
    } else if let Some(error) = row
        .key_check
        .as_ref()
        .filter(|k| !k.ok)
        .and_then(|k| k.error.as_ref())
    {
        let fix = if row.has_cloud {
            " You can make a new key below."
        } else {
            ""
        };
        out.push(format!("{error}{fix}"));
    }
    if !row.has_key {
        out.push(if row.has_cloud {
            "This account has no chat key. Make one below.".into()
        } else {
            "This account has no chat key. Add one in Edit login.".into()
        });
    }
    if let Some(error) = row
        .cloud_error
        .as_ref()
        .or(row.cloud.as_ref().and_then(|c| c.error.as_ref()))
    {
        out.push(error.clone());
    }
    if !row.has_cloud {
        out.push("Add the Client ID and Secret in Edit login to see the balance.".into());
    }
    let back = |until_ms| {
        until(until_ms, now_ms)
            .map(|u| format!(". Chats come back to it {u}"))
            .unwrap_or_default()
    };
    for bench in &row.account_benches {
        out.push(format!(
            "{} {}{}.",
            row.label,
            bench.text,
            back(bench.until_ms)
        ));
    }
    for model in &row.models {
        if let Some(bench) = &model.bench {
            out.push(format!(
                "{}: this account {}{}.",
                model_name(&model.code, &overview.catalog),
                bench.text,
                back(bench.until_ms)
            ));
        }
    }
    out
}

fn limit_phrase(limit: &RateLimit, short: bool) -> String {
    let rpm = limit.rpm.map_or_else(|| "no request limit".into(), count);
    let tpm = limit.tpm.map_or_else(|| "no token limit".into(), count);
    if short {
        format!("{rpm} and {tpm}")
    } else {
        format!("{rpm} requests and {tpm} tokens a minute")
    }
}

fn limits_sentence(limits: &[&RateLimit], catalog: &[CatalogModel], short: bool) -> String {
    if limits
        .iter()
        .all(|l| l.rpm == limits[0].rpm && l.tpm == limits[0].tpm)
    {
        let tail = if short { "" } else { ", per model" };
        return format!("{}{tail}", limit_phrase(limits[0], short));
    }
    limits
        .iter()
        .map(|l| {
            format!(
                "{} {}",
                model_name(&l.model, catalog),
                limit_phrase(l, short)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `(now, what the next tier gives)`.
pub fn limits(row: &Account, overview: &Overview) -> Option<(String, Option<String>)> {
    let known = |l: &&RateLimit| overview.catalog.iter().any(|m| m.code == l.model);
    let cloud = row.cloud.as_ref()?;
    let mine: Vec<&RateLimit> = cloud.rate_limits.iter().filter(known).collect();
    if mine.is_empty() {
        return None;
    }
    let sentence = limits_sentence(&mine, &overview.catalog, false);
    let now = match cloud.quota_tier {
        Some(tier) => format!("Tier {tier}: {sentence}."),
        None => format!("{}.", capitalise(&sentence)),
    };
    let next = cloud.quota_tier.and_then(|tier| {
        let up = overview
            .tiers
            .as_ref()?
            .iter()
            .find(|t| t.tier == tier + 1)?;
        let limits: Vec<&RateLimit> = up.rate_limits.iter().filter(known).collect();
        (!limits.is_empty()).then(|| {
            format!(
                "Tier {} would give {}.",
                up.tier,
                limits_sentence(&limits, &overview.catalog, true)
            )
        })
    });
    Some((now, next))
}

pub fn usage_line(usage: &Usage) -> String {
    if usage.requests == 0.0 {
        return "No requests in the last 30 days".into();
    }
    let noun = if usage.requests == 1.0 {
        "request"
    } else {
        "requests"
    };
    format!(
        "{} {noun} · {} new tokens · {} cached · {} written",
        count(usage.requests),
        count(usage.input_tokens),
        count(usage.cache_read_tokens),
        count(usage.output_tokens)
    )
}

/// `18 Nov`, or `9 Feb 2025` for another year.
pub fn key_date(iso: &str, now_ms: i64) -> String {
    let Ok(date) = DateTime::parse_from_rfc3339(iso) else {
        return String::new();
    };
    let this_year = DateTime::from_timestamp_millis(now_ms).map(|d| d.year());
    if Some(date.year()) == this_year {
        date.format("%-d %b").to_string()
    } else {
        date.format("%-d %b %Y").to_string()
    }
}

/// The line under the card's heading.
pub fn subtitle(accounts: usize) -> String {
    if accounts == 0 {
        return "When one account is refused, chats move to the next.".into();
    }
    let noun = if accounts == 1 { "account" } else { "accounts" };
    format!("{accounts} {noun} · when one is refused, chats move down the list")
}

pub fn read_ago(read_at_ms: i64, now_ms: i64) -> String {
    let secs = (((now_ms - read_at_ms) as f64 / 1000.0).round() as i64).max(0);
    if secs < 60 {
        format!("Read {secs} s ago")
    } else {
        format!("Read {} min ago", (secs as f64 / 60.0).round() as i64)
    }
}

/// The question before a model is switched, or `None` when it goes at once:
/// turning on always asks, turning off asks for the account chats use.
pub fn flip_question(overview: &Overview, account: &str, code: &str, on: bool) -> Option<String> {
    let row = overview.accounts.iter().find(|a| a.id == account)?;
    let name = model_name(code, &overview.catalog);
    if on {
        return Some(format!(
            "Turn {name} on for {}? Verda needs $1 in the account.",
            row.label
        ));
    }
    if !overview
        .routes
        .iter()
        .any(|r| r.model == code && r.account_id.as_deref() == Some(account))
    {
        return None;
    }
    let next = overview
        .accounts
        .iter()
        .find(|a| a.id != account && can_run(a, code));
    let goes = match next {
        Some(next) => format!("Chats move to {}.", next.label),
        None => "No other account has it on, so chats can't use it.".to_string(),
    };
    Some(format!(
        "Chats use {} for {name}. Turn it off? {goes}",
        row.label
    ))
}

/// `$83.98`.
pub fn balance_text(amount: f64, currency: &str) -> String {
    money(amount, currency)
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
