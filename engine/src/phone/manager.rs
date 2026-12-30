//! Which phone the agent is driving, and the open connections to it.
//!
//! There is one "current" phone, like there is one browser panel: chosen by
//! `phone_device {"device": …}` or by starting one, and otherwise the only
//! one running. With several running and none chosen, the tools say which one
//! they used, so the model never acts on a phone it did not know about.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::adb::Adb;
use super::device::Device;
use super::grpc::EmulatorControl;
use super::running::{self, RunningEmulator};
use super::sdk::{self, Sdk};

#[derive(Default)]
struct State {
    /// The serial of the phone chosen last.
    current: Option<String>,
    /// Open connections, by serial, with the pid and AVD they belong to (a
    /// restarted emulator reuses its serial but not its pid or token): the
    /// control channel when it has one, and its upright screen size.
    controls: HashMap<String, Connection>,
}

#[derive(Clone)]
struct Connection {
    pid: u32,
    avd: String,
    control: Option<EmulatorControl>,
    natural: (u32, u32),
}

static STATE: LazyLock<parking_lot::Mutex<State>> = LazyLock::new(|| parking_lot::Mutex::new(State::default()));

/// Make `serial` the current phone.
pub fn choose(serial: &str) {
    STATE.lock().current = Some(serial.to_string());
}

/// The serial chosen last, if any.
#[must_use]
pub fn current_serial() -> Option<String> {
    STATE.lock().current.clone()
}

/// The SDK, with `adb` present, or the sentence that says what is missing.
pub fn sdk_with_adb() -> Result<(Sdk, std::path::PathBuf), String> {
    let sdk = sdk::locate()?;
    let adb = sdk.adb().ok_or_else(|| {
        "Android SDK Platform-Tools (adb) are not installed. Ask the user to install them: Android Studio → Settings → Languages & Frameworks → Android SDK → SDK Tools → Android SDK Platform-Tools.".to_string()
    })?;
    Ok((sdk, adb))
}

/// Which running emulator a request means. `wanted` matches a serial
/// (`emulator-5554`) or an AVD name, case-insensitively.
pub fn pick(running: &[RunningEmulator], wanted: Option<&str>, current: Option<&str>) -> Result<(RunningEmulator, Option<String>), String> {
    if running.is_empty() {
        return Err(
            "No phone is running. Start one with phone_device {\"start\": \"default\"} (or name one from the list phone_device {} returns)."
                .into(),
        );
    }
    let matches = |e: &RunningEmulator, name: &str| {
        e.serial.eq_ignore_ascii_case(name) || e.avd_name.eq_ignore_ascii_case(name)
    };
    if let Some(name) = wanted.map(str::trim).filter(|n| !n.is_empty()) {
        return running
            .iter()
            .find(|e| matches(e, name))
            .cloned()
            .map(|e| (e, None))
            .ok_or_else(|| {
                format!(
                    "No running phone is called `{name}`. Running: {}.",
                    running.iter().map(|e| format!("{} ({})", e.avd_name, e.serial)).collect::<Vec<_>>().join(", ")
                )
            });
    }
    if let Some(current) = current {
        if let Some(e) = running.iter().find(|e| e.serial == current) {
            return Ok((e.clone(), None));
        }
    }
    let first = running[0].clone();
    let note = (running.len() > 1).then(|| {
        format!(
            "{} phones are running; this used {} ({}). Pass \"device\" to choose another.",
            running.len(),
            first.avd_name,
            first.serial
        )
    });
    Ok((first, note))
}

/// The phone a tool call acts on, connected. The second value is a note the
/// tool should pass on (which phone was picked, when it was a guess).
pub async fn device(wanted: Option<&str>) -> Result<(Device, Option<String>), String> {
    let (_sdk, adb_exe) = sdk_with_adb()?;
    let running = running::list_all(Some(&adb_exe)).await;
    let (emulator, note) = pick(&running, wanted, current_serial().as_deref())?;
    let adb = Adb::new(adb_exe, &emulator.serial);

    let cached = STATE
        .lock()
        .controls
        .get(&emulator.serial)
        .filter(|c| c.pid == emulator.pid && c.avd == emulator.avd_name)
        .cloned();
    let connection = match cached {
        Some(found) => found,
        None => {
            let control = match emulator.grpc_port {
                Some(port) => Some(EmulatorControl::connect(port, emulator.grpc_token.clone()).await?),
                None => None,
            };
            let natural = match &control {
                Some(control) => hardware_size(&control.status().await?),
                None => None,
            };
            let natural = match natural {
                Some(size) => size,
                None => wm_size(&adb).await?,
            };
            let connection = Connection { pid: emulator.pid, avd: emulator.avd_name.clone(), control, natural };
            STATE.lock().controls.insert(emulator.serial.clone(), connection.clone());
            connection
        }
    };
    STATE.lock().current = Some(emulator.serial.clone());
    Ok((
        Device { adb, control: connection.control, natural: connection.natural, emulator },
        note,
    ))
}

/// The upright screen size, from the emulator's hardware config.
fn hardware_size(status: &super::grpc::EmulatorStatus) -> Option<(u32, u32)> {
    let read = |key: &str| status.hardware(key).and_then(|v| v.trim().parse::<u32>().ok());
    match (read("hw.lcd.width"), read("hw.lcd.height")) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => None,
    }
}

/// The upright screen size from `wm size`. An override (`wm size 720x1280`)
/// is what apps actually get, so it wins over the physical size.
pub(crate) async fn wm_size(adb: &Adb) -> Result<(u32, u32), String> {
    let out = adb.shell("wm size", std::time::Duration::from_secs(8)).await?;
    parse_wm_size(&out).ok_or_else(|| format!("could not read the screen size of {} (`wm size` said: {})", adb.serial(), out.trim()))
}

fn parse_wm_size(out: &str) -> Option<(u32, u32)> {
    let size_on = |prefix: &str| {
        out.lines()
            .find_map(|line| line.trim().strip_prefix(prefix))
            .and_then(|rest| rest.trim().split_once('x'))
            .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
    };
    size_on("Override size:").or_else(|| size_on("Physical size:"))
}

/// Drop a phone's open connection so the next use opens a fresh one (its
/// picture broke: the emulator may have restarted behind the same serial).
/// The phone stays the current one.
pub fn forget_connection(serial: &str) {
    STATE.lock().controls.remove(serial);
}

/// Forget a phone's connection (it stopped, or is about to).
pub fn forget(serial: &str) {
    let mut state = STATE.lock();
    state.controls.remove(serial);
    if state.current.as_deref() == Some(serial) {
        state.current = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emulator(serial: &str, avd: &str) -> RunningEmulator {
        RunningEmulator {
            pid: 1,
            serial: serial.into(),
            avd_name: avd.into(),
            grpc_port: Some(8554),
            grpc_token: None,
            version: None,
        }
    }

    /// Diagnostic against a REAL running emulator, read-only (no touch, no
    /// keys): `cargo test --lib phone::manager -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_read_only_probe() {
        let started = std::time::Instant::now();
        let (device, note) = device(None).await.expect("connect");
        eprintln!("connected in {:?}: {:?} note={note:?} natural={:?}", started.elapsed(), device.emulator, device.natural);
        let t = std::time::Instant::now();
        let shot = device.screenshot().await.expect("screenshot");
        eprintln!("screenshot {} bytes in {:?}, rotation {}, {:?}", shot.png.len(), t.elapsed(), shot.rotation, shot.geometry);
        let t = std::time::Instant::now();
        eprintln!("foreground {:?} in {:?}", device.foreground().await, t.elapsed());
        let t = std::time::Instant::now();
        match device.elements().await {
            Ok(list) => eprintln!("{} elements in {:?}: {:?}", list.len(), t.elapsed(), list.iter().take(5).collect::<Vec<_>>()),
            Err(e) => eprintln!("elements failed in {:?}: {e}", t.elapsed()),
        }
    }

    #[test]
    fn wm_size_prefers_the_override_apps_actually_get() {
        assert_eq!(parse_wm_size("Physical size: 1080x2424\n"), Some((1080, 2424)));
        assert_eq!(parse_wm_size("Physical size: 1440x3120\nOverride size: 1080x2340\n"), Some((1080, 2340)));
        assert_eq!(parse_wm_size("error"), None);
    }

    #[test]
    fn nothing_running_says_how_to_start_one() {
        let err = pick(&[], None, None).unwrap_err();
        assert!(err.contains("phone_device {\"start\": \"default\"}"), "{err}");
    }

    #[test]
    fn a_named_phone_is_matched_by_serial_or_name_and_a_wrong_name_lists_the_real_ones() {
        let list = [emulator("emulator-5554", "Pixel9_API36"), emulator("emulator-5556", "Android_TV_36")];
        assert_eq!(pick(&list, Some("android_tv_36"), None).unwrap().0.serial, "emulator-5556");
        assert_eq!(pick(&list, Some("emulator-5554"), None).unwrap().0.avd_name, "Pixel9_API36");
        let err = pick(&list, Some("Galaxy"), None).unwrap_err();
        assert!(err.contains("Pixel9_API36 (emulator-5554)"), "{err}");
    }

    #[test]
    fn the_current_phone_is_kept_and_a_guess_among_several_is_announced() {
        let list = [emulator("emulator-5554", "A"), emulator("emulator-5556", "B")];
        let (chosen, note) = pick(&list, None, Some("emulator-5556")).unwrap();
        assert_eq!((chosen.avd_name.as_str(), note), ("B", None));
        let (chosen, note) = pick(&list, None, None).unwrap();
        assert_eq!(chosen.avd_name, "A");
        assert!(note.unwrap().contains("2 phones are running"));
        let (_, note) = pick(&list[..1], None, None).unwrap();
        assert_eq!(note, None, "one phone needs no note");
    }
}
