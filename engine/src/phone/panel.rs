//! The Phone dock tab's engine half: which phones there are, starting and
//! stopping them, the live picture, the person's mouse as a finger, the device
//! buttons and typing.
//!
//! Probe: `Documents/aurora-phone-panel-designs.html`, 01 (rail on the right).
//! Every function here works in any host; only the frame stream's transport
//! (a Tauri binary channel) is the window's (`commands::phone_panel`).
//!
//! ## One connection while the tab is open
//!
//! The picture stream ([`watch`]) owns the tab's connection to the phone. It
//! looks the phone up once, keeps it in [`SESSION`], and every touch, button
//! and key from the tab uses that. Before this, each press looked the phone up
//! again (an `adb devices` process, a scan of the process table, a one-pixel
//! screenshot for the rotation), so a tap cost a tenth of a second before the
//! phone heard of it. The rotation comes with every frame, so a touch never
//! has to ask for it.
//!
//! ## The picture heals itself
//!
//! A stream that breaks (the phone restarted, was busy, the channel dropped)
//! is reopened here with a short wait between tries, and the window is told
//! `reconnecting` and then `live` again. Only when the phone is gone, or every
//! try failed, does the window hear `ended`.
//!
//! ## What the person is told
//!
//! Sentences a person can act on. What `adb` or the emulator printed goes to
//! `aurora.log` under `[phone]`, never to the tab: a raw "`input keyevent 4`
//! failed on the phone: …" in red was the tab's whole error handling before.
//!
//! Coordinates from the panel are FRACTIONS of the screen (0..1 each way), so
//! the panel never needs to know the device's pixel size or the picture's.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::avd::AvdInfo;
use super::device::{Device, Geometry};
use super::launch::{self, Boot};
use super::sdk::Missing;
use super::{manager, running};

/// One running phone, as the panel's picker shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelPhone {
    pub serial: String,
    pub avd_name: String,
    /// Has the control channel: a live picture and real touch. Without it the
    /// picture refreshes about twice a second over adb.
    pub fast: bool,
}

/// A phone that is starting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelStarting {
    pub avd: String,
    /// `launching` (the emulator is coming up) or `booting` (Android is).
    pub stage: String,
}

/// Everything the panel's header needs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelState {
    pub ready: bool,
    pub missing: Vec<Missing>,
    pub phones: Vec<AvdInfo>,
    pub running: Vec<PanelPhone>,
    pub starting: Vec<PanelStarting>,
    pub current: Option<String>,
}

pub async fn state() -> Result<PanelState, String> {
    let report = tokio::task::spawn_blocking(super::sdk::setup_report)
        .await
        .map_err(|e| plain("Aurora could not check the Android setup.", &e.to_string()))?;
    let adb = report.adb.as_deref().map(std::path::PathBuf::from);
    let running: Vec<PanelPhone> = running::list_all(adb.as_deref())
        .await
        .into_iter()
        .map(|e| PanelPhone { fast: e.grpc_port.is_some(), serial: e.serial, avd_name: e.avd_name })
        .collect();
    let current = manager::current_serial()
        .filter(|serial| running.iter().any(|p| &p.serial == serial))
        .or_else(|| running.first().map(|p| p.serial.clone()));
    let starting = launch::starting()
        .into_iter()
        // A phone that is already listed as running has finished starting.
        .filter(|(avd, _)| !running.iter().any(|p| &p.avd_name == avd))
        .map(|(avd, stage)| PanelStarting { avd, stage: stage.to_string() })
        .collect();
    Ok(PanelState { ready: report.ready, missing: report.missing, phones: report.phones, running, starting, current })
}

// ── Words for the person ───────────────────────────────────────────────────

/// `said` for the person, with `raw` (what adb or the emulator printed) kept
/// in aurora.log for whoever has to find the cause.
fn plain(said: impl Into<String>, raw: &str) -> String {
    let said = said.into();
    crate::logging::log_warn("phone", &format!("{said} — {}", raw.trim()));
    said
}

/// Why the phone could not be reached, without the tool hints `manager`
/// writes for the model ("Start one with phone_device {…}").
fn unreachable(raw: &str) -> String {
    if raw.starts_with("No phone is running") || raw.starts_with("No running phone is called") {
        return "That phone is not running any more.".to_string();
    }
    plain("Aurora could not reach the phone.", raw)
}

/// Why a start failed, in the tab's words.
fn start_failed(avd: &str, raw: &str) -> String {
    if raw.contains("was cancelled") {
        return format!("Stopped starting {avd}.");
    }
    if raw.contains("already running") {
        return raw.to_string();
    }
    if raw.contains("No free emulator port") {
        return plain("Too many emulators are running. Stop one, then start this phone.", raw);
    }
    if raw.contains("exited during start") {
        return plain(format!("{avd} closed while it was starting. Try a cold boot."), raw);
    }
    if raw.contains("did not finish booting") {
        return plain(format!("{avd} did not finish starting in 5 minutes. Try a cold boot."), raw);
    }
    if raw.contains("is not installed") {
        return raw.to_string();
    }
    plain(format!("{avd} could not start. Aurora's log has the details."), raw)
}

// ── Start, stop, restart ───────────────────────────────────────────────────

/// Starts the tab asked for, so the tab can cancel one.
static STARTS: LazyLock<parking_lot::Mutex<HashMap<String, CancellationToken>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

/// Start a phone with no window of its own and make it current. `boot` is
/// `quick` (resume the saved state), `cold` (start Android from scratch,
/// keeping apps and data) or `wipe` (erase the phone first).
pub async fn start(avd: &str, boot: &str) -> Result<PanelPhone, String> {
    let boot = Boot::parse(boot)?;
    let (sdk, _) = manager::sdk_with_adb()?;
    let cancel = CancellationToken::new();
    if let Some(previous) = STARTS.lock().insert(avd.to_string(), cancel.clone()) {
        previous.cancel();
    }
    super::events::phones_changed();
    let outcome = launch::start(&sdk, avd, launch::StartOptions { boot }, &cancel).await;
    STARTS.lock().remove(avd);
    let outcome = match outcome {
        Ok(emulator) => {
            manager::choose(&emulator.serial);
            Ok(PanelPhone { fast: emulator.grpc_port.is_some(), serial: emulator.serial, avd_name: emulator.avd_name })
        }
        Err(raw) => Err(start_failed(avd, &raw)),
    };
    super::events::phones_changed();
    outcome
}

/// Give up on a start the tab asked for. The emulator is ended, not left
/// running hidden.
pub fn cancel_start(avd: &str) {
    if let Some(cancel) = STARTS.lock().remove(avd) {
        cancel.cancel();
    }
}

/// Stop a phone (asked politely first; see `launch::stop`).
pub async fn stop(serial: &str) -> Result<(), String> {
    let (sdk, adb) = manager::sdk_with_adb()?;
    let list = running::list_all(Some(&adb)).await;
    let (emulator, _) = manager::pick(&list, Some(serial), None).map_err(|raw| unreachable(&raw))?;
    forget_session(&emulator.serial);
    manager::forget(&emulator.serial);
    let outcome = launch::stop(&sdk, &emulator)
        .await
        .map_err(|raw| plain(format!("{} did not stop. Close it from the emulator's own window.", emulator.avd_name), &raw));
    super::events::phones_changed();
    outcome
}

/// Stop a running phone and start it again with `boot` (`cold` or `wipe`).
pub async fn restart(serial: &str, boot: &str) -> Result<PanelPhone, String> {
    let (_, adb) = manager::sdk_with_adb()?;
    let list = running::list_all(Some(&adb)).await;
    let (emulator, _) = manager::pick(&list, Some(serial), None).map_err(|raw| unreachable(&raw))?;
    stop(&emulator.serial).await?;
    start(&emulator.avd_name, boot).await
}

// ── The live picture ───────────────────────────────────────────────────────

/// One frame for the panel: JPEG and its size.
pub struct Frame {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Frame {
    /// The bytes the window receives: width and height (u32, little-endian),
    /// then the JPEG.
    #[must_use]
    pub fn packed(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.jpeg.len());
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.jpeg);
        out
    }
}

/// At most one frame per this long: the panel needs a smooth picture, not
/// every frame the emulator can make.
const FRAME_GAP: Duration = Duration::from_millis(33);
/// Without the control channel, a picture this often (`screencap` takes
/// ~0.3 s itself).
const ADB_FRAME_GAP: Duration = Duration::from_millis(400);
/// The most pixels asked for in one frame. A raw frame is three bytes a pixel
/// and is turned into a JPEG on every change, so a 4K-sized picture of the
/// phone would cost more than it shows; this is 832 × 1803 for a tall phone.
pub const MAX_FRAME_PIXELS: u64 = 1_500_000;
/// How many times in a row the picture is reopened before Aurora gives up.
const MAX_RECONNECTS: u32 = 8;

/// The size to ask the emulator for: at most `max_w` × `max_h`, and at most
/// [`MAX_FRAME_PIXELS`] in all (both sides shrink together, so the emulator
/// still fits the screen's shape inside it).
fn frame_request(max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h) = (max_w.clamp(64, 4096), max_h.clamp(64, 4096));
    let pixels = u64::from(w) * u64::from(h);
    if pixels <= MAX_FRAME_PIXELS {
        return (w, h);
    }
    let scale = (MAX_FRAME_PIXELS as f64 / pixels as f64).sqrt();
    (((f64::from(w) * scale) as u32).max(64), ((f64::from(h) * scale) as u32).max(64))
}

fn jpeg(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    // The encoder panics on a buffer that does not match its size.
    if rgb.len() as u64 != u64::from(width) * u64::from(height) * 3 {
        return Err(format!("a {width}×{height} frame arrived with {} bytes", rgb.len()));
    }
    let mut out = Vec::with_capacity(rgb.len() / 8);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("could not encode a frame: {e}"))?;
    Ok(out)
}

/// The phone the open tab is showing, and which way it is turned.
struct Session {
    /// The watch that opened it. A new watch (another size, another phone)
    /// starts before the old one has finished ending, and the old one must
    /// not clear what the new one just stored.
    watch: u64,
    device: Device,
    /// From the newest frame; `None` until one arrives.
    rotation: Option<i32>,
}

static SESSION: LazyLock<parking_lot::Mutex<Option<Session>>> = LazyLock::new(|| parking_lot::Mutex::new(None));
static NEXT_WATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The phone stopped: nothing may use its connection any more.
fn forget_session(serial: &str) {
    let mut session = SESSION.lock();
    if session.as_ref().is_some_and(|s| s.device.emulator.serial == serial) {
        *session = None;
    }
}

/// A watch ended: its session goes, unless a newer watch already replaced it.
fn end_session(watch: u64) {
    let mut session = SESSION.lock();
    if session.as_ref().is_some_and(|s| s.watch == watch) {
        *session = None;
    }
}

fn note_rotation(watch: u64, rotation: i32) {
    if let Some(session) = SESSION.lock().as_mut() {
        if session.watch == watch {
            session.rotation = Some(rotation);
        }
    }
}

/// The phone a press from the tab acts on: the one the picture is connected
/// to when it is the one asked for, looked up otherwise (the picture has not
/// connected yet, or the tab is showing another phone).
async fn panel_device(serial: Option<&str>) -> Result<(Device, Option<i32>), String> {
    let held = {
        let session = SESSION.lock();
        session
            .as_ref()
            .filter(|s| serial.is_none_or(|wanted| s.device.emulator.serial == wanted))
            .map(|s| (s.device.clone(), s.rotation))
    };
    if let Some(found) = held {
        return Ok(found);
    }
    let (device, _) = manager::device(serial).await.map_err(|raw| unreachable(&raw))?;
    Ok((device, None))
}

/// The screen's shape right now: from the newest frame when there is one.
async fn geometry_of(device: &Device, rotation: Option<i32>) -> Result<Geometry, String> {
    match rotation {
        Some(rotation) => Ok(Geometry::new(device.natural, rotation)),
        None => device.geometry().await.map_err(|raw| plain("Aurora could not read the phone's screen.", &raw)),
    }
}

/// How one connection to the picture ended.
enum Ended {
    /// The tab stopped watching, or went away.
    Asked,
    /// It broke; the reason is for the log.
    Broke(String),
}

/// Send frames of `serial`'s screen (or the current phone's) to `on_frame`
/// until `cancel` fires or `on_frame` returns `false` (the window went away).
/// At most `max_w` × `max_h`, keeping the screen's shape. A picture that
/// breaks is reopened here; the window hears about it in
/// `aurora:phone-stream-state`.
pub async fn watch(
    serial: Option<&str>,
    max_w: u32,
    max_h: u32,
    cancel: CancellationToken,
    mut on_frame: impl FnMut(Frame) -> bool + Send,
) {
    let (max_w, max_h) = frame_request(max_w, max_h);
    let watch = NEXT_WATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut known_serial = serial.map(str::to_string);
    let mut failures = 0u32;
    loop {
        if cancel.is_cancelled() {
            break;
        }
        let connected = manager::device(known_serial.as_deref().or(serial)).await;
        let device = match connected {
            Ok((device, _)) => device,
            Err(raw) => {
                // The phone is not there: nothing to reconnect to.
                let said = unreachable(&raw);
                if let Some(serial) = &known_serial {
                    super::events::stream_state(serial, "ended", Some(&said));
                }
                super::events::phones_changed();
                break;
            }
        };
        let this_serial = device.emulator.serial.clone();
        known_serial = Some(this_serial.clone());
        *SESSION.lock() = Some(Session { watch, device: device.clone(), rotation: None });

        let mut delivered = false;
        let ended = stream_once(&device, max_w, max_h, &cancel, &mut |frame, rotation| {
            note_rotation(watch, rotation);
            if !delivered {
                delivered = true;
                super::events::stream_state(&this_serial, "live", None);
            }
            on_frame(frame)
        })
        .await;
        match ended {
            Ended::Asked => break,
            Ended::Broke(reason) => {
                if cancel.is_cancelled() {
                    break;
                }
                // A connection that showed a picture earns a fresh count.
                failures = if delivered { 1 } else { failures + 1 };
                crate::logging::log_warn(
                    "phone",
                    &format!("panel picture of {this_serial} stopped ({reason}); try {failures} of {MAX_RECONNECTS}"),
                );
                release_finger().await;
                if failures >= MAX_RECONNECTS {
                    super::events::stream_state(
                        &this_serial,
                        "ended",
                        Some("The phone stopped sending its picture. It may be frozen: try a cold boot."),
                    );
                    break;
                }
                super::events::stream_state(&this_serial, "reconnecting", None);
                // A restarted emulator has a new connection; drop the old one.
                manager::forget_connection(&this_serial);
                let wait = Duration::from_millis(400 * u64::from(failures.min(5)));
                tokio::select! {
                    () = cancel.cancelled() => break,
                    () = tokio::time::sleep(wait) => {}
                }
            }
        }
    }
    // A finger is lifted only when this watch still owns the tab's session: a
    // newer watch (the tab was resized mid-drag) keeps the finger it is using.
    if SESSION.lock().as_ref().is_some_and(|s| s.watch == watch) {
        release_finger().await;
    }
    end_session(watch);
}

/// One connection's worth of frames. `send` gets each frame and the rotation
/// it was taken in, and returns `false` when the window is gone.
async fn stream_once(
    device: &Device,
    max_w: u32,
    max_h: u32,
    cancel: &CancellationToken,
    send: &mut (dyn FnMut(Frame, i32) -> bool + Send),
) -> Ended {
    let Some(control) = device.control.clone() else {
        return stream_by_adb(device, max_w, max_h, cancel, send).await;
    };
    let mut frames = match control.stream_screenshots(max_w, max_h).await {
        Ok(frames) => frames,
        Err(reason) => return Ended::Broke(reason),
    };
    // The newest frame not yet shown. A frame that arrives inside the gap
    // waits here and is shown when the gap ends: dropping it instead left the
    // LAST frame of every burst unseen, so the picture stopped one step
    // behind the phone until something else on screen changed.
    let mut waiting: Option<super::grpc::Image> = None;
    let mut last_sent = Instant::now() - FRAME_GAP;
    loop {
        let due = FRAME_GAP.saturating_sub(last_sent.elapsed());
        tokio::select! {
            () = cancel.cancelled() => return Ended::Asked,
            next = frames.message() => match next {
                Ok(Some(image)) => waiting = Some(image),
                Ok(None) => return Ended::Broke("the emulator ended the picture stream".into()),
                Err(status) => return Ended::Broke(format!("the picture stream broke: {}", status.message())),
            },
            () = tokio::time::sleep(due), if waiting.is_some() => {}
        }
        if last_sent.elapsed() < FRAME_GAP {
            continue;
        }
        let Some(image) = waiting.take() else { continue };
        let Some(format) = image.format.as_ref() else { continue };
        let (width, height) = (format.width, format.height);
        let rotation = format.rotation.as_ref().map_or(0, |r| r.rotation);
        if width == 0 || height == 0 || image.image.len() != width as usize * height as usize * 3 {
            continue;
        }
        let raw = image.image;
        // The gap runs from one frame's START to the next, so the time spent
        // encoding (11 ms for a 600 × 1300 picture, 21 ms for the largest, at
        // the shipping optimisation level) is not added on top of it.
        last_sent = Instant::now();
        // Off the async threads: encoding is plain CPU work.
        let encoded = tokio::task::spawn_blocking(move || jpeg(&raw, width, height)).await;
        let jpeg = match encoded {
            Ok(Ok(jpeg)) => jpeg,
            Ok(Err(reason)) => return Ended::Broke(reason),
            Err(join) => return Ended::Broke(format!("encoding a frame stopped: {join}")),
        };
        if !send(Frame { jpeg, width, height }, rotation) {
            return Ended::Asked;
        }
    }
}

/// No control channel: a screenshot every [`ADB_FRAME_GAP`].
async fn stream_by_adb(
    device: &Device,
    max_w: u32,
    max_h: u32,
    cancel: &CancellationToken,
    send: &mut (dyn FnMut(Frame, i32) -> bool + Send),
) -> Ended {
    loop {
        if cancel.is_cancelled() {
            return Ended::Asked;
        }
        let started = Instant::now();
        let shot = match device.screenshot().await {
            Ok(shot) => shot,
            Err(reason) => return Ended::Broke(reason),
        };
        let rotation = shot.rotation;
        let png = shot.png;
        let frame = tokio::task::spawn_blocking(move || -> Result<Frame, String> {
            let img = image::load_from_memory(&png).map_err(|e| format!("could not read a frame: {e}"))?;
            let img = img.resize(max_w, max_h, image::imageops::FilterType::Triangle).to_rgb8();
            let (width, height) = img.dimensions();
            Ok(Frame { jpeg: jpeg(img.as_raw(), width, height)?, width, height })
        })
        .await;
        let frame = match frame {
            Ok(Ok(frame)) => frame,
            Ok(Err(reason)) => return Ended::Broke(reason),
            Err(join) => return Ended::Broke(format!("encoding a frame stopped: {join}")),
        };
        if !send(frame, rotation) {
            return Ended::Asked;
        }
        let wait = ADB_FRAME_GAP.saturating_sub(started.elapsed());
        tokio::select! {
            () = cancel.cancelled() => return Ended::Asked,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

// ── The mouse as a finger ──────────────────────────────────────────────────

/// The person's finger, between down and up: the phone it pressed on (so a
/// move never looks the phone up again) and where it has been.
#[derive(Clone)]
struct Gesture {
    device: Device,
    geometry: Geometry,
    adb: bool,
    start: (i32, i32),
    /// Where the finger was last sent, so it can be lifted there.
    last: (i32, i32),
    at: Instant,
}

/// Only the bookkeeping is locked, and never across a call to the phone: a
/// call that hung (the emulator vanished mid-touch) used to hold this lock
/// forever and freeze every later click, on the next phone too (2026-11-24).
static GESTURE: LazyLock<parking_lot::Mutex<Option<Gesture>>> = LazyLock::new(|| parking_lot::Mutex::new(None));

const FINGER: i32 = 7;

/// The longest one touch phase may take before it is abandoned.
const PHASE_LIMIT: Duration = Duration::from_secs(8);

/// Lift a finger the tab left down (the picture stopped, the tab closed).
/// A finger that stays pressed keeps Android from reading the next touch as a
/// new one, on this phone and for the agent's taps too.
async fn release_finger() {
    let stale = GESTURE.lock().take();
    if let Some(stale) = stale {
        if !stale.adb {
            let point = [(FINGER, stale.last.0, stale.last.1)];
            let lift = stale.device.fingers(&stale.geometry, &point, false);
            let _ = tokio::time::timeout(Duration::from_secs(2), lift).await;
        }
    }
}

/// The mouse as a finger. `phase` is `down`, `move`, `up` or `cancel`; `x`,
/// `y` are fractions of the screen as the panel shows it.
///
/// With the control channel every phase goes straight to the emulator as
/// touch, whichever way the phone is turned, so scrolling and long-press
/// timers behave as under a real finger. Without it the gesture is collected
/// and replayed on `up` through `adb input` (a tap, a hold, or a swipe with
/// its real length).
pub async fn touch(serial: Option<&str>, phase: &str, x: f64, y: f64) -> Result<(), String> {
    match tokio::time::timeout(PHASE_LIMIT, touch_phase(serial, phase, x, y)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(raw)) => {
            GESTURE.lock().take();
            // Already a sentence for the person (the phone is gone).
            if raw.starts_with("That phone is not running") || raw.starts_with("Aurora could not") {
                return Err(raw);
            }
            Err(plain("The phone did not take that touch.", &raw))
        }
        Err(_) => {
            // A finger that cannot be lifted is forgotten, so the next press
            // starts clean.
            GESTURE.lock().take();
            Err(plain("The phone is not answering touches. It may be frozen.", &format!("no answer to `{phase}` in {} s", PHASE_LIMIT.as_secs())))
        }
    }
}

async fn touch_phase(serial: Option<&str>, phase: &str, x: f64, y: f64) -> Result<(), String> {
    match phase {
        "down" => {
            // A press while an old finger is still down (its `up` was lost)
            // lifts that finger first rather than stacking a second one.
            release_finger().await;
            let (device, rotation) = panel_device(serial).await?;
            let geometry = geometry_of(&device, rotation).await?;
            let point = to_device(&geometry, x, y);
            let adb = device.by_adb(&geometry);
            if !adb {
                device.fingers(&geometry, &[(FINGER, point.0, point.1)], true).await?;
            }
            *GESTURE.lock() = Some(Gesture { device, geometry, adb, start: point, last: point, at: Instant::now() });
            Ok(())
        }
        "move" => {
            let Some(g) = GESTURE.lock().clone() else { return Ok(()) };
            if g.adb {
                return Ok(());
            }
            let point = to_device(&g.geometry, x, y);
            if let Some(held) = GESTURE.lock().as_mut() {
                held.last = point;
            }
            g.device.fingers(&g.geometry, &[(FINGER, point.0, point.1)], true).await
        }
        "up" | "cancel" => {
            let Some(g) = GESTURE.lock().take() else { return Ok(()) };
            let point = to_device(&g.geometry, x, y);
            if !g.adb {
                return g.device.fingers(&g.geometry, &[(FINGER, point.0, point.1)], false).await;
            }
            if phase == "cancel" {
                return Ok(());
            }
            let held = g.at.elapsed().as_millis().max(1);
            let moved = (point.0 - g.start.0).abs().max((point.1 - g.start.1).abs());
            let command = if moved < 12 && held < 400 {
                format!("input tap {} {}", g.start.0, g.start.1)
            } else {
                // A hold is a swipe that goes nowhere; a drag keeps its length.
                format!("input swipe {} {} {} {} {held}", g.start.0, g.start.1, point.0, point.1)
            };
            g.device.adb.shell(&command, Duration::from_secs(6)).await.map(|_| ())
        }
        other => Err(format!("unknown touch phase `{other}`")),
    }
}

fn to_device(geometry: &Geometry, x: f64, y: f64) -> (i32, i32) {
    geometry.to_device(
        x.clamp(0.0, 1.0) * f64::from(geometry.screen_w),
        y.clamp(0.0, 1.0) * f64::from(geometry.screen_h),
    )
}

// ── Buttons, keys, screenshot ──────────────────────────────────────────────

/// What a rail button is called when it fails.
fn button_label(name: &str) -> &'static str {
    match name {
        "power" => "Power",
        "volume_up" => "Volume up",
        "volume_down" => "Volume down",
        "back" => "Back",
        "home" => "Home",
        "recents" => "Recent apps",
        "rotate" => "Rotate",
        _ => "That button",
    }
}

/// A device button from the rail: `power`, `volume_up`, `volume_down`,
/// `back`, `home`, `recents`, or `rotate` (upright ⇄ on its side).
pub async fn button(serial: Option<&str>, name: &str) -> Result<(), String> {
    let (device, rotation) = panel_device(serial).await?;
    let outcome = if name == "rotate" {
        match geometry_of(&device, rotation).await {
            Ok(geometry) => device.rotate_to(if geometry.quadrant % 2 == 1 { 0 } else { 1 }).await,
            Err(said) => return Err(said),
        }
    } else {
        device.key(name).await
    };
    outcome.map_err(|raw| plain(format!("{} did not reach the phone. It may be busy or frozen.", button_label(name)), &raw))
}

/// Typing from the person's keyboard while the panel has focus: printable
/// text, then named keys (`enter`, `delete`, `left`…) in order. The window
/// sends one call at a time, so what was typed first arrives first.
pub async fn keyboard(serial: Option<&str>, text: Option<&str>, keys: &[String]) -> Result<(), String> {
    let (device, _) = panel_device(serial).await?;
    let failed = |raw: String| plain("The phone did not take what you typed. Tap a text field on it first.", &raw);
    if let Some(text) = text.filter(|t| !t.is_empty()) {
        device.type_text(text).await.map_err(failed)?;
    }
    if !keys.is_empty() {
        let names: Vec<&str> = keys.iter().map(String::as_str).collect();
        device.keys(&names).await.map_err(failed)?;
    }
    Ok(())
}

/// The screen as a base64 PNG, for "Screenshot to your message".
pub async fn screenshot(serial: Option<&str>) -> Result<String, String> {
    use base64::Engine;
    let (device, _) = panel_device(serial).await?;
    let shot = device
        .screenshot()
        .await
        .map_err(|raw| plain("The phone did not return a screenshot.", &raw))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(shot.png))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagnostic against a REAL phone (read-only): frames for ~2 s, the first
    /// saved to `AURORA_PHONE_FRAME` (a .jpg path) to check its orientation.
    /// `AURORA_PHONE_SIZE` ("w,h") asks for a larger picture.
    /// `cargo test --lib phone::panel::tests::live_stream -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_stream_probe() {
        let cancel = CancellationToken::new();
        let stopper = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            stopper.cancel();
        });
        let (w, h) = std::env::var("AURORA_PHONE_SIZE")
            .ok()
            .and_then(|s| s.split_once(',').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())))
            .unwrap_or((456, 1024));
        let started = Instant::now();
        let mut count = 0u32;
        let mut first: Option<(u32, u32, usize)> = None;
        watch(None, w, h, cancel, |frame| {
            count += 1;
            if first.is_none() {
                if let Ok(path) = std::env::var("AURORA_PHONE_FRAME") {
                    std::fs::write(path, &frame.jpeg).unwrap();
                }
                first = Some((frame.width, frame.height, frame.jpeg.len()));
            }
            true
        })
        .await;
        eprintln!("{count} frames in {:?}; first {:?}", started.elapsed(), first);
        assert!(count > 0, "no frame arrived");
    }

    /// Diagnostic, TOUCHES THE PHONE once (a tap at `AURORA_PHONE_TAP` "x,y"
    /// fractions): how long each piece of the panel's touch path takes.
    #[tokio::test]
    #[ignore]
    async fn live_touch_timing() {
        let spot = std::env::var("AURORA_PHONE_TAP").unwrap_or_else(|_| "0.5,0.75".into());
        let (x, y) = spot.split_once(',').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).unwrap();
        let t = Instant::now();
        touch(None, "down", x, y).await.expect("down");
        eprintln!("touch down {:?}", t.elapsed());
        let t = Instant::now();
        touch(None, "up", x, y).await.expect("up");
        eprintln!("touch up {:?}", t.elapsed());
        for name in ["volume_up", "volume_down"] {
            let t = Instant::now();
            button(None, name).await.expect(name);
            eprintln!("button {name} {:?}", t.elapsed());
        }
    }

    /// The first frame's size, from a short watch.
    async fn one_frame_size() -> Option<(u32, u32)> {
        let cancel = CancellationToken::new();
        let stopper = cancel.clone();
        let mut size = None;
        watch(None, 600, 1300, cancel, |frame| {
            size = Some((frame.width, frame.height));
            stopper.cancel();
            false
        })
        .await;
        size
    }

    /// Diagnostic, RESTARTS THE PHONE (apps and data are kept): stops the
    /// running one, cold-boots it, then checks the picture, a key, and turning
    /// it on its side and back, and stops it again so its saved state is the
    /// fresh one. Run it only when nobody is using the phone.
    /// `cargo test --lib phone::panel::tests::live_cold_boot -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_cold_boot_cycle() {
        let before = state().await.expect("state");
        let phone = before.running.first().expect("a running phone").clone();
        let t = Instant::now();
        stop(&phone.serial).await.expect("stop");
        eprintln!("stop {:?}", t.elapsed());
        assert!(state().await.unwrap().running.is_empty(), "the phone is still listed after stop");

        let t = Instant::now();
        let started = start(&phone.avd_name, "cold").await.expect("cold boot");
        eprintln!("cold boot {:?} -> {} fast={}", t.elapsed(), started.serial, started.fast);
        assert!(started.fast, "a phone Aurora starts has the control channel");
        assert!(launch::starting().is_empty(), "nothing is left marked as starting");

        let upright = one_frame_size().await.expect("a frame after the cold boot");
        eprintln!("upright frame {upright:?}");
        assert!(upright.1 > upright.0);

        let t = Instant::now();
        button(Some(&started.serial), "home").await.expect("home");
        eprintln!("home {:?}", t.elapsed());

        button(Some(&started.serial), "rotate").await.expect("rotate");
        tokio::time::sleep(Duration::from_secs(3)).await;
        let sideways = one_frame_size().await.expect("a frame on its side");
        eprintln!("sideways frame {sideways:?}");
        assert!(sideways.0 > sideways.1, "the picture turns with the phone");
        let (device, _) = manager::device(Some(&started.serial)).await.expect("device");
        eprintln!("display rotation {:?}, picture rotation {:?}", device.display_rotation_for_test().await, device.rotation().await);

        button(Some(&started.serial), "rotate").await.expect("rotate back");
        tokio::time::sleep(Duration::from_secs(3)).await;
        let back = one_frame_size().await.expect("a frame upright again");
        assert!(back.1 > back.0, "and turns back");

        let t = Instant::now();
        stop(&started.serial).await.expect("stop again");
        eprintln!("stop {:?}", t.elapsed());
    }

    #[test]
    fn a_frame_carries_its_size_before_the_picture() {
        let packed = Frame { jpeg: vec![0xff, 0xd8], width: 456, height: 1024 }.packed();
        assert_eq!(&packed[0..4], &456u32.to_le_bytes());
        assert_eq!(&packed[4..8], &1024u32.to_le_bytes());
        assert_eq!(&packed[8..], &[0xff, 0xd8]);
    }

    #[test]
    fn panel_fractions_land_on_the_device_pixels_they_name() {
        let geometry = Geometry::new((1080, 2424), 0);
        assert_eq!(to_device(&geometry, 0.5, 0.5), (540, 1212));
        assert_eq!(to_device(&geometry, 0.0, 0.0), (0, 0));
        assert_eq!(to_device(&geometry, 2.0, -1.0), (1079, 0), "off the picture is clamped onto it");
    }

    /// The picture that broke the stream on 2026-11-24 was 824 × 1785 raw
    /// (4.4 MB, over the old 4 MiB reply limit). Whatever the tab asks for,
    /// the request stays inside the pixel budget, and so inside the limit.
    #[test]
    fn a_large_panel_never_asks_for_more_pixels_than_the_budget() {
        assert_eq!(frame_request(456, 1024), (456, 1024), "a small picture is asked for as it is");
        for (w, h) in [(824, 1785), (2000, 3000), (4096, 4096), (99_999, 99_999)] {
            let (rw, rh) = frame_request(w, h);
            assert!(u64::from(rw) * u64::from(rh) <= MAX_FRAME_PIXELS, "{w}×{h} → {rw}×{rh}");
            assert!(rw >= 64 && rh >= 64);
        }
        // Both sides shrink together, so the shape is kept.
        let (rw, rh) = frame_request(2000, 4000);
        assert!((f64::from(rh) / f64::from(rw) - 2.0).abs() < 0.01, "{rw}×{rh}");
    }

    #[test]
    fn a_raw_frame_becomes_a_jpeg_of_the_same_size() {
        let rgb = vec![128u8; 8 * 6 * 3];
        let out = jpeg(&rgb, 8, 6).unwrap();
        assert_eq!(&out[0..2], &[0xff, 0xd8], "a JPEG starts with its marker");
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (8, 6));
        assert!(jpeg(&rgb, 9, 6).is_err(), "bytes that do not match the size are refused, not sent");
    }

    #[test]
    fn the_tab_is_told_what_happened_not_what_adb_printed() {
        assert_eq!(unreachable("No phone is running. Start one with phone_device {\"start\": \"default\"}"), "That phone is not running any more.");
        let said = start_failed("Pixel9", "the emulator for Pixel9 exited during start (exit code: 1). Last lines of its log:\nFATAL | boom");
        assert_eq!(said, "Pixel9 closed while it was starting. Try a cold boot.");
        assert!(!start_failed("Pixel9", "Pixel9 did not finish booting within 300 s. Its log: C:\\x.log").contains("C:\\"));
        assert_eq!(start_failed("Pixel9", "the start was cancelled; the emulator was stopped"), "Stopped starting Pixel9.");
        for name in ["power", "volume_up", "volume_down", "back", "home", "recents", "rotate"] {
            assert_ne!(button_label(name), "That button", "{name} has its own name");
        }
    }
}
