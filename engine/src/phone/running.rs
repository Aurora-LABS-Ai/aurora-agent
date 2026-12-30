//! Emulators running on this machine right now, from their discovery files.
//!
//! Every emulator since version 30 writes `pid_<pid>.ini` into a "running"
//! folder while it is up, holding its adb serial, its gRPC port and the token
//! that port wants. That is how Android Studio finds an emulator it did not
//! start, and it is how Aurora does: an emulator the user started by hand, or
//! one Aurora started, look the same from here.
//!
//! A file can outlive its emulator (a crash), so each one is checked against
//! the process table before it is believed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::avd::parse_ini;

/// One running emulator.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningEmulator {
    pub pid: u32,
    /// `emulator-5554`: what adb calls it.
    pub serial: String,
    pub avd_name: String,
    /// The emulator's control channel on 127.0.0.1.
    pub grpc_port: Option<u16>,
    /// Sent as `authorization: Bearer <token>`. Never serialized: the
    /// settings page and the model have no use for it.
    #[serde(skip)]
    pub grpc_token: Option<String>,
    pub version: Option<String>,
}

impl std::fmt::Debug for RunningEmulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningEmulator")
            .field("pid", &self.pid)
            .field("serial", &self.serial)
            .field("avd_name", &self.avd_name)
            .field("grpc_port", &self.grpc_port)
            .field("grpc_token", &self.grpc_token.as_ref().map(|_| "<hidden>"))
            .field("version", &self.version)
            .finish()
    }
}

/// The folders emulators announce themselves in, per platform.
#[must_use]
pub fn discovery_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        // `%TEMP%\avd\running`, with %LOCALAPPDATA%\Temp as the usual %TEMP%.
        dirs.push(std::env::temp_dir().join("avd").join("running"));
        if let Some(local) = dirs::data_local_dir() {
            dirs.push(local.join("Temp").join("avd").join("running"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join("Library/Caches/TemporaryItems/avd/running"));
        }
    } else {
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            dirs.push(PathBuf::from(runtime).join("avd").join("running"));
        }
        let user = std::env::var("USER").unwrap_or_default();
        dirs.push(std::env::temp_dir().join(format!("android-{user}")).join("avd").join("running"));
    }
    dirs.dedup();
    dirs
}

/// Every live emulator, sorted by serial.
#[must_use]
pub fn list() -> Vec<RunningEmulator> {
    let found = scan(&discovery_dirs());
    let pids: Vec<u32> = found.iter().map(|e| e.pid).collect();
    let alive = alive_pids(&pids);
    found.into_iter().filter(|e| alive.contains(&e.pid)).collect()
}

/// Every running emulator: the announced ones, plus any `adb` can see that
/// never announced itself.
///
/// An emulator started by hand or by a script without `-grpc` writes no
/// discovery file and opens no control channel (seen on the developer's own
/// machine: `emulator -avd Pixel9_API36 -port 5554` from a PowerShell script).
/// It is still a phone, and `adb` still drives it, more slowly. Those come
/// back with no `grpc_port`, and the tools fall back to `adb` for them.
///
/// Only emulators: a USB phone also shows up in `adb devices`, and the agent
/// must never start tapping on someone's real phone because it was plugged in.
pub async fn list_all(adb: Option<&Path>) -> Vec<RunningEmulator> {
    let mut found = list();
    let Some(adb) = adb else { return found };
    let Ok(out) = super::adb::run_adb(adb, &["devices"], std::time::Duration::from_secs(8)).await else {
        return found;
    };
    for serial in emulator_serials(&out.text()) {
        if found.iter().any(|e| e.serial == serial) {
            continue;
        }
        // An emulator that cannot say its own name is on its way out: while
        // one shuts down, adb still lists it as `device` for a moment, after
        // its discovery file is gone. Counting it flashed a "phone" named
        // `emulator-5554` with no picture into the Phone tab for three frames
        // (Alvan's recording, 2026-11-24, 16.63 s).
        let Some(name) = super::adb::run_adb(adb, &["-s", &serial, "emu", "avd", "name"], std::time::Duration::from_secs(5))
            .await
            .ok()
            .filter(|out| out.success)
            .and_then(|out| out.text().lines().map(str::trim).find(|l| !l.is_empty() && *l != "OK").map(str::to_string))
        else {
            continue;
        };
        found.push(RunningEmulator { pid: 0, serial, avd_name: name, grpc_port: None, grpc_token: None, version: None });
    }
    found.sort_by(|a, b| a.serial.cmp(&b.serial));
    found
}

/// The emulators in `adb devices` output that are ready (`device`, not
/// `offline` or `unauthorized`).
fn emulator_serials(devices: &str) -> Vec<String> {
    devices
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?;
            (parts.next() == Some("device") && serial.starts_with("emulator-")).then(|| serial.to_string())
        })
        .collect()
}

/// Read every discovery file in `dirs`, alive or not: the testable core.
#[must_use]
pub fn scan(dirs: &[PathBuf]) -> Vec<RunningEmulator> {
    let mut by_pid: HashMap<u32, RunningEmulator> = HashMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(emulator) = read_file(&path) {
                by_pid.entry(emulator.pid).or_insert(emulator);
            }
        }
    }
    let mut list: Vec<RunningEmulator> = by_pid.into_values().collect();
    list.sort_by(|a, b| a.serial.cmp(&b.serial));
    list
}

fn read_file(path: &Path) -> Option<RunningEmulator> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let pid: u32 = name.strip_prefix("pid_")?.strip_suffix(".ini")?.parse().ok()?;
    let fields = parse_ini(&std::fs::read_to_string(path).ok()?);
    let serial = fields
        .get("port.serial")
        .map(|port| format!("emulator-{port}"))?;
    Some(RunningEmulator {
        pid,
        serial,
        // `avd.id` is the name the emulator is started with (`-avd`);
        // `avd.name` can be the DISPLAY name ("Pixel 9 API 36" for
        // `Pixel9_API36`, seen live), which matches nothing else.
        avd_name: fields
            .get("avd.id")
            .or_else(|| fields.get("avd.name"))
            .cloned()
            .unwrap_or_default(),
        grpc_port: fields.get("grpc.port").and_then(|p| p.parse().ok()),
        grpc_token: fields.get("grpc.token").cloned().filter(|t| !t.is_empty()),
        version: fields.get("emulator.version").cloned(),
    })
}

/// Which of `pids` are running EMULATOR processes.
///
/// A crashed emulator leaves its discovery file behind, and Windows reuses
/// process ids: a stale `pid_2456.ini` (a TV emulator, serial 5554) sat
/// beside a live Pixel on the same serial. A pid that now belongs to some
/// other program must not revive the file, so the name has to be the
/// emulator's (`qemu-system-*` or `emulator*`).
fn alive_pids(pids: &[u32]) -> Vec<u32> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    if pids.is_empty() {
        return Vec::new();
    }
    let wanted: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&wanted), true, ProcessRefreshKind::nothing());
    pids.iter()
        .copied()
        .filter(|p| {
            sys.process(Pid::from_u32(*p))
                .is_some_and(|process| is_emulator_name(&process.name().to_string_lossy()))
        })
        .collect()
}

fn is_emulator_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("qemu-system") || name.starts_with("emulator")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_serial_port_and_token_an_emulator_announces() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("pid_2456.ini"),
            "emulator.build=14472402\nport.serial=5554\nemulator.version=36.3.10.0\navd.id=Pixel9_API36\nport.adb=5555\navd.name=Pixel 9 API 36\ngrpc.port=8554\ngrpc.token=secret\n",
        )
        .unwrap();
        // Folders and unrelated files beside it are ignored.
        std::fs::create_dir_all(dir.path().join("2456")).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let found = scan(&[dir.path().to_path_buf()]);
        assert_eq!(found.len(), 1);
        let e = &found[0];
        assert_eq!((e.pid, e.serial.as_str(), e.avd_name.as_str()), (2456, "emulator-5554", "Pixel9_API36"));
        assert_eq!(e.grpc_port, Some(8554));
        assert_eq!(e.grpc_token.as_deref(), Some("secret"));
        assert!(!format!("{e:?}").contains("secret"), "the token never reaches a log line");
        assert!(!serde_json::to_string(e).unwrap().contains("secret"), "nor the settings page");
    }

    #[test]
    fn adb_devices_yields_ready_emulators_only_never_a_usb_phone() {
        let out = "List of devices attached\nemulator-5554\tdevice\nemulator-5556\toffline\nR5CT1234ABC\tdevice\n\n";
        assert_eq!(emulator_serials(out), ["emulator-5554"]);
    }

    #[test]
    fn a_file_without_a_serial_is_not_an_emulator() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pid_7.ini"), "grpc.port=8554\n").unwrap();
        assert!(scan(&[dir.path().to_path_buf()]).is_empty());
    }

    #[test]
    fn a_dead_pid_or_another_programs_pid_is_not_an_emulator() {
        assert!(alive_pids(&[u32::MAX - 7]).is_empty(), "a free pid");
        // This test binary is alive, but it is not an emulator: a reused pid.
        assert!(alive_pids(&[std::process::id()]).is_empty());
        assert!(is_emulator_name("qemu-system-x86_64.exe"));
        assert!(is_emulator_name("emulator.exe"));
        assert!(!is_emulator_name("chrome.exe"));
    }
}
