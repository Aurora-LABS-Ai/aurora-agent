//! What Settings → Lights calls. The window registers these directly; a
//! server serves the same functions through `host_commands::lights`.

use serde::Serialize;
use tokio::sync::oneshot;

use super::bridge::Found;
use super::settings::{LightsSettings, MomentKind};
use super::{Msg, Status};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightsView {
    pub settings: LightsSettings,
    pub status: Status,
}

/// Preferences → General → Lights: whether the whole feature is on.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_feature_get() -> Result<bool, String> {
    tokio::task::spawn_blocking(super::feature_enabled)
        .await
        .map_err(|e| format!("reading the Lights switch stopped: {e}"))?
}

/// Turn the whole feature on (start the lights) or off (strips given back,
/// nothing left running). Returns the new state.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_feature_set(enabled: bool) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || super::set_feature(enabled))
        .await
        .map_err(|e| format!("changing the Lights switch stopped: {e}"))?
}

/// The saved settings and how each strip is doing.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_get() -> Result<LightsView, String> {
    let (settings, status) = super::current()?;
    Ok(LightsView { settings, status })
}

/// Save the page; the strips follow at once.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_save_settings(settings: LightsSettings) -> Result<LightsView, String> {
    let settings = tokio::task::spawn_blocking(move || super::replace_settings(settings))
        .await
        .map_err(|e| format!("saving stopped: {e}"))??;
    let (_, status) = super::current()?;
    Ok(LightsView { settings, status })
}

/// Listen for BanlanX strips nearby (about 6 s).
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_scan() -> Result<Vec<Found>, String> {
    let (tx, rx) = oneshot::channel();
    super::send(Msg::Scan(tx))?;
    rx.await.map_err(|_| "the lights thread stopped".to_string())?
}

/// Show one moment on its strips for 3 s.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_test(moment: MomentKind) -> Result<(), String> {
    super::send(Msg::Test(moment))
}

/// Flash one strip white for 2 s, to tell which is which.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_identify(strip_id: String) -> Result<(), String> {
    super::send(Msg::Identify(strip_id))
}

/// What only the window knows: dictation started or stopped, and the open
/// chat's share of its context window (0–1), or `contextCleared` when no
/// chat is open. (A `null` fraction would read as "not sent", hence the flag.)
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn lights_signal(
    recording: Option<bool>,
    context_fraction: Option<f64>,
    context_cleared: Option<bool>,
) -> Result<(), String> {
    if let Some(on) = recording {
        super::send(Msg::Recording(on))?;
    }
    if context_cleared == Some(true) {
        super::send(Msg::Context(None))?;
    } else if let Some(fraction) = context_fraction {
        super::send(Msg::Context(Some(fraction)))?;
    }
    Ok(())
}
