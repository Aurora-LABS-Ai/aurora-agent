//! "Most used": a pick's score halves every 14 days (`lib/model/model-usage.ts`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The engine preference it is kept under.
pub const USAGE_KEY: &str = "agw:model-recent";
const HALF_LIFE_MS: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Use {
    pub score: f64,
    pub last: i64,
    pub uses: f64,
}

pub type UsageMap = BTreeMap<String, Use>;

fn decay(score: f64, last: i64, now: i64) -> f64 {
    if score <= 0.0 {
        return 0.0;
    }
    score * 0.5f64.powf((now - last).max(0) as f64 / HALF_LIFE_MS)
}

pub fn frecency(usage: Option<&Use>, now: i64) -> f64 {
    usage.map_or(0.0, |u| decay(u.score, u.last, now))
}

pub fn bump(usage: &mut UsageMap, key: &str, now: i64) {
    let before = usage.get(key).copied();
    let score = before.map_or(0.0, |b| decay(b.score, b.last, now)) + 1.0;
    let uses = before.map_or(0.0, |b| b.uses) + 1.0;
    usage.insert(key.to_string(), Use { score, last: now, uses });
}

/// The `limit` most used of `keys`; never-used ones are left out.
pub fn rank<'a>(keys: impl IntoIterator<Item = &'a str>, usage: &UsageMap, now: i64, limit: usize) -> Vec<String> {
    let mut ranked: Vec<(&str, f64, i64)> = keys
        .into_iter()
        .filter_map(|key| {
            let u = usage.get(key)?;
            let score = frecency(Some(u), now);
            (score > 0.0).then_some((key, score, u.last))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)));
    ranked.into_iter().take(limit).map(|(key, ..)| key.to_string()).collect()
}

/// Reads the stored JSON, including the older form that kept only a time.
pub fn parse(text: &str) -> UsageMap {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else { return UsageMap::new() };
    map.into_iter()
        .filter_map(|(key, value)| {
            if let Some(last) = value.as_i64() {
                return (last > 0).then_some((key, Use { score: 1.0, last, uses: 1.0 }));
            }
            let score = value.get("score")?.as_f64().filter(|s| *s > 0.0)?;
            let last = value.get("last")?.as_f64()? as i64;
            let uses = value.get("uses").and_then(Value::as_f64).unwrap_or(1.0);
            Some((key, Use { score, last, uses }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    #[test]
    fn scores_halve_and_rank_by_score_then_time() {
        let mut usage = UsageMap::new();
        bump(&mut usage, "old", 0);
        bump(&mut usage, "old", 0);
        bump(&mut usage, "new", 28 * DAY);
        // old: 2 halved twice = 0.5 against new's 1.
        assert_eq!(rank(["old", "new", "never"], &usage, 28 * DAY, 5), ["new", "old"]);
        assert_eq!(rank(["old", "new"], &usage, 28 * DAY, 1), ["new"]);
    }

    #[test]
    fn reads_the_old_and_new_stored_forms() {
        let usage = parse(r#"{"a": 5, "b": {"score": 2, "last": 7, "uses": 3}, "c": {"score": 0, "last": 1}}"#);
        assert_eq!(usage.len(), 2);
        assert_eq!(usage["a"], Use { score: 1.0, last: 5, uses: 1.0 });
        assert!(parse("nonsense").is_empty());
    }
}
