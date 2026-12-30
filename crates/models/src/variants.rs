//! One model published under several ids: Cursor's effort/fast suffixes,
//! Antigravity's level suffix, and a Modal endpoint's regional hostnames.
//! (`cursor-variants.ts`, `cursor-run.ts`, `antigravity.ts`, `modal.ts`.)

const CURSOR_EFFORTS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "extra", "max"];
/// Longest first, so `-xhigh` is read before `-high`.
const CURSOR_MODIFIERS: [&str; 10] =
    ["thinking", "minimal", "medium", "xhigh", "extra", "high", "none", "fast", "low", "max"];
const ANTIGRAVITY_LEVELS: [&str; 4] = ["low", "medium", "high", "xhigh"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CursorParts {
    pub stem: String,
    pub thinking: bool,
    pub effort: Option<String>,
    pub fast: bool,
}

pub fn split_cursor(model_id: &str) -> CursorParts {
    let mut parts = CursorParts::default();
    let mut stem = model_id;
    loop {
        let found = CURSOR_MODIFIERS.iter().find_map(|modifier| {
            let cut = stem.len().checked_sub(modifier.len() + 1)?;
            let tail = stem.get(cut..)?;
            (tail.starts_with('-') && tail[1..].eq_ignore_ascii_case(modifier)).then_some((cut, *modifier))
        });
        let Some((cut, modifier)) = found else { break };
        stem = &stem[..cut];
        match modifier {
            "thinking" => parts.thinking = true,
            "fast" => parts.fast = true,
            effort if parts.effort.is_none() => parts.effort = Some(effort.to_string()),
            _ => {}
        }
    }
    parts.stem = stem.to_string();
    parts
}

/// Whether Cursor's catalogue (`ids`) has a fast run of `picked` that keeps the
/// model's current thinking and effort.
pub fn cursor_fast_available(picked: &str, reasoning: Option<&crate::Reasoning>, ids: &[String]) -> bool {
    let own = split_cursor(picked);
    let variants: Vec<CursorParts> =
        ids.iter().map(|id| split_cursor(id)).filter(|v| v.stem == own.stem).collect();
    if variants.is_empty() {
        return false;
    }
    let has_thinking = variants.iter().any(|v| v.thinking);
    let thinking_only = has_thinking && variants.iter().all(|v| v.thinking);
    let thinking = if has_thinking {
        thinking_only || reasoning.map_or(own.thinking, |r| r.is_on())
    } else {
        own.thinking
    };
    let effort = reasoning
        .filter(|r| r.kind == "effort")
        .and_then(|r| r.default.as_ref())
        .and_then(|d| d.as_str())
        .map(str::to_string)
        .or(own.effort);
    variants
        .iter()
        .any(|v| v.fast && v.thinking == thinking && v.effort == effort)
}

/// Cursor's effort words, in ladder order, that `ids` offer for `stem`.
pub fn cursor_efforts(stem: &str, ids: &[String]) -> Vec<&'static str> {
    let variants: Vec<CursorParts> = ids.iter().map(|id| split_cursor(id)).filter(|v| v.stem == stem).collect();
    CURSOR_EFFORTS
        .into_iter()
        .filter(|e| variants.iter().any(|v| v.effort.as_deref() == Some(e)))
        .collect()
}

/// `gemini-4-argon-high` → `gemini-4-argon`.
pub fn antigravity_stem(id: &str) -> &str {
    ANTIGRAVITY_LEVELS
        .iter()
        .find_map(|level| id.strip_suffix(level)?.strip_suffix('-'))
        .unwrap_or(id)
}

pub fn is_endpoint_model_key(key: &str) -> bool {
    key.contains("--") && key.to_lowercase().contains(".modal.direct")
}

fn workspace_of(key: &str) -> Option<&str> {
    let mut parts = key.split("--");
    let workspace = parts.next()?;
    let rest = parts.next()?;
    (!workspace.is_empty() && !rest.is_empty()).then_some(workspace)
}

/// `kimi-k3` from `maya--ep-kimi-k3-server.us-west.modal.direct`.
pub fn endpoint_name(key: &str) -> &str {
    let Some(rest) = key.split("--").nth(1).filter(|r| !r.is_empty()) else { return key };
    let label = rest.split('.').next().unwrap_or(rest);
    let label = label.strip_prefix("ep-").unwrap_or(label);
    label.strip_suffix("-server").unwrap_or(label)
}

/// What an endpoint is, whichever region serves it.
pub fn endpoint_identity(key: &str) -> String {
    match workspace_of(key) {
        Some(workspace) => format!("{workspace}/{}", endpoint_name(key)),
        None => key.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_ids_split_into_stem_and_run() {
        let p = split_cursor("cursor-grok-4.6-thinking-xhigh-fast");
        assert_eq!(p.stem, "cursor-grok-4.6");
        assert!(p.thinking && p.fast);
        assert_eq!(p.effort.as_deref(), Some("xhigh"));
        assert_eq!(split_cursor("plain-model").stem, "plain-model");
    }

    #[test]
    fn fast_needs_a_matching_fast_run() {
        let ids: Vec<String> = ["m-high", "m-high-fast", "m-low"].map(String::from).to_vec();
        assert!(cursor_fast_available("m-high", None, &ids));
        assert!(!cursor_fast_available("m-low", None, &ids));
        assert!(!cursor_fast_available("other", None, &ids));
    }

    #[test]
    fn antigravity_and_modal_identities() {
        assert_eq!(antigravity_stem("gemini-4-argon-xhigh"), "gemini-4-argon");
        assert_eq!(antigravity_stem("claude-thinking"), "claude-thinking");
        let us = "maya--ep-kimi-k3-server.us-west.modal.direct";
        assert!(is_endpoint_model_key(us));
        assert!(!is_endpoint_model_key("vendor--model-a"));
        assert_eq!(endpoint_identity(us), "maya/kimi-k3");
        assert_eq!(endpoint_identity("maya--ep-kimi-k3-server.eu-west.modal.direct"), "maya/kimi-k3");
    }
}
