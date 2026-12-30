//! Providers, models, the picked model and reasoning levels, with no drawing:
//! the composer's model picker and the Providers page both read it from here.
//!
//! [`Models`] is the one owner. It reads and writes through [`aurora_host::Host`].

mod engine;
pub mod fast;
pub mod images;
mod load;
pub mod names;
pub mod order;
pub mod picker;
pub mod presets;
pub mod reasoning;
mod rows;
pub mod selection;
mod store;
pub mod types;
pub mod usage;
pub mod variants;

#[cfg(any(test, feature = "sample"))]
pub mod sample;
#[cfg(test)]
mod tests;

pub use rows::Skipped;
pub use store::{description, Change, Models, State};
pub use types::{selection as selection_of, split_selection, Model, NotReady, Provider, Reasoning};
