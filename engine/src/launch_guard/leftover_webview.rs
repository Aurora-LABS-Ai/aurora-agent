//! WebView2 helpers left by an Aurora that is gone.
//!
//! WebView2 runs as a group of `msedgewebview2.exe` processes per browser
//! profile. A clean exit ends them; a killed or crashed Aurora can leave them
//! running, holding the profile, and the next Aurora then waits for them while
//! its window is built: 8.2 s and 13.4 s measured, against 0.8–1.4 s without
//! them. Called only when this process is the only Aurora with a window
//! ([`super::begin`]), so every helper on Aurora's profiles is a leftover.
//!
//! A helper is matched by its own `--user-data-dir=` argument naming one of
//! Aurora's profile folders exactly, never by name alone: every app built on
//! WebView2 runs `msedgewebview2.exe`.

use std::path::{Path, PathBuf};

/// Tauri's app identifier (`tauri.conf.json` → `identifier`). Tauri keeps the
/// main windows' WebView2 profile at `<LocalAppData>\<identifier>\EBWebView`.
/// A test keeps this equal to the config.
pub(super) const APP_IDENTIFIER: &str = "com.aurora.agent";

/// How long to wait for the ended helpers to be gone before building the window.
#[cfg(windows)]
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Aurora's WebView2 profile folders: the windows', and the hidden canvas
/// capture window's own (`services::canvas_capture`).
fn profile_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        dirs.push(local.join(APP_IDENTIFIER).join("EBWebView"));
    }
    dirs.push(crate::paths::canvas_capture_webview_dir());
    dirs
}

/// The folder a helper's command line names as its profile, if any.
fn user_data_dir_of<S: AsRef<str>>(args: &[S]) -> Option<String> {
    args.iter().find_map(|arg| {
        arg.as_ref()
            .strip_prefix("--user-data-dir=")
            .map(|value| value.trim_matches('"').to_string())
    })
}

/// The same folder however it is spelled: case, slash direction, trailing slash.
fn same_folder(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// End every WebView2 helper still holding one of Aurora's profiles, and wait
/// (up to [`EXIT_WAIT`]) for them to be gone. Logs what it did either way.
#[cfg(windows)]
pub(super) fn end_leftover_helpers() {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let started = std::time::Instant::now();
    let profiles = profile_dirs();
    let refresh = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);

    let leftovers: Vec<sysinfo::Pid> = system
        .processes()
        .iter()
        .filter(|(_, process)| process.name().eq_ignore_ascii_case("msedgewebview2.exe"))
        .filter(|(_, process)| {
            let args: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            user_data_dir_of(&args).is_some_and(|dir| profiles.iter().any(|p| same_folder(&dir, p)))
        })
        .map(|(pid, _)| *pid)
        .collect();

    if leftovers.is_empty() {
        return;
    }

    let mut refused = 0usize;
    for pid in &leftovers {
        if let Some(process) = system.process(*pid) {
            if !process.kill() {
                refused += 1;
            }
        }
    }

    // Wait for them to be gone: a profile is free only once its last helper is.
    let deadline = std::time::Instant::now() + EXIT_WAIT;
    let mut alive = leftovers.len();
    while std::time::Instant::now() < deadline {
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&leftovers), true, ProcessRefreshKind::nothing());
        alive = leftovers.iter().filter(|pid| system.process(**pid).is_some()).count();
        if alive == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let message = format!(
        "ended {} WebView2 helper(s) left by an earlier Aurora in {} ms ({} refused, {} still running)",
        leftovers.len(),
        started.elapsed().as_millis(),
        refused,
        alive,
    );
    if refused > 0 || alive > 0 {
        crate::logging::log_warn("startup", &message);
    } else {
        crate::logging::log_info("startup", &message);
    }
}

#[cfg(not(windows))]
pub(super) fn end_leftover_helpers() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifier_is_the_one_tauri_builds_the_profile_from() {
        let conf = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json"))
            .expect("tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(&conf).expect("json");
        assert_eq!(conf["identifier"].as_str(), Some(APP_IDENTIFIER));
    }

    #[test]
    fn a_helper_is_matched_by_its_own_profile_folder_only() {
        let ours = Path::new(r"C:\Users\A\AppData\Local\com.aurora.agent\EBWebView");
        let args = [
            "msedgewebview2.exe",
            "--type=renderer",
            r#"--user-data-dir="C:\Users\A\AppData\Local\com.aurora.agent\EBWebView""#,
        ];
        let dir = user_data_dir_of(&args).expect("named");
        assert!(same_folder(&dir, ours));
        assert!(same_folder(r"c:/users/a/appdata/local/COM.AURORA.AGENT/EBWebView/", ours));

        // Another app's helper, and one whose folder only starts like ours.
        let other = user_data_dir_of(&[r"--user-data-dir=C:\Users\A\AppData\Local\com.alvan.gadget-power\EBWebView"]).unwrap();
        assert!(!same_folder(&other, ours));
        assert!(!same_folder(r"C:\Users\A\AppData\Local\com.aurora.agent\EBWebView2", ours));
        assert!(user_data_dir_of(&["msedgewebview2.exe", "--type=gpu-process"]).is_none());
    }
}
