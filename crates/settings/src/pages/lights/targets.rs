//! Which strip a row points at, and turning a found strip into a saved one
//! (today's `lib/lights/targets.ts`).

use serde_json::{json, Value};

pub(crate) const ALL: &str = "all";

fn ids(strips: &[Value]) -> impl Iterator<Item = &str> {
    strips.iter().filter_map(|s| s["id"].as_str())
}

/// The picker value of a saved target: one known strip, or every strip.
pub(crate) fn picked(target: &Value, strips: &[Value]) -> String {
    let known: Vec<&str> = target["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| ids(strips).any(|s| s == *id))
        .collect();
    match (target["kind"].as_str(), known.as_slice()) {
        (Some("strips"), [one]) => (*one).to_string(),
        _ => ALL.to_string(),
    }
}

pub(crate) fn target(value: &str) -> Value {
    if value == ALL {
        json!({ "kind": "all" })
    } else {
        json!({ "kind": "strips", "ids": [value] })
    }
}

fn address(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_uppercase()
}

fn same_address(a: &Value, b: &Value) -> bool {
    let a = address(a.as_str().unwrap_or(""));
    !a.is_empty() && a == address(b.as_str().unwrap_or(""))
}

/// Found strips that are not saved yet.
pub(crate) fn new_strips<'a>(found: &'a [Value], strips: &[Value]) -> Vec<&'a Value> {
    found
        .iter()
        .filter(|f| !strips.iter().any(|s| same_address(&s["address"], &f["address"])))
        .collect()
}

/// `strip-N` with the lowest free N: the default moments point at strip-1 and
/// strip-2, so the first two added land where they are expected.
pub(crate) fn strip_from_found(found: &Value, strips: &[Value]) -> Value {
    let mut n = 1;
    while ids(strips).any(|id| id == format!("strip-{n}")) {
        n += 1;
    }
    let name = found["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
    json!({
        "id": format!("strip-{n}"),
        "name": name.map_or_else(|| format!("Strip {n}"), str::to_string),
        "address": found["address"],
    })
}

#[cfg(test)]
mod tests {
    use super::{new_strips, picked, strip_from_found, target};
    use serde_json::{json, Value};

    fn strips() -> Vec<Value> {
        vec![
            json!({ "id": "strip-1", "name": "Middle", "address": "AA:BB:CC:00:00:01" }),
            json!({ "id": "strip-3", "name": "Side", "address": "AA:BB:CC:00:00:03" }),
        ]
    }

    #[test]
    fn a_target_maps_to_one_choice_and_back() {
        assert_eq!(picked(&json!({ "kind": "all" }), &strips()), "all");
        assert_eq!(picked(&target("strip-3"), &strips()), "strip-3");
        let gone = json!({ "kind": "strips", "ids": ["strip-9"] });
        assert_eq!(picked(&gone, &strips()), "all");
        let two = json!({ "kind": "strips", "ids": ["strip-1", "strip-3"] });
        assert_eq!(picked(&two, &strips()), "all");
        assert_eq!(target("all"), json!({ "kind": "all" }));
    }

    #[test]
    fn found_strips_skip_saved_ones_and_take_the_lowest_free_id() {
        let found = vec![
            json!({ "address": "aa-bb-cc-00-00-01", "name": null }),
            json!({ "address": "AA:BB:CC:00:00:02", "name": "  " }),
        ];
        let new = new_strips(&found, &strips());
        assert_eq!(new.len(), 1);
        assert_eq!(
            strip_from_found(new[0], &strips()),
            json!({ "id": "strip-2", "name": "Strip 2", "address": "AA:BB:CC:00:00:02" })
        );
    }
}
