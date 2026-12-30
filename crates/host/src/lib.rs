//! How a part of the window reaches the engine: its named commands and its
//! events. No GPUI and no engine here; `aurora-engine-link` implements it, and
//! [`FakeHost`] stands in for tests and examples.

mod fake;
pub mod places;

pub use async_trait::async_trait;
pub use fake::{Call, FakeHost};
pub use serde_json::Value;

#[async_trait]
pub trait Host: Send + Sync + 'static {
    /// One of the engine's named commands (`engine/src/host_commands/`),
    /// arguments keyed as there (`turn_id` is `turnId`). The error is the
    /// engine's own text.
    async fn call(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value, String>;
    /// Every later event with this name.
    fn events(&self, name: &str) -> async_channel::Receiver<serde_json::Value>;
}
