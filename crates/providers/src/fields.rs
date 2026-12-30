//! What typed text means in the number, list and request-body fields
//! (`provider-advanced-fields.ts`, the model editor in `ProvidersSettings.tsx`).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The number in a field; `None` (unset) for empty or unreadable text.
pub fn number(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

pub fn whole(raw: &str) -> Option<i64> {
    number(raw).map(|n| n.round() as i64).filter(|n| *n > 0)
}

/// `low, medium, high` → the levels, blanks dropped.
pub fn list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `alias=model id` per line; blank and malformed lines are skipped.
pub fn parse_aliases(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(alias, target)| (alias.trim().to_string(), target.trim().to_string()))
        .filter(|(alias, target)| !alias.is_empty() && !target.is_empty())
        .collect()
}

pub fn alias_text(aliases: &BTreeMap<String, String>) -> String {
    aliases
        .iter()
        .map(|(alias, target)| format!("{alias}={target}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A JSON object, or why the text is not one. Empty text is an empty object.
pub fn parse_params(text: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("Extra parameters must be a JSON object, like {\"top_p\": 0.9}.".into()),
        Err(cause) => Err(format!("Not valid JSON: {cause}")),
    }
}

/// A value typed by hand: a number, true/false, null or JSON when it reads as
/// one, else the text as it is.
pub fn smart_value(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::String(String::new());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| Value::String(raw.to_string()))
}

pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The extra request fields from their rows. `reasoning_replay` has its own
/// control and is carried over from `before`.
pub fn extra_body(
    rows: &[(String, String)],
    before: Option<&Map<String, Value>>,
) -> Option<Map<String, Value>> {
    let mut out: Map<String, Value> = rows
        .iter()
        .filter(|(key, _)| !key.trim().is_empty())
        .map(|(key, value)| (key.trim().to_string(), smart_value(value)))
        .collect();
    if let Some(replay) = before.and_then(|m| m.get("reasoning_replay")) {
        out.insert("reasoning_replay".into(), replay.clone());
    }
    Some(out).filter(|m| !m.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aliases_read_and_round_trip() {
        let map = parse_aliases("fast = claude-3-5-haiku-20241022\n\n=nothing\nbroken\nbest=opus");
        assert_eq!(map.len(), 2);
        assert_eq!(map["fast"], "claude-3-5-haiku-20241022");
        assert_eq!(parse_aliases(&alias_text(&map)), map);
    }

    #[test]
    fn extra_parameters_must_be_an_object() {
        assert_eq!(
            parse_params("{\"top_p\": 0.9}").unwrap()["top_p"],
            json!(0.9)
        );
        assert!(parse_params("   ").unwrap().is_empty());
        assert!(parse_params("[1,2]").unwrap_err().contains("JSON object"));
        assert!(parse_params("42").unwrap_err().contains("JSON object"));
        assert!(parse_params("{oops")
            .unwrap_err()
            .contains("Not valid JSON"));
    }

    #[test]
    fn numbers_and_values() {
        assert_eq!(number("0.7"), Some(0.7));
        assert_eq!(number("  "), None);
        assert_eq!(number("abc"), None);
        assert_eq!(whole("262000"), Some(262_000));
        assert_eq!(list(" low, ,high ,"), ["low", "high"]);
        assert_eq!(smart_value("high"), json!("high"));
        assert_eq!(smart_value("123"), json!(123));
        assert_eq!(
            smart_value("{\"type\":\"enabled\"}"),
            json!({"type": "enabled"})
        );
    }

    #[test]
    fn the_replay_key_survives_the_rows() {
        let before = json!({"reasoning_replay": "off", "old": 1});
        let rows = vec![
            ("a".to_string(), "true".to_string()),
            ("  ".to_string(), "x".to_string()),
        ];
        let out = extra_body(&rows, before.as_object()).unwrap();
        assert_eq!(
            Value::Object(out),
            json!({"a": true, "reasoning_replay": "off"})
        );
        assert_eq!(extra_body(&[], None), None);
    }
}
