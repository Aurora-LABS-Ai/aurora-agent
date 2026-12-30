//! The native window's settings page: a list of pages on the left, a search
//! box, and the pages themselves. Built from `aurora-ui`, styled by
//! `aurora-theme`, reaching the engine only through `aurora-host`.

mod block;
pub mod catalog;
mod commands;
mod controls;
mod file_icons;
mod look;
mod page;
mod pages;
pub mod search;
mod store;
mod tool_icon_choice;
mod view_state;

#[cfg(test)]
mod tests;

pub use catalog::{Entry, PageId, CATALOG};
pub use page::{Destination, SettingsEvent, SettingsPage};
