//! The Plugins page: MCP servers and Skills.
//!
//! `PluginsPage::new(host, window, cx)`. The window tells it the open project
//! with `set_workspace` and listens for [`PluginsEvent::Back`].

mod commands;
mod directory;
mod form;
mod mcp;
mod model;
mod page;
mod parts;
mod secrets;
mod skills;
#[cfg(test)]
mod tests;

pub use page::{PluginsEvent, PluginsPage, Tab};
