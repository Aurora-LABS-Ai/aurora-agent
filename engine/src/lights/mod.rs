//! Lights: Aurora shows what it is doing on Bluetooth LED strips.
//!
//! Alvan's two BanlanX strips (Middle, Side Panel) on his ceiling; the page
//! is Settings → Lights; the plan and status are in `DOCS/lights.md`. All of
//! it runs in the engine, so the desktop window and a browser on
//! `aurora serve` drive the same lights through the same commands.
//!
//! - [`observe`] hears every event either host sends (`host_events`) and
//!   passes the few that matter to the lights thread, without blocking.
//! - [`start`] runs that thread: its own small runtime, so a Bluetooth call
//!   that hangs can never hold up a turn.
//! - `commands` is what the Lights page calls.

pub mod bridge;
pub mod commands;
mod driver;
#[cfg(all(test, windows))]
mod live_test;
pub mod moments;
pub mod protocol;
pub mod settings;
pub mod signals;

use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::host_events::Events;
use bridge::Found;
use settings::{LightsSettings, MomentKind};
use signals::Signal;

/// Sent to the window whenever a strip connects, drops, or changes what it shows.
pub const CHANGED_EVENT: &str = "lights_changed";

/// What the lights thread is asked to do.
pub(crate) enum Msg {
    Signal(Signal),
    Recording(bool),
    Context(Option<f64>),
    Test(MomentKind),
    Identify(String),
    Settings(LightsSettings),
    Scan(oneshot::Sender<Result<Vec<Found>, String>>),
    /// The feature was turned off: give every strip its scene back, let go,
    /// stop the thread.
    Shutdown,
}

/// What the page shows about the connection.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// False when this host cannot reach Bluetooth at all.
    pub available: bool,
    /// Why not, or why the settings file could not be read.
    pub problem: Option<String>,
    pub strips: Vec<StripStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripStatus {
    pub id: String,
    pub name: String,
    pub address: String,
    /// `connected`, `connecting`, `unreachable` or `off`.
    pub state: &'static str,
    /// The last connection problem, in words.
    pub detail: Option<String>,
    /// What Aurora shows on it now; `None` = the strip's own scene.
    pub showing: Option<Showing>,
    /// The strip's own scene (what it shows when Aurora is not using it, and
    /// what Aurora puts back), as last read from the strip.
    pub scene: Option<Scene>,
}

/// A strip's own scene, for the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub on: bool,
    /// `#rrggbb` when it shows one solid colour; `None` for one of the
    /// strip's built-in effects (rainbow, meteor…), which has no single colour.
    pub colour: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Showing {
    pub label: String,
    /// `#rrggbb`.
    pub colour: String,
    pub effect: settings::Effect,
}

#[derive(Clone)]
struct Lights {
    tx: mpsc::UnboundedSender<Msg>,
    status: Arc<Mutex<Status>>,
    settings: Arc<Mutex<LightsSettings>>,
}

/// The running lights, if the feature is on. Emptied when Preferences turns
/// the feature off, filled again when it is turned back on.
static LIGHTS: Mutex<Option<Lights>> = Mutex::new(None);
/// Where this host's events go, kept so the feature can be started later.
static EVENTS: OnceLock<Events> = OnceLock::new();

/// Called once by the engine at start. Starts the lights only when the feature
/// is on (Preferences → General → Lights); off, nothing runs and Bluetooth is
/// never touched.
pub fn start(events: Events) {
    if EVENTS.set(events).is_err() {
        return; // once per process: two threads must never fight over a strip
    }
    let loaded = settings::load_from(&settings::settings_file());
    if let Err(e) = &loaded {
        crate::logging::log_error("lights", &format!("settings not loaded, using defaults until saved: {e}"));
    }
    if let Some((settings, problem)) = at_start(loaded) {
        launch(settings, problem);
    }
}

/// What to start with, or `None` to start nothing (the feature is off: no
/// thread, no Bluetooth). An unreadable file starts the lights on defaults
/// and says so on the page: the feature may well be on (a hand edit gone
/// wrong), and nothing is saved until the page is. Pure.
fn at_start(loaded: Result<LightsSettings, String>) -> Option<(LightsSettings, Option<String>)> {
    match loaded {
        Ok(s) if !s.feature_enabled => None,
        Ok(s) => Some((s, None)),
        Err(e) => Some((LightsSettings { feature_enabled: true, ..LightsSettings::default() }, Some(e))),
    }
}

#[cfg(test)]
mod start_tests {
    use super::{at_start, LightsSettings};

    #[test]
    fn off_starts_nothing_on_starts_the_saved_settings() {
        assert!(at_start(Ok(LightsSettings::default())).is_none(), "a fresh install starts no lights");
        let on = LightsSettings { feature_enabled: true, ..LightsSettings::default() };
        let (started, problem) = at_start(Ok(on.clone())).expect("on starts");
        assert_eq!((started, problem), (on, None));
        let (_, problem) = at_start(Err("bad json".into())).expect("an unreadable file still starts");
        assert_eq!(problem.as_deref(), Some("bad json"));
    }
}

fn launch(loaded: LightsSettings, problem: Option<String>) {
    let Some(events) = EVENTS.get().cloned() else { return };
    let mut slot = LIGHTS.lock();
    if slot.is_some() {
        return;
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let status = Arc::new(Mutex::new(Status { available: true, problem, strips: Vec::new() }));
    let thread_status = status.clone();
    let thread_settings = loaded.clone();
    let spawned = std::thread::Builder::new().name("lights".into()).spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                crate::logging::log_error("lights", &format!("could not start the lights runtime: {e}"));
                return;
            }
        };
        runtime.block_on(driver::run(rx, thread_settings, thread_status, events));
    });
    match spawned {
        Ok(_) => *slot = Some(Lights { tx, status, settings: Arc::new(Mutex::new(loaded)) }),
        Err(e) => crate::logging::log_error("lights", &format!("could not start the lights thread: {e}")),
    }
}

/// Every event either host sends passes here. Cheap for the ones the lights
/// ignore; never blocks.
pub fn observe(event: &str, payload: &Value) {
    if !signals::is_interesting(event) {
        return;
    }
    let Some(lights) = LIGHTS.lock().clone() else { return };
    for signal in signals::parse(event, payload) {
        let _ = lights.tx.send(Msg::Signal(signal));
    }
}

fn running() -> Result<Lights, String> {
    LIGHTS.lock().clone().ok_or_else(|| "Lights are off (Preferences → General → Lights)".to_string())
}

pub(crate) fn send(msg: Msg) -> Result<(), String> {
    running()?.tx.send(msg).map_err(|_| "the lights thread has stopped".to_string())
}

pub(crate) fn current() -> Result<(LightsSettings, Status), String> {
    let lights = running()?;
    let settings = lights.settings.lock().clone();
    let status = lights.status.lock().clone();
    Ok((settings, status))
}

/// Save to disk first; only a saved change reaches the strips. The page
/// exists only while the feature is on, so its save keeps the feature on.
pub(crate) fn replace_settings(new: LightsSettings) -> Result<LightsSettings, String> {
    let lights = running()?;
    let new = LightsSettings { feature_enabled: true, ..new.normalised() };
    settings::save_to(&settings::settings_file(), &new)?;
    *lights.settings.lock() = new.clone();
    lights.status.lock().problem = None;
    send(Msg::Settings(new.clone()))?;
    Ok(new)
}

/// Whether the feature is on, as saved.
pub(crate) fn feature_enabled() -> Result<bool, String> {
    settings::load_from(&settings::settings_file()).map(|s| s.feature_enabled)
}

/// Preferences → General → Lights. On: save, then start. Off: save, then
/// the lights thread puts every strip's own scene back, lets go of the
/// strips and stops.
pub(crate) fn set_feature(on: bool) -> Result<bool, String> {
    let path = settings::settings_file();
    let saved = settings::load_from(&path)?;
    let saved = LightsSettings { feature_enabled: on, ..saved };
    settings::save_to(&path, &saved)?;
    if on {
        launch(saved, None);
    } else if let Some(lights) = LIGHTS.lock().take() {
        let _ = lights.tx.send(Msg::Shutdown);
    }
    Ok(on)
}
