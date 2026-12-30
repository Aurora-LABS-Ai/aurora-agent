//! Closing the engine: stop running turns, give them a moment to save, then
//! end what the engine started.

use std::sync::Arc;
use std::time::Duration;

use aurora_lib::native::{self, AgentRegistry, MCP_MANAGER};
use tokio::sync::mpsc::UnboundedSender;

use crate::sink::Raw;
use crate::Inner;

/// How long quitting waits for stopped turns to save.
const STOP_WAIT: Duration = Duration::from_secs(3);

impl Drop for Inner {
    fn drop(&mut self) {
        let Some(runtime) = self.runtime.take() else { return };
        let registry = self.registry.clone();
        let raw = self.raw.clone();
        // Its own thread: the last handle may be dropped inside another
        // async runtime, where blocking is not allowed.
        let closing = std::thread::spawn(move || {
            runtime.block_on(stop_work(&registry, &raw));
            // Not a plain drop: that waits for every blocking task.
            runtime.shutdown_timeout(Duration::from_secs(1));
        });
        if closing.join().is_err() {
            native::log_warn("native-window", "the engine did not shut down cleanly");
        }
    }
}

async fn stop_work(registry: &Arc<AgentRegistry>, raw: &UnboundedSender<Raw>) {
    let running = registry.active_conversation_turns();
    for turn in &running {
        registry.cancel(&turn.turn_id);
    }
    // Nothing left waiting may pass for a yes. Fails only if the pump is
    // gone, and with it every request it held.
    let _ = raw.send(Raw::RefuseAll);
    let idle = async {
        for turn in &running {
            registry.wait_thread_idle(&turn.thread_id).await;
        }
    };
    if tokio::time::timeout(STOP_WAIT, idle).await.is_err() {
        native::log_warn("native-window", "a stopped turn was still saving at close");
    }
    registry.subagent_tasks().kill_all();
    // Words typing help learned and has not written yet.
    crate::local_help::flush_typing();
    // A speech program still loaded is ended here, not left to Windows.
    crate::speech_commands::shutdown().await;
    for server in MCP_MANAGER.list() {
        if let Err(error) = MCP_MANAGER.disconnect_server(&server.config.id) {
            native::log_warn("native-window", &format!("could not stop an MCP server: {error}"));
        }
    }
    // Let the closed connections end their processes before the runtime goes.
    tokio::time::sleep(Duration::from_millis(300)).await;
}
