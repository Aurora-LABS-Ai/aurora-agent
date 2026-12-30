//! Which model a chat uses (`lib/thread/thread-model.ts`).

use crate::images::is_image_selection;
use crate::types::{selection, split_selection, Model};
use crate::variants::{antigravity_stem, endpoint_identity, is_endpoint_model_key, split_cursor};

pub const SHORTLIST_MAX: usize = 10;

fn has(models: &[Model], provider: &str, key: &str) -> bool {
    models.iter().any(|m| m.provider_id == provider && m.model_key == key)
}

/// Follows a saved pick to the row that replaced it: a moved Modal endpoint,
/// a folded Antigravity or Cursor variant.
pub fn normalize_selection(pick: &str, models: &[Model]) -> String {
    let Some((provider, key)) = split_selection(pick) else { return pick.to_string() };
    if has(models, provider, key) {
        return pick.to_string();
    }
    if is_endpoint_model_key(key) {
        let identity = endpoint_identity(key);
        return models
            .iter()
            .find(|m| m.provider_id == provider && endpoint_identity(&m.model_key) == identity)
            .map(Model::selection)
            .unwrap_or_else(|| pick.to_string());
    }
    let stem = match provider {
        "antigravity" => antigravity_stem(key).to_string(),
        "cursor" => split_cursor(key).stem,
        _ => return pick.to_string(),
    };
    if stem != key && has(models, provider, &stem) {
        selection(provider, &stem)
    } else {
        pick.to_string()
    }
}

/// Aurora Chat offers only the shortlist, when there is one.
pub fn apply_shortlist(pick: &str, shortlist: &[String], models: &[Model]) -> String {
    if shortlist.is_empty() || shortlist.iter().any(|s| s == pick) || is_image_selection(pick) {
        return pick.to_string();
    }
    shortlist
        .iter()
        .find(|entry| split_selection(entry).is_some_and(|(p, k)| has(models, p, k)))
        .cloned()
        .unwrap_or_else(|| pick.to_string())
}

/// Build has no picture models; a picture pick falls back to a language one.
pub fn apply_build_roster(pick: &str, models: &[Model]) -> String {
    if !is_image_selection(pick) {
        return pick.to_string();
    }
    models.first().map(Model::selection).unwrap_or_else(|| pick.to_string())
}

/// The model a chat shows and sends with. `pinned` is the chat's own, if it
/// has one; `default` seeds a new chat.
pub fn resolve(
    pinned: Option<&str>,
    default: &str,
    chat_surface: bool,
    shortlist: &[String],
    models: &[Model],
) -> String {
    let source = pinned.filter(|p| !p.is_empty()).unwrap_or(default);
    let normalized = normalize_selection(source, models);
    if chat_surface {
        apply_shortlist(&normalized, shortlist, models)
    } else {
        apply_build_roster(&normalized, models)
    }
}

/// The stored shortlist made whole: `provider:model` only, no repeats, capped.
pub fn normalize_shortlist(raw: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw.as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
        let entry = entry.trim();
        if entry.contains(':') && !out.iter().any(|e| e == entry) {
            out.push(entry.to_string());
        }
        if out.len() >= SHORTLIST_MAX {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[(&str, &str)]) -> Vec<Model> {
        list.iter().map(|(p, m)| Model::new(p, m)).collect()
    }

    #[test]
    fn follows_folded_and_decorated_rows() {
        let models = rows(&[("cursor", "cursor-grok-4.6"), ("antigravity", "gemini-4-argon"), ("other", "alpha")]);
        let go = |s| normalize_selection(s, &models);
        assert_eq!(go("antigravity:gemini-4-argon-high"), "antigravity:gemini-4-argon");
        assert_eq!(go("cursor:cursor-grok-4.6-high-fast"), "cursor:cursor-grok-4.6");
        assert_eq!(go("cursor:unknown-high-fast"), "cursor:unknown-high-fast");
        assert_eq!(go("other:alpha-high"), "other:alpha-high");
        let exact = rows(&[("cursor", "company-high")]);
        assert_eq!(normalize_selection("cursor:company-high", &exact), "cursor:company-high");
    }

    #[test]
    fn follows_a_modal_endpoint_within_its_workspace_only() {
        let us = "modal:maya--ep-kimi-k3-server.us-west.modal.direct";
        let moved = rows(&[("modal", "maya--ep-kimi-k3-server.eu-west.modal.direct")]);
        assert_eq!(normalize_selection(us, &moved), "modal:maya--ep-kimi-k3-server.eu-west.modal.direct");
        let other = rows(&[("modal", "cana--ep-kimi-k3-server.eu-west.modal.direct")]);
        assert_eq!(normalize_selection(us, &other), us);
    }

    #[test]
    fn surface_rules() {
        let models = rows(&[("a", "one"), ("b", "two")]);
        let short = vec!["gone:x".to_string(), "b:two".to_string()];
        assert_eq!(resolve(None, "a:one", true, &short, &models), "b:two");
        assert_eq!(resolve(None, "a:one", false, &short, &models), "a:one");
        assert_eq!(resolve(Some("img-x:p"), "a:one", false, &[], &models), "a:one");
        assert_eq!(resolve(Some("img-x:p"), "a:one", true, &short, &models), "img-x:p");
        assert_eq!(resolve(Some(""), "a:one", false, &[], &models), "a:one");
    }

    #[test]
    fn shortlist_is_cleaned() {
        let raw = serde_json::json!(["a:1", " a:1 ", "bad", 3, "b:2"]);
        assert_eq!(normalize_shortlist(&raw), ["a:1", "b:2"]);
    }
}
