//! What the phone tells the window, through the host's event sink.
//!
//! The Phone panel draws the agent's touches and says when the agent is using
//! the phone; the agent's tools open the panel the first time they act. Set
//! once by `start_engine`; before that (tests, the CLI) every call is a no-op.

use std::sync::OnceLock;

use serde::Serialize;

use crate::host_events::Events;

static EVENTS: OnceLock<Events> = OnceLock::new();

/// The host's event sink. Called once at engine start.
pub fn set(events: Events) {
    let _ = EVENTS.set(events);
}

fn emit<T: Serialize>(event: &str, payload: T) {
    if let Some(events) = EVENTS.get() {
        if let Err(error) = events.emit(event, payload) {
            crate::logging::log_warn("phone", &error);
        }
    }
}

/// Where the agent touched, as a fraction of the screen (0..1 each way), and
/// what it touched when it aimed by name. The panel draws a ripple there.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTouch<'a> {
    pub serial: &'a str,
    pub x: f64,
    pub y: f64,
    /// `tap`, `hold`, `swipe`, `scroll`, `pinch`.
    pub gesture: &'a str,
    pub label: Option<&'a str>,
}

pub fn agent_touch(touch: AgentTouch<'_>) {
    emit("aurora:phone-agent-touch", touch);
}

/// A phone tool started (`true`) or finished (`false`) acting on the phone.
pub fn agent_activity(tool: &str, active: bool) {
    emit("aurora:phone-agent-activity", serde_json::json!({ "tool": tool, "active": active }));
}

/// Ask the window to show the Phone tab (an agent's tool is about to act).
pub fn open_panel() {
    emit("aurora:agent-open-phone", serde_json::Value::Null);
}

/// The panel's live picture: `live` (frames are arriving), `reconnecting`
/// (it broke and Aurora is trying again by itself) or `ended` (Aurora gave
/// up, or the phone is gone). `message` is a sentence for the person.
pub fn stream_state(serial: &str, state: &str, message: Option<&str>) {
    emit("aurora:phone-stream-state", serde_json::json!({ "serial": serial, "state": state, "message": message }));
}

/// How far a start has come: `launching` (the emulator is coming up) or
/// `booting` (it is up and Android is starting).
pub fn start_progress(avd: &str, stage: &str) {
    emit("aurora:phone-start-progress", serde_json::json!({ "avd": avd, "stage": stage }));
}

/// The set of phones changed (one started or stopped): the panel re-reads.
pub fn phones_changed() {
    emit("aurora:phone-changed", serde_json::Value::Null);
}
