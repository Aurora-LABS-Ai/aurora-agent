//! The one gate a message passes before anything of it reaches the engine: the
//! model must be one the person has set up, so no turn can fall through to the
//! engine's own shipped default.

use std::future::Future;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use aurora_host::Host;
use aurora_models::Models;

/// Run `turn` only if `model` may be sent with; otherwise say why and never
/// start it (a future does nothing until it is awaited).
pub(crate) async fn with_model<T>(
    host: Arc<dyn Host>,
    model: &str,
    turn: impl Future<Output = Result<T>>,
) -> Result<T> {
    let models = Models::new(host);
    models
        .load()
        .await
        .map_err(|e| anyhow!("the models could not be read: {e}"))?;
    match models.read(|state| state.send_problem(model)) {
        Some(why) => Err(anyhow!("{why}")),
        None => turn.await,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use aurora_models::sample::{self, block_on, Db};
    use serde_json::json;

    use super::*;

    /// A made-up link: what it would send is recorded, nothing is started.
    fn would_send(model: &str) -> (Result<()>, Vec<String>) {
        let mut off = sample::provider("off", "Off", "made-up-key", true);
        off["enabled"] = json!(false);
        let mut db = Db {
            providers: vec![
                sample::provider("mine", "Mine", "made-up-key", true),
                sample::provider("bare", "Bare", "", true),
                off,
            ],
            models: vec![
                sample::model("mine", "a", 0),
                sample::model("bare", "a", 0),
                sample::model("off", "a", 0),
            ],
            ..Db::default()
        };
        db.settings.insert("selectedModel".into(), json!("mine:a"));
        let (host, _) = sample::host(db);
        let sent = RefCell::new(Vec::new());
        let outcome = block_on(with_model(host, model, async {
            sent.borrow_mut().push(model.to_string());
            Ok(())
        }));
        (outcome, sent.into_inner())
    }

    #[test]
    fn a_model_that_is_set_up_is_sent() {
        let (outcome, sent) = would_send("mine:a");
        assert!(outcome.is_ok());
        assert_eq!(sent, ["mine:a"]);
    }

    #[test]
    fn nothing_else_is_sent() {
        for model in [
            "",
            "Select model",
            "mine:gone",
            "nobody:a",
            "off:a",
            "bare:a",
            "fireworks:accounts/fireworks/routers/kimi-k2p6-turbo",
        ] {
            let (outcome, sent) = would_send(model);
            assert!(outcome.is_err(), "`{model}` was let through");
            assert!(sent.is_empty(), "`{model}` was sent");
        }
    }
}
