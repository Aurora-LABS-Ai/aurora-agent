//! What Settings → Agent → Phone control calls. The window registers these
//! directly; a server serves the same functions through
//! `host_commands::phone`.

use serde::Serialize;

use super::config::{self, PhoneConfig};
use super::sdk::{self, SetupReport};

/// The page's view: what the machine has, and what the user chose.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneSetup {
    pub report: SetupReport,
    pub config: PhoneConfig,
}

fn read() -> PhoneSetup {
    PhoneSetup { report: sdk::setup_report(), config: config::load() }
}

/// Check this machine's Android setup (reads folders only; starts nothing).
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_setup_get() -> Result<PhoneSetup, String> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| format!("checking the Android setup stopped: {e}"))
}

// ── The Phone tab (`phone::panel`) ─────────────────────────────────────────

/// The phones there are, which run, and which the panel shows.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_state() -> Result<super::panel::PanelState, String> {
    super::panel::state().await
}

/// Start a phone with no window of its own. `boot`: `quick` (the default,
/// resume the saved state), `cold` (start Android from scratch, keeping apps
/// and data) or `wipe` (erase the phone first).
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_start(avd: String, boot: Option<String>) -> Result<super::panel::PanelPhone, String> {
    super::panel::start(&avd, boot.as_deref().unwrap_or("quick")).await
}

/// Give up on a start that is still in progress.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_cancel_start(avd: String) -> Result<(), String> {
    super::panel::cancel_start(&avd);
    Ok(())
}

/// Stop a running phone and start it again with `boot` (`cold` or `wipe`).
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_restart(serial: String, boot: String) -> Result<super::panel::PanelPhone, String> {
    super::panel::restart(&serial, &boot).await
}

/// Stop a running phone.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_stop(serial: String) -> Result<(), String> {
    super::panel::stop(&serial).await
}

/// The mouse as a finger: `phase` down / move / up / cancel, `x`, `y` as
/// fractions of the screen.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_touch(serial: Option<String>, phase: String, x: f64, y: f64) -> Result<(), String> {
    super::panel::touch(serial.as_deref(), &phase, x, y).await
}

/// A rail button: power, volume_up, volume_down, rotate, back, home, recents.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_button(serial: Option<String>, name: String) -> Result<(), String> {
    super::panel::button(serial.as_deref(), &name).await
}

/// Typing into the phone from the person's keyboard: text, then named keys.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_keyboard(serial: Option<String>, text: Option<String>, keys: Option<Vec<String>>) -> Result<(), String> {
    super::panel::keyboard(serial.as_deref(), text.as_deref(), &keys.unwrap_or_default()).await
}

/// The screen as a base64 PNG, for "Screenshot to your message".
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_panel_screenshot(serial: Option<String>) -> Result<String, String> {
    super::panel::screenshot(serial.as_deref()).await
}

/// Save the Android SDK folder (empty: find it) and the default phone, then
/// check again, so the page shows what the new folder holds.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn phone_setup_save(sdk_path: String, default_phone: String) -> Result<PhoneSetup, String> {
    tokio::task::spawn_blocking(move || {
        config::save(&PhoneConfig { sdk_path: sdk_path.trim().to_string(), default_phone: default_phone.trim().to_string() })?;
        Ok(read())
    })
    .await
    .map_err(|e| format!("saving the Android setup stopped: {e}"))?
}
