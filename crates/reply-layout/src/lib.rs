//! Reply layouts: the `aurora-ui` language and the single-block fences a model
//! lays a reply out with.
//!
//! The parser needs no window. With the `ui` feature (on by default) `view`
//! draws a block; see `READY.md`.

pub mod fallback;
pub mod fence;
pub mod formula;
pub mod lang;
pub mod live;
pub mod plot;
pub mod report;
pub mod split;
pub mod text;

#[cfg(test)]
mod tests;
#[cfg(feature = "ui")]
mod ui;

#[cfg(feature = "ui")]
pub use ui::{view, Inline};

pub use fence::{parse_kind, Block, Body, Kind};
pub use lang::model::{Page, Part, PartKind};
pub use lang::parse_ui;

/// A single-block fence by its info word; `None` for any other fence.
pub fn parse_fence(language: &str, source: &str, closed: bool) -> Option<Block> {
    Some(parse_kind(Kind::of_language(language)?, source, closed))
}

/// Whether a fence's info word is one of ours.
pub fn handles(language: &str) -> bool {
    language == lang::LANGUAGE || Kind::of_language(language).is_some()
}
