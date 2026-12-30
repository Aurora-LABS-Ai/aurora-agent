//! What the Modal card works out from the gateway, the saved workspaces and the
//! CLI. The rules are those of `services/providers/modal.ts`.

use std::collections::HashMap;

use aurora_models::Model;
use serde_json::{json, Value};

pub const DEFAULT_REGION: &str = "us-west";
const NICKNAME: &str = "Modal · ";

pub const REGIONS: [(&str, &str); 5] = [
    ("us-west", "US West"),
    ("us-east", "US East"),
    ("ca-central", "Canada Central"),
    ("eu-west", "EU West"),
    ("ap-south", "Asia Pacific South"),
];

pub const WIRES: [(&str, &str, &str); 3] = [
    ("modal", "Chat", "Recommended. Keeps the thinking, and shows the cache."),
    ("modal-messages", "Messages", "Anthropic's format. Shows no cache figures."),
    ("modal-responses", "Responses", "OpenAI's format. Loses the thinking between tools."),
];

pub fn gateway_url(region: &str) -> String {
    format!("https://inference.{region}.modal.direct/v1")
}

/// `None` for an address that is not a regional gateway.
pub fn region_of(base_url: &str) -> Option<String> {
    let lower = base_url.trim().to_lowercase();
    let after = lower.split_once("inference.")?.1;
    let region = after.split_once(".modal.direct")?.0;
    (!region.is_empty() && !region.contains(['.', '/'])).then(|| region.to_string())
}

pub fn workspace_of_key(model_key: &str) -> Option<&str> {
    let (workspace, rest) = model_key.split_once("--")?;
    (!workspace.is_empty() && !rest.is_empty()).then_some(workspace)
}

fn endpoint_name(model_key: &str) -> &str {
    let Some(rest) = model_key.split("--").nth(1) else {
        return model_key;
    };
    let label = rest.split('.').next().unwrap_or(rest);
    let label = label.strip_prefix("ep-").unwrap_or(label);
    label.strip_suffix("-server").unwrap_or(label)
}

/// One endpoint however its host is spelled.
fn identity(model_key: &str) -> String {
    match workspace_of_key(model_key) {
        Some(workspace) => format!("{workspace}/{}", endpoint_name(model_key)),
        None => model_key.to_string(),
    }
}

fn slug(words: &str) -> String {
    words
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn label(endpoint: &Value) -> String {
    let text = |key: &str| endpoint[key].as_str().unwrap_or_default();
    let shown = text("displayName")
        .rsplit(": ")
        .next()
        .unwrap_or_default()
        .trim();
    let name = if shown.is_empty() {
        text("baseModelId").rsplit('/').next().unwrap_or_default()
    } else {
        shown
    };
    let own = text("endpointName");
    if slug(name) == own {
        name.to_string()
    } else {
        format!("{name} · {own}")
    }
}

/// The model row a live endpoint becomes.
fn fresh_row(provider_id: &str, endpoint: &Value) -> Result<Model, String> {
    let key = endpoint["id"]
        .as_str()
        .ok_or("Modal listed an endpoint with no id.")?;
    let mut row = Model::new(provider_id, key);
    row.label = Some(label(endpoint));
    row.context_window = endpoint["contextLength"].as_i64();
    row.supports_vision = endpoint["supportsVision"] == true;
    row.supports_thinking = endpoint["supportsReasoning"] == true;
    row.supports_tool_stream = endpoint["supportsTools"] == true;
    let levels: Vec<&str> = endpoint["reasoningLevels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if let Some(last) = levels.last() {
        let default = if levels.contains(&"high") {
            "high"
        } else {
            last
        };
        let reasoning = json!({
            "type": "effort", "levels": levels, "default": default,
            "supported": ["effort"], "toggleable": false,
        });
        row.reasoning = Some(serde_json::from_value(reasoning).map_err(|e| e.to_string())?);
    }
    Ok(row)
}

/// The live list, keeping what the person set on rows that are still there.
/// The map is old model id to new, for an endpoint whose host changed.
pub fn merge(
    provider_id: &str,
    existing: &[Model],
    fresh: &[Value],
) -> Result<(Vec<Model>, HashMap<String, String>), String> {
    let mut renames = HashMap::new();
    let mut rows = Vec::new();
    for endpoint in fresh {
        let mut row = fresh_row(provider_id, endpoint)?;
        let same = format!(
            "{}/{}",
            endpoint["workspace"].as_str().unwrap_or_default(),
            endpoint["endpointName"].as_str().unwrap_or_default()
        );
        let kept = existing
            .iter()
            .find(|m| m.model_key == row.model_key)
            .or_else(|| existing.iter().find(|m| identity(&m.model_key) == same));
        if let Some(kept) = kept {
            if kept.model_key != row.model_key {
                renames.insert(kept.model_key.clone(), row.model_key.clone());
            }
            row.enabled = kept.enabled;
            row.price_cache_hit_per_mtok = kept.price_cache_hit_per_mtok;
            row.price_cache_miss_per_mtok = kept.price_cache_miss_per_mtok;
            row.price_output_per_mtok = kept.price_output_per_mtok;
            row.price_cache_write_per_mtok = kept.price_cache_write_per_mtok;
            row.price_currency = kept.price_currency.clone();
            row.temperature = kept.temperature;
            row.extra_body = kept.extra_body.clone();
            row.provider_type = kept.provider_type.clone();
            row.max_output_tokens = kept.max_output_tokens;
            row.created_at = kept.created_at.clone();
            if let (Some(new), Some(old)) = (row.reasoning.as_mut(), kept.reasoning.as_ref()) {
                new.default = old.default.clone().or_else(|| new.default.clone());
                new.enabled = old.enabled;
                new.request_mode = old.request_mode.clone();
                new.replay = old.replay.clone();
            }
        }
        rows.push(row);
    }
    Ok((rows, renames))
}

/// A row as a workspace record keeps it.
pub fn saved_row(model: &Model) -> Value {
    let mut row = serde_json::to_value(model).unwrap_or_default();
    if let Some(fields) = row.as_object_mut() {
        for own in ["id", "providerId", "sortOrder", "createdAt", "updatedAt"] {
            fields.remove(own);
        }
        fields.retain(|_, value| !value.is_null());
    }
    row
}

/// Which workspace the provider row is showing.
pub fn current_workspace(nickname: Option<&str>, models: &[Model]) -> Option<String> {
    models
        .iter()
        .find_map(|m| workspace_of_key(&m.model_key))
        .or_else(|| {
            nickname?
                .trim()
                .strip_prefix(NICKNAME)
                .map(str::trim)
                .filter(|w| !w.is_empty())
        })
        .map(str::to_string)
}

/// The nickname to write, unless the person typed their own.
pub fn auto_nickname(current: Option<&str>, workspace: &str) -> Option<String> {
    let ours = current.is_none_or(|n| n.is_empty() || n.starts_with(NICKNAME));
    ours.then(|| format!("{NICKNAME}{workspace}"))
}

#[derive(Debug, PartialEq)]
pub struct Workspace {
    pub name: String,
    /// `None` for one only the CLI knows: choosing it creates its token.
    pub endpoints: Option<u64>,
    pub profile: Option<String>,
}

pub fn options(saved: &Value, profiles: &Value) -> Vec<Workspace> {
    let mut out: Vec<Workspace> = saved["saved"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Workspace {
                name: entry["workspace"].as_str()?.to_string(),
                endpoints: Some(entry["endpointCount"].as_u64().unwrap_or(0)),
                profile: None,
            })
        })
        .collect();
    for profile in profiles.as_array().into_iter().flatten() {
        let (Some(workspace), Some(name)) =
            (profile["workspace"].as_str(), profile["name"].as_str())
        else {
            continue;
        };
        if workspace.is_empty() || out.iter().any(|w| w.name == workspace) {
            continue;
        }
        out.push(Workspace {
            name: workspace.to_string(),
            endpoints: None,
            profile: Some(name.to_string()),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn profile_for(profiles: &Value, workspace: Option<&str>) -> Option<String> {
    let workspace = workspace?;
    profiles
        .as_array()?
        .iter()
        .find(|p| p["workspace"] == workspace)?["name"]
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "maya--ep-kimi-k3-server.us-west.modal.direct";

    fn kimi(id: &str) -> Value {
        json!({"id": id, "endpointName": "kimi-k3", "workspace": "maya",
            "displayName": "MoonshotAI: Kimi K3", "baseModelId": "moonshotai/Kimi-K3",
            "contextLength": 1000, "supportsReasoning": true, "reasoningLevels": ["low", "high", "max"]})
    }

    #[test]
    fn a_gateway_address_names_its_region() {
        assert_eq!(
            region_of(&gateway_url("eu-west")).as_deref(),
            Some("eu-west")
        );
        assert_eq!(
            region_of("https://maya--ep-x-server.us-west.modal.direct/v1"),
            None
        );
    }

    #[test]
    fn what_was_set_on_an_endpoint_survives_a_new_host() {
        let mut old = Model::new("modal", "maya--ep-kimi-k3-server.eu-west.modal.direct");
        old.enabled = false;
        old.price_output_per_mtok = Some(4.0);
        let (rows, renames) = merge("modal", &[old.clone()], &[kimi(KEY)]).unwrap();
        assert_eq!(rows[0].label.as_deref(), Some("Kimi K3"));
        assert!(!rows[0].enabled);
        assert_eq!(rows[0].price_output_per_mtok, Some(4.0));
        assert_eq!(rows[0].max_output_tokens, None);
        assert_eq!(
            rows[0]
                .reasoning
                .as_ref()
                .unwrap()
                .default_text()
                .as_deref(),
            Some("high")
        );
        assert_eq!(renames[&old.model_key], KEY);
    }

    #[test]
    fn a_saved_row_carries_no_ids_or_nulls() {
        let row = saved_row(&Model::new("modal", KEY));
        assert_eq!(row["modelKey"], KEY);
        assert!(row.get("id").is_none() && row.get("label").is_none());
    }

    #[test]
    fn saved_workspaces_and_cli_logins_are_one_list() {
        let saved = json!({"saved": [{"workspace": "maya", "endpointCount": 2}]});
        let profiles =
            json!([{"name": "p1", "workspace": "maya"}, {"name": "p2", "workspace": "ali"}]);
        let all = options(&saved, &profiles);
        assert_eq!(all[0].name, "ali");
        assert_eq!(all[0].profile.as_deref(), Some("p2"));
        assert_eq!(all[1].endpoints, Some(2));
    }

    #[test]
    fn a_typed_nickname_is_left_alone() {
        assert_eq!(auto_nickname(None, "maya").as_deref(), Some("Modal · maya"));
        assert_eq!(auto_nickname(Some("Work"), "maya"), None);
        assert_eq!(
            current_workspace(Some("Modal · maya"), &[]).as_deref(),
            Some("maya")
        );
    }
}
