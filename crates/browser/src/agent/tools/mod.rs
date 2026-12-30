//! The tools this browser offers beyond the nineteen. Few, with arguments:
//! every tool's description is paid for in each request that reveals it.
mod act;
mod check;
mod conditions;
mod files;
mod handoff;
mod look;
mod network;
mod reach;

use super::NativeBrowser;
use crate::engine::Page;
use aurora_lib::native::{ToolError, ToolExecutor};
use serde_json::Value;
use std::sync::Arc;

pub(super) fn all(browser: Arc<NativeBrowser>) -> Vec<Arc<dyn ToolExecutor>> {
    vec![
        Arc::new(network::Network(browser.clone())),
        Arc::new(check::Check(browser.clone())),
        Arc::new(conditions::Conditions(browser.clone())),
        Arc::new(act::Act(browser.clone())),
        Arc::new(files::Files(browser.clone())),
        Arc::new(look::Look { browser: browser.clone(), remembered: Default::default() }),
        Arc::new(handoff::Handoff(browser)),
    ]
}

/// The calling conversation's page.
fn page(browser: &NativeBrowser) -> Result<Page, ToolError> {
    browser.existing().ok_or_else(|| ToolError::Execution("no page is open; use browser_navigate first".into()))
}

fn text_arg<'a>(input: &'a Value, name: &str) -> Option<&'a str> {
    input[name].as_str().map(str::trim).filter(|s| !s.is_empty())
}
