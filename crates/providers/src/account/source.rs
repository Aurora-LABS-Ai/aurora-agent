//! The providers that read an account with the key on their row: what each one
//! asks the engine, what it says before there is an answer, and how the answer
//! becomes a [`View`] (`DeepSeekProviderCard`, `KenariUsageCard`,
//! `MinimaxUsageCard`).

use aurora_models::Provider;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use super::view::{ago, duration, rate_window, Meter, Tile, Tone, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    DeepSeek,
    Kenari,
    Minimax,
}

pub struct Words {
    pub refresh: &'static str,
    pub website: &'static str,
    pub url: &'static str,
    /// Under the name with no key, while reading, and when the read failed.
    pub no_key: &'static str,
    pub reading: &'static str,
    pub failed: &'static str,
    /// In the body with no key.
    pub hint: Option<&'static str>,
}

impl Source {
    pub fn of(provider: &Provider) -> Option<Source> {
        let kind = provider
            .provider_type
            .as_deref()
            .unwrap_or("")
            .to_lowercase();
        if provider.id == "minimax" || kind == "minimax" {
            Some(Source::Minimax)
        } else if provider.id == "kenari" || kind.starts_with("kenari") {
            Some(Source::Kenari)
        } else if provider.id == "deepseek"
            || matches!(
                kind.as_str(),
                "deepseek" | "deepseek-messages" | "deepseek-responses"
            )
        {
            Some(Source::DeepSeek)
        } else {
            None
        }
    }

    pub fn words(self) -> Words {
        match self {
            Source::DeepSeek => Words {
                refresh: "Refresh balance",
                website: "Open your DeepSeek usage page",
                url: "https://platform.deepseek.com/usage",
                no_key: "Add a key below to see what is left on the account",
                reading: "Reading balance…",
                failed: "Could not read the balance",
                hint: Some("Paste your key below to see your balance."),
            },
            Source::Kenari => Words {
                refresh: "Refresh plan usage",
                website: "Open your kenari usage page",
                url: "https://kenari.id/usage",
                no_key: "Add your API key to see how much of the plan is left",
                reading: "Reading plan quota…",
                failed: "Plan quota could not be read",
                hint: None,
            },
            Source::Minimax => Words {
                refresh: "Refresh plan usage",
                website: "Open your MiniMax console",
                url: "https://platform.minimax.io",
                no_key: "Add a key below to see what the plan has left",
                reading: "Reading plan usage…",
                failed: "Could not read plan usage",
                hint: Some("Paste your key below to see what is left of your plan."),
            },
        }
    }

    /// The command and its arguments.
    pub fn request(self, key: &str, base_url: &str) -> (&'static str, Value) {
        match self {
            Source::DeepSeek => (
                "deepseek_balance_get",
                json!({"apiKey": key, "baseUrl": base_url}),
            ),
            Source::Kenari => ("kenari_usage", json!({"apiKey": key})),
            Source::Minimax => ("minimax_usage_get", json!({"apiKey": key})),
        }
    }

    /// `read_at` is when the answer arrived, for those that do not say.
    pub fn view(self, answer: &Value, read_at: i64, now: DateTime<Utc>) -> View {
        match self {
            Source::DeepSeek => deepseek(answer, read_at, now),
            Source::Kenari => kenari(answer),
            Source::Minimax => minimax(answer, read_at, now.timestamp_millis()),
        }
    }
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn money(currency: &str, amount: f64) -> String {
    match currency {
        "CNY" => format!("¥{amount:.2}"),
        "USD" => format!("${amount:.2}"),
        _ => format!("{amount:.2} {currency}"),
    }
}

fn deepseek(answer: &Value, read_at: i64, now: DateTime<Utc>) -> View {
    let (peak, changes_in) = rate_window(now);
    let wallets: Vec<(&str, f64, f64, f64)> = answer["balances"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| {
            let n = |key: &str| number(&w[key]).unwrap_or(0.0);
            (
                w["currency"].as_str().unwrap_or(""),
                n("total"),
                n("granted"),
                n("toppedUp"),
            )
        })
        .collect();
    let wallet = |&(currency, total, granted, paid): &(&str, f64, f64, f64)| Tile {
        label: format!("{currency} balance"),
        value: money(currency, total),
        sub: if granted > 0.0 {
            format!(
                "{} granted · {} paid in",
                money(currency, granted),
                money(currency, paid)
            )
        } else {
            format!("{} paid in", money(currency, paid))
        },
    };
    let mut tiles: Vec<Tile> = wallets.iter().take(2).map(wallet).collect();
    // One wallet: the second tile says what it is made of, not nothing.
    if let [(currency, _, granted, paid)] = wallets[..] {
        tiles.push(Tile {
            label: "Paid in".into(),
            value: money(currency, paid),
            sub: format!("{} granted", money(currency, granted)),
        });
    }
    tiles.push(Tile {
        label: "Rate now".into(),
        value: if peak { "Peak" } else { "Off-peak" }.into(),
        sub: format!(
            "{} in {}",
            if peak { "off-peak" } else { "peak" },
            duration(changes_in)
        ),
    });
    let read = number(&answer["fetchedAtMs"]).map_or(read_at, |ms| ms as i64);
    let rate = if peak {
        "Peak hours: DeepSeek charges double. Aurora's costs show the normal rate."
    } else {
        "Peak hours cost double: 01:00–04:00 and 06:00–10:00 UTC on weekdays."
    };
    View {
        badge: (answer["isAvailable"] == json!(false)).then_some(("Out of balance", Tone::Warning)),
        subtitle: format!("Updated {} ago · billed per token, no quota window", ago(read, now.timestamp_millis())),
        tiles,
        notes: vec![rate.to_string()],
        ..View::default()
    }
}

/// `Rp 1,234,567`.
fn rupiah(amount: f64) -> String {
    format!("Rp {}", crate::format::grouped(amount.round() as i64))
}

fn kenari(answer: &Value) -> View {
    let windows = [
        ("window_5h", "Right now"),
        ("window_week", "This week"),
        ("window_month", "This month"),
    ];
    let mut meters: Vec<Meter> = windows
        .iter()
        .filter(|(key, _)| answer[*key].is_object())
        .map(|(key, label)| {
            let window = &answer[*key];
            // Held to the track: past it reads as a drawing fault.
            let used = number(&window["used_frac"]).unwrap_or(0.0).clamp(0.0, 1.0);
            let mut meta = format!("{}% used", (used * 100.0).round());
            if let (Some(left), Some(budget)) = (
                number(&window["remaining_rp"]),
                number(&window["budget_rp"]),
            ) {
                meta.push_str(&format!(" · {} of {} left", rupiah(left), rupiah(budget)));
            }
            if let Some(secs) = number(&window["resets_in_secs"]) {
                meta.push_str(&if secs <= 0.0 {
                    " · resets now".to_string()
                } else {
                    format!(" · resets in {}", duration(secs as i64))
                });
            }
            Meter {
                label: (*label).into(),
                used: Some(used as f32),
                meta,
            }
        })
        .collect();
    let no_window = meters.is_empty();
    let coupon = &answer["coupon"];
    if coupon.is_object() {
        let mut meta = number(&coupon["remaining_rp"]).map_or_else(
            || "No spending limit".to_string(),
            |left| format!("{} left", rupiah(left)),
        );
        if let Some(until) = number(&coupon["expires_at_ms"])
            .and_then(|ms| DateTime::from_timestamp_millis(ms as i64))
        {
            meta.push_str(&format!(
                " · expires {}",
                until.with_timezone(&chrono::Local).format("%-d %b %Y")
            ));
        }
        let label = text(&coupon["name"])
            .map_or_else(|| "Coupon".to_string(), |name| format!("Coupon · {name}"));
        meters.push(Meter {
            label,
            used: None,
            meta,
        });
    }
    let plan = text(&answer["plan_name"]).map(str::to_string);
    let notes = (no_window && !coupon.is_object())
        .then(|| {
            if plan.is_some() {
                "This plan sets no quota window — usage is billed from your balance."
            } else {
                "No active plan — usage is billed from your balance."
            }
            .to_string()
        })
        .into_iter()
        .collect();
    let footer = number(&answer["alert_pct"])
        .map(|pct| format!("Your quota alert fires at {pct}%"))
        .into_iter()
        .collect();
    View {
        plan,
        badge: (answer["near_limit"] == json!(true)).then_some(("Near limit", Tone::Warning)),
        subtitle: "Plan quota, read with your API key".into(),
        meters,
        notes,
        footer,
        ..View::default()
    }
}

/// Only the `general` window: a coding agent never spends the video one.
fn minimax(answer: &Value, read_at: i64, now_ms: i64) -> View {
    let general = answer["quotas"].as_array().into_iter().flatten().find(|q| {
        q["modelName"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case("general"))
    });
    let Some(quota) = general else {
        return View {
            badge: Some(("Pay as you go", Tone::Neutral)),
            subtitle: "This key bills per token, not from a plan".into(),
            notes: vec!["No plan on this key. You pay for what you use.".into()],
            ..View::default()
        };
    };
    // The plan reports what is left; every meter here draws what is spent.
    let meter = |label: &str, left: &str, resets: &str| {
        let left = number(&quota[left]).unwrap_or(0.0).clamp(0.0, 100.0);
        let mut meta = format!("{}% used", (100.0 - left).round());
        if let Some(ms) = number(&quota[resets]) {
            meta.push_str(&if ms <= 0.0 {
                " · resets now".to_string()
            } else {
                format!(" · resets in {}", duration((ms / 1000.0).round() as i64))
            });
        }
        Meter {
            label: label.into(),
            used: Some(((100.0 - left) / 100.0) as f32),
            meta,
        }
    };
    View {
        plan: Some("Token Plan".into()),
        subtitle: format!("Updated {} ago", ago(read_at, now_ms)),
        meters: vec![
            meter(
                "Right now",
                "intervalRemainingPercent",
                "intervalResetsInMs",
            ),
            meter("This week", "weeklyRemainingPercent", "weeklyResetsInMs"),
        ],
        ..View::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    #[test]
    fn one_wallet_still_fills_three_tiles() {
        let answer = json!({"isAvailable": false, "balances": [{"currency": "USD", "total": 8.99, "granted": 0, "toppedUp": 10}]});
        let view = Source::DeepSeek.view(&answer, now().timestamp_millis(), now());
        assert_eq!(view.badge, Some(("Out of balance", Tone::Warning)));
        let tiles: Vec<(&str, &str)> = view
            .tiles
            .iter()
            .map(|t| (t.label.as_str(), t.value.as_str()))
            .collect();
        assert_eq!(
            tiles,
            [
                ("USD balance", "$8.99"),
                ("Paid in", "$10.00"),
                ("Rate now", "Off-peak")
            ]
        );
    }

    #[test]
    fn kenari_draws_only_the_windows_the_plan_caps() {
        let answer = json!({"plan_name": "Studio", "window_5h": null,
            "window_week": {"used_frac": 1.4, "remaining_rp": 0, "budget_rp": 250000, "resets_in_secs": 90000},
            "near_limit": true, "alert_pct": 80});
        let view = Source::Kenari.view(&answer, 0, now());
        assert_eq!(view.meters.len(), 1);
        assert_eq!(view.meters[0].used, Some(1.0));
        assert_eq!(
            view.meters[0].meta,
            "100% used · Rp 0 of Rp 250,000 left · resets in 1d 1h"
        );
        assert_eq!(view.footer, ["Your quota alert fires at 80%"]);
    }

    #[test]
    fn a_plan_with_no_window_says_so() {
        let view = Source::Kenari.view(&json!({}), 0, now());
        assert_eq!(
            view.notes,
            ["No active plan — usage is billed from your balance."]
        );
    }

    #[test]
    fn minimax_turns_what_is_left_into_what_is_used() {
        let answer = json!({"quotas": [
            {"modelName": "video", "intervalRemainingPercent": 0},
            {"modelName": "General", "intervalRemainingPercent": 75, "weeklyRemainingPercent": 100, "intervalResetsInMs": 3_600_000}
        ]});
        let view = Source::Minimax.view(&answer, now().timestamp_millis(), now());
        assert_eq!(view.meters[0].meta, "25% used · resets in 1h");
        assert_eq!(view.meters[1].meta, "0% used");
    }

    #[test]
    fn a_key_with_no_token_plan_is_not_an_error() {
        let view = Source::Minimax.view(&json!({"quotas": []}), 0, now());
        assert_eq!(view.badge, Some(("Pay as you go", Tone::Neutral)));
        assert!(view.meters.is_empty());
    }

    #[test]
    fn the_key_and_address_go_to_the_command() {
        let (command, args) = Source::DeepSeek.request("made-up", "https://proxy.test");
        assert_eq!(command, "deepseek_balance_get");
        assert_eq!(args["baseUrl"], "https://proxy.test");
    }
}
