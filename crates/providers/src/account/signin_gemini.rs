//! What only Antigravity's answers say: its credit and reset tiles, the Gemini
//! windows of each account, and what the account's model list offers.

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::signin_view::{percent_meter, text};
use super::view::{duration, Meter, Tile};

/// The Google One AI credits (only where the plan lists them: an unread figure
/// claims nothing) and the resets Google has saved.
pub(super) fn antigravity_tiles(usage: &Value, now: DateTime<Utc>) -> Vec<Tile> {
    let mut tiles = Vec::new();
    let credits = usage["credits"].as_array().map_or(&[][..], Vec::as_slice);
    let credit = credits
        .iter()
        .find(|c| c["kind"] == "GOOGLE_ONE_AI")
        .or_else(|| credits.first());
    if let Some(credit) = credit {
        let amount = credit["amount"].as_f64().unwrap_or(0.0);
        tiles.push(Tile {
            label: "AI credits".into(),
            value: crate::format::grouped(amount.round() as i64),
            sub: credit["minimumToUse"].as_f64().map_or_else(
                || "Google One AI credits".to_string(),
                |least| format!("Usable from {}", crate::format::grouped(least.round() as i64)),
            ),
        });
    }
    let resets = usage["bankedResets"].as_array().map_or(&[][..], Vec::as_slice);
    let count: u64 = resets.iter().map(|r| r["count"].as_u64().unwrap_or(0)).sum();
    let detail: Vec<String> = resets
        .iter()
        .map(|reset| {
            let what = text(&reset["label"]).unwrap_or("Limit reset");
            let ends = reset["expiresAt"]
                .as_str()
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                .map(|at| (at.with_timezone(&Utc) - now).num_seconds());
            match ends {
                Some(left) if left <= 0 => format!("{what} · expired"),
                Some(left) => format!("{what} · expires in {}", duration(left)),
                None => what.to_string(),
            }
        })
        .collect();
    tiles.push(Tile {
        label: "Saved resets".into(),
        value: if count > 0 { count.to_string() } else { "None".into() },
        sub: if detail.is_empty() {
            "Shown here when Google saves one".into()
        } else {
            detail.join(" · ")
        },
    });
    tiles
}

/// How many models the account offers, the reasoning levels of one counted once.
pub fn picker_tile(catalogue: &Value) -> Option<Tile> {
    let mut seen: Vec<&str> = catalogue["models"]
        .as_array()?
        .iter()
        .filter_map(|model| model["id"].as_str())
        .map(stem)
        .collect();
    seen.sort_unstable();
    seen.dedup();
    Some(Tile {
        label: "In the model picker".into(),
        value: if seen.len() == 1 {
            "1 model".into()
        } else {
            format!("{} models", seen.len())
        },
        sub: "Offered by this account".into(),
    })
}

/// The Gemini group's week and 5 hours, as used.
pub(super) fn gemini_windows(quota: &Value) -> Vec<Meter> {
    let without_bar = |label: &str, words: &str| Meter {
        label: label.to_string(),
        used: None,
        meta: words.to_string(),
    };
    let Some(groups) = quota["groups"].as_array() else {
        return vec![without_bar("Limits", "Couldn't read")];
    };
    let group = groups.iter().find(|g| {
        g["name"]
            .as_str()
            .is_some_and(|n| n.to_lowercase().contains("gemini"))
    });
    [("weekly", "Week"), ("5h", "5 hours")]
        .into_iter()
        .map(|(window, label)| {
            let bucket = group
                .and_then(|g| g["buckets"].as_array())
                .and_then(|all| all.iter().find(|b| b["window"] == window));
            match bucket.and_then(|b| Some((b, b["remainingPercent"].as_f64()?))) {
                Some((bucket, left)) => {
                    let resets_in = bucket["resetsAt"]
                        .as_str()
                        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                        .map(|at| (at.timestamp_millis() - Utc::now().timestamp_millis()) / 1000);
                    percent_meter(label, 100.0 - left, resets_in)
                }
                None => without_bar(label, "Not on this plan"),
            }
        })
        .collect()
}

/// `-low`, `-high`… name a level of one model, not another model.
fn stem(id: &str) -> &str {
    ["-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .find_map(|level| id.strip_suffix(level))
        .unwrap_or(id)
}

/// Rows of the model list this account no longer offers (`antigravityNotOffered`).
pub fn not_offered<'a>(
    catalogue: &Value,
    saved: &'a [(String, String)],
) -> Vec<&'a (String, String)> {
    let offered: std::collections::HashSet<&str> = catalogue["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .flat_map(|id| [id, stem(id)])
        .collect();
    // Nothing to compare with: nothing is called old.
    if offered.is_empty() {
        return Vec::new();
    }
    saved
        .iter()
        .filter(|(key, _)| !offered.contains(key.as_str()) && !offered.contains(stem(key)))
        .collect()
}

/// What the account's own list says about its models, "New" left out.
pub fn notices(catalogue: &Value) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for model in catalogue["models"].as_array().into_iter().flatten() {
        let Some(notice) = text(&model["notice"]) else {
            continue;
        };
        let title = text(&model["noticeTitle"]).unwrap_or("Notice");
        if title.trim().eq_ignore_ascii_case("new") {
            continue;
        }
        let line = format!("{title}: {notice}");
        if !seen.contains(&line) {
            seen.push(line);
        }
    }
    seen
}
