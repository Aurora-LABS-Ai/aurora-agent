//! "Inspect element": today's own page scripts, run in this page, and what they
//! say brought back through a DevTools binding.
//!
//! The scripts are read out of the engine's source, so a pick here carries the
//! same fields, cut the same way, as one in today's window.
use super::events::PageEvent;
use super::shared::Shared;
use super::Page;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const PAGE_HELPERS: &str = include_str!("../../../../engine/src/services/browser_pages.rs");
const DESKTOP: &str = include_str!("../../../../engine/src/services/browser_runtime.rs");

/// The page's one way out, under this name.
const BINDING: &str = "auroraPicked";

/// Today's `invoke` goes to Tauri, which is not here: the two calls the
/// inspector makes go to the binding.
const BRIDGE: &str = "(() => { const ns = window.__aurora; if (!ns) return; ns.invoke = (cmd, args) => { \
    if (cmd === 'aurora_record_picked_element' || cmd === 'browser_deactivate_inspector') \
    window.auroraPicked(JSON.stringify({ cmd, args })); return Promise.resolve(); }; })();";

/// The text of `const <name>: &str = r#"…"#;` in a source file.
fn script(source: &'static str, name: &str) -> Result<&'static str, String> {
    let opening = format!("const {name}: &str = r#\"");
    source
        .split_once(&opening)
        .and_then(|(_, rest)| rest.split_once("\"#;"))
        .map(|(body, _)| body)
        .ok_or_else(|| format!("the page script {name} is not where it was"))
}

/// Everything to run to turn the inspector on, outlined in `accent`.
fn activate(accent: &str, on_accent: &str) -> Result<String, String> {
    let helpers = script(PAGE_HELPERS, "BROWSER_INIT_SCRIPT")?;
    let inspector = script(DESKTOP, "INSPECTOR_ACTIVATE_SCRIPT")?
        .replace("__ACCENT_FG__", on_accent)
        .replace("__ACCENT__", accent);
    // The helpers do nothing when the page already has them.
    Ok(format!("{helpers}\n;{BRIDGE}\n;{inspector}"))
}

/// What the binding was called with, as an event. A page can call it too, so
/// nothing is taken while the person is not inspecting.
pub(super) fn heard(shared: &Shared, params: &Value) {
    if params["name"] != BINDING || !shared.inspecting.load(Ordering::Acquire) {
        return;
    }
    let Some(said) = params["payload"].as_str().and_then(|p| serde_json::from_str::<Value>(p).ok()) else {
        return;
    };
    match said["cmd"].as_str() {
        Some("aurora_record_picked_element") if said["args"]["payload"]["selector"].is_string() => {
            shared.send(PageEvent::Picked(said["args"]["payload"].clone()));
        }
        Some("browser_deactivate_inspector") => shared.send(PageEvent::InspectEnded),
        _ => {}
    }
}

impl Page {
    /// Outline what the pointer is over and report what is clicked, until
    /// turned off. A new document starts without it.
    pub async fn inspect(&self, on: bool, accent: &str, on_accent: &str) -> Result<(), String> {
        self.shared.inspecting.store(on, Ordering::Release);
        let expression = if on {
            self.devtools("Runtime.addBinding", json!({ "name": BINDING })).await?;
            activate(accent, on_accent)?
        } else {
            script(DESKTOP, "INSPECTOR_DEACTIVATE_SCRIPT")?.to_owned()
        };
        self.evaluate(&expression).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests;
