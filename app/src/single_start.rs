//! One window for one set of window files. A second start (the icon, `aurora .`,
//! Explorer's menu) brings the open window forward, has it open the folder it
//! was started with, and ends, before Chromium starts: two programs cannot
//! share its profile, so a second window would have no browser.
//!
//! The first holds a lock on `running.lock` in the window's folder, so a run on
//! made-up data (`--data`, its own folder) never meets the person's. A second
//! start leaves `<pid>.open` there; the first reads and removes it. One that is
//! not taken within a few seconds means the first is stuck, and a second window
//! opens, as today's Aurora does.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{app_log, look, options::Options};

const LOCK: &str = "running.lock";
/// The first window's handle and process, for bringing it forward.
const WINDOW: &str = "running.json";
const ASKED: &str = "open";
const LOOK_EVERY: Duration = Duration::from_millis(150); // theme-exempt: a check, not motion
const ANSWER_WITHIN: Duration = Duration::from_secs(3); // theme-exempt: how long a stuck window is given

/// What a second start asks of the first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub folder: Option<String>,
    /// Bring the window forward. Not for a start made by `aurora agent`.
    pub front: bool,
}

/// What the first window holds.
pub struct First {
    _lock: Option<File>,
    pub asked: async_channel::Receiver<Asked>,
}

static FIRST: OnceLock<First> = OnceLock::new();

/// Whether this program is the one to open a window. `false`: the open one was
/// given what was asked, and this program should end.
pub fn claim() -> bool {
    if FIRST.get().is_some() {
        return true;
    }
    let options = Options::from_args(std::env::args().skip(1));
    // Made-up chats are a picture of the window, never the person's.
    if options.sample {
        return true;
    }
    let Some(folder) = look::folder() else {
        return true;
    };
    let asked = Asked {
        folder: options.open.or(options.project).map(|folder| {
            // The first window has a different current folder.
            std::path::absolute(&folder).map_or(folder, |full| full.to_string_lossy().into_owned())
        }),
        front: !options.agent && !options.no_focus,
    };
    match start(&folder, &asked, ANSWER_WITHIN) {
        Some(first) => {
            // Set once: `claim` answered above when it was already.
            let _ = FIRST.set(first);
            true
        }
        None => false,
    }
}

/// The requests of later starts, for the window to take.
pub fn asked() -> Option<async_channel::Receiver<Asked>> {
    FIRST.get().map(|first| first.asked.clone())
}

/// [`claim`] in `folder`. `None`: handed to the window that has it.
pub fn start(folder: &Path, wanted: &Asked, wait: Duration) -> Option<First> {
    let (send, asked) = async_channel::unbounded();
    let alone = |lock| Some(First { _lock: lock, asked: asked.clone() });
    let file = std::fs::create_dir_all(folder).and_then(|()| {
        OpenOptions::new().create(true).truncate(false).write(true).open(folder.join(LOCK))
    });
    let file = match file {
        Ok(file) => file,
        Err(error) => {
            app_log::warn(&format!("could not tell whether a window is open: {error}"));
            return alone(None);
        }
    };
    match file.try_lock() {
        Ok(()) => {
            // Left by a start that nobody answered: not for this window.
            for stale in requests(folder) {
                let _ = std::fs::remove_file(stale);
            }
            let _ = std::fs::remove_file(folder.join(WINDOW));
            watch(folder.to_path_buf(), send);
            alone(Some(file))
        }
        Err(TryLockError::WouldBlock) => {
            if hand_over(folder, wanted, wait) {
                None
            } else {
                app_log::warn("the open window did not answer; opening a second one");
                alone(None)
            }
        }
        Err(TryLockError::Error(error)) => {
            app_log::warn(&format!("could not tell whether a window is open: {error}"));
            alone(None)
        }
    }
}

fn requests(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == ASKED))
        .collect()
}

fn watch(folder: PathBuf, send: async_channel::Sender<Asked>) {
    let started = std::thread::Builder::new().name("aurora-second-start".into()).spawn(move || loop {
        for path in requests(&folder) {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            // Removing it is the answer the second start waits for.
            if std::fs::remove_file(&path).is_err() {
                continue;
            }
            match serde_json::from_str::<Asked>(&text) {
                // Fails only once the window has closed.
                Ok(asked) => drop(send.try_send(asked)),
                Err(error) => app_log::warn(&format!("a second start could not be read: {error}")),
            }
        }
        std::thread::sleep(LOOK_EVERY);
    });
    if let Err(error) = started {
        app_log::warn(&format!("a second start will open a second window: {error}"));
    }
}

/// Leave the request and wait for the first window to take it.
fn hand_over(folder: &Path, wanted: &Asked, wait: Duration) -> bool {
    let path = folder.join(format!("{}.{ASKED}", std::process::id()));
    let temp = path.with_extension("tmp");
    let written = serde_json::to_string(wanted)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&temp, text))
        .and_then(|()| std::fs::rename(&temp, &path));
    if let Err(error) = written {
        app_log::warn(&format!("the open window could not be asked: {error}"));
        return false;
    }
    let until = Instant::now() + wait;
    loop {
        // While waiting, not after: this program, just started by the person,
        // is the one Windows lets take the foreground.
        if wanted.front {
            forward(folder);
        }
        if !path.exists() {
            return true;
        }
        if Instant::now() >= until {
            // Still there: take it back, so it is not acted on later.
            return std::fs::remove_file(&path).is_err();
        }
        std::thread::sleep(Duration::from_millis(50)); // theme-exempt: waiting for the answer
    }
}

/// Say which window is the first one, once it exists.
#[cfg(windows)]
pub fn announce(window: &gpui_kit::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Some(folder) = look::folder() else { return };
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else { return };
    let text = serde_json::json!({ "pid": std::process::id(), "hwnd": win32.hwnd.get() }).to_string();
    if let Err(error) = std::fs::write(folder.join(WINDOW), text) {
        app_log::warn(&format!("a second start will not bring this window forward: {error}"));
    }
}

#[cfg(not(windows))]
pub fn announce(_: &gpui_kit::Window) {}

#[cfg(windows)]
fn forward(folder: &Path) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow,
        SW_RESTORE,
    };

    let Ok(text) = std::fs::read_to_string(folder.join(WINDOW)) else { return };
    let Ok(found) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let (Some(pid), Some(hwnd)) = (found["pid"].as_u64(), found["hwnd"].as_i64()) else { return };
    let hwnd = hwnd as isize as windows_sys::Win32::Foundation::HWND;
    // SAFETY: plain calls on a handle that is first checked to still be that
    // process's window; one that closed in between makes them fail harmlessly.
    unsafe {
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if u64::from(owner) != pid {
            return;
        }
        AllowSetForegroundWindow(owner);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn forward(_: &Path) {}

#[cfg(test)]
mod tests;
