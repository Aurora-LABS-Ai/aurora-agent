//! The Providers page of the native window: every provider as a tile, a
//! provider's own page, and its account card.
//!
//! Providers and models themselves live in `aurora-models`; this package draws
//! them and holds what only these screens use.

mod account;
mod add;
mod advanced_tab;
mod backfill;
mod connection;
mod fields;
pub mod format;
mod images;
pub mod models_dev;
mod models_tab;
mod page;
mod parts;
mod picker;
#[cfg(test)]
mod tests_look_only;
#[cfg(test)]
mod tests_words;
pub mod verda;
mod verda_card;
mod wires;

pub use page::ProvidersPage;
