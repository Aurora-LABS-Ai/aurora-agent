//! Reading the engine's rows. It writes a value it does not have as `null`,
//! which means the same as leaving the field out, and one row that cannot be
//! read must not take the rest of its list with it.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// A row left out, and why. The reason names a field and never holds a value:
/// these rows carry keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The row's `id`, or `providerId::modelKey`; empty when it had neither.
    pub id: String,
    pub why: String,
}

#[derive(Debug)]
pub struct Rows<T> {
    pub rows: Vec<T>,
    pub skipped: Vec<Skipped>,
}

/// Lists and objects inside a row whose own `null` entries also mean "not
/// there". Anything else inside a row (a person's extra parameters and headers)
/// is left exactly as it is.
const OWN_LISTS: [&str; 3] = ["apiKeys", "customModels", "models"];
const OWN_MAPS: [&str; 5] = ["modelAliases", "modelContextWindows", "modelVision", "modelPricing", "modelReasoning"];

fn drop_null_fields(fields: &mut Map<String, Value>) {
    fields.retain(|_, value| !value.is_null());
}

fn reasoning(value: &mut Value) {
    if let Some(fields) = value.as_object_mut() {
        if fields.get("type").is_some_and(Value::is_null) {
            fields.remove("type");
        }
    }
}

/// The row with every `null` the engine wrote for "nothing" taken out.
pub fn without_nulls(mut row: Value) -> Value {
    let Some(fields) = row.as_object_mut() else { return row };
    drop_null_fields(fields);
    for (name, value) in fields.iter_mut() {
        if OWN_LISTS.contains(&name.as_str()) {
            if let Some(list) = value.as_array_mut() {
                list.retain(|entry| !entry.is_null());
                for entry in list {
                    if let Some(entry) = entry.as_object_mut() {
                        drop_null_fields(entry);
                    }
                }
            }
        } else if OWN_MAPS.contains(&name.as_str()) {
            if let Some(map) = value.as_object_mut() {
                drop_null_fields(map);
                if name == "modelReasoning" {
                    map.values_mut().for_each(reasoning);
                }
            }
        } else if name == "reasoning" {
            reasoning(value);
        }
    }
    row
}

fn id_of(row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
    match (text("id"), text("providerId"), text("modelKey")) {
        (Some(id), _, _) => id.to_string(),
        (None, Some(provider), Some(model)) => format!("{provider}::{model}"),
        _ => String::new(),
    }
}

/// Which field of the row is the unreadable one. Every field of these rows has
/// a default, so each can be tried alone.
fn why<T: DeserializeOwned>(row: &Value) -> String {
    let Some(fields) = row.as_object() else { return "it is not an object".into() };
    let bad = fields.iter().find(|(name, value)| {
        let mut alone = Map::new();
        alone.insert((*name).clone(), (*value).clone());
        serde_json::from_value::<T>(Value::Object(alone)).is_err()
    });
    match bad {
        Some((name, _)) => format!("its `{name}` holds something Aurora cannot read"),
        None => "it is not in the shape Aurora reads".into(),
    }
}

pub fn read_row<T: DeserializeOwned>(row: Value) -> Result<T, Skipped> {
    let row = without_nulls(row);
    let id = id_of(&row);
    let why_not = |row: &Value| why::<T>(row);
    serde_json::from_value(row.clone()).map_err(|_| Skipped { id, why: why_not(&row) })
}

/// Every row that can be read, and the others named. `null` is an empty list.
pub fn read_list<T: DeserializeOwned>(value: Value) -> Result<Rows<T>, String> {
    let list = match value {
        Value::Null => Vec::new(),
        Value::Array(list) => list,
        _ => return Err("it is not a list".into()),
    };
    let mut out = Rows { rows: Vec::new(), skipped: Vec::new() };
    for row in list {
        match read_row(row) {
            Ok(row) => out.rows.push(row),
            Err(skipped) => out.skipped.push(skipped),
        }
    }
    Ok(out)
}
