//! One module per settings page.

pub(crate) mod about;
pub(crate) mod agent;
pub(crate) mod diagnostics;
pub(crate) mod lights;
mod model_options;
pub(crate) mod preferences;
pub(crate) mod profile;
pub(crate) mod tools;

pub(crate) use model_options::options as model_options;
