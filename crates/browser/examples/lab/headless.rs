//! The runs that need no window (`--agent`, `--signin`, `--idle`). The window toolkit is
//! never started: Chromium draws off screen. A watcher asks Windows for any
//! visible window of this program or its children for as long as the run
//! lasts, and writes what it saw into the result.
use super::cost::family;
use crate::engine::data_folder;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible};

const LOOK: Duration = Duration::from_millis(50); // theme-exempt: how often the watcher looks

struct Search {
    ours: Vec<u32>,
    found: Vec<String>,
}

unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
    // The pointer is the `Search` that `visible` holds for the whole call.
    let search = unsafe { &mut *(search.0 as *mut Search) };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    if search.ours.contains(&owner) && unsafe { IsWindowVisible(window) }.as_bool() {
        let mut class = [0u16; 128];
        let length = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
        let mut title = [0u16; 128];
        let titled = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
        search.found.push(format!("{} \"{}\"", String::from_utf16_lossy(&class[..length]), String::from_utf16_lossy(&title[..titled])));
    }
    true.into()
}

/// The classes of the windows on screen that belong to these processes.
fn visible(ours: Vec<u32>) -> Result<Vec<String>, String> {
    let mut search = Search { ours, found: Vec::new() };
    unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize)) }.map_err(|e| e.to_string())?;
    Ok(search.found)
}

/// A window reached the person's screen: end this program and every child now.
fn end_everything(data: &std::path::Path, found: &[String]) -> ! {
    let _ = std::fs::write(data.join("window-seen.txt"), format!("ended: a visible window appeared: {}\n", found.join(", ")));
    for id in family().into_iter().filter(|id| *id != std::process::id()) {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, id) {
                let _ = TerminateProcess(process, 9);
                let _ = CloseHandle(process);
            }
        }
    }
    std::process::exit(9)
}

/// Whether the arguments ask for a run that opens nothing.
pub fn wanted() -> bool {
    super::has("--agent") || super::has("--signin") || super::has("--idle") || super::has("--raise")
}

fn raise() -> String {
    let kind = super::argument("--raise").unwrap_or_default();
    match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime.block_on(super::raise::run(&kind)),
        Err(error) => format!("FAIL no runtime: {error}"),
    }
}

pub fn run() {
    let data = data_folder();
    let done = Arc::new(AtomicBool::new(false));
    let seen: Arc<Mutex<(u64, BTreeSet<String>)>> = Arc::default();
    let watcher = {
        let (done, seen, data) = (done.clone(), seen.clone(), data.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let found = visible(family()).unwrap_or_else(|e| vec![format!("could not look: {e}")]);
                if !found.is_empty() {
                    end_everything(&data, &found);
                }
                let mut seen = seen.lock().unwrap();
                if seen.0 % 20 == 0 {
                    let note = format!("{} looks, no visible window\n", seen.0);
                    let _ = std::fs::write(data.join("window-watch.txt"), note);
                }
                seen.0 += 1;
                seen.1.extend(found);
                drop(seen);
                std::thread::sleep(LOOK);
            }
        })
    };
    let (file, text) = if super::has("--raise") {
        ("result-raise.txt", raise())
    } else if super::has("--idle") {
        ("result-idle.txt", idle(&data))
    } else if super::has("--signin") {
        ("result-signin.txt", signin(&data))
    } else {
        ("result-agent.txt", agent(&data))
    };
    done.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    let seen = seen.lock().unwrap();
    let watched = format!("visible windows of this program, {} looks: {}", seen.0, seen.1.len());
    let names = seen.1.iter().cloned().collect::<Vec<_>>().join(", ");
    let _ = std::fs::write(data.join(file), format!("{watched} {names}\n{text}"));
}

fn agent(data: &std::path::Path) -> String {
    if super::pages(data, "counter.html").is_none() {
        return "FAIL the test pages could not be written".into();
    }
    let (browser, asked) = crate::agent::NativeBrowser::new();
    let minutes = super::argument("--minutes").and_then(|m| m.parse().ok());
    super::agents::run(browser, asked, data, minutes)
}

fn signin(_: &std::path::Path) -> String {
    match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime.block_on(super::signin::run()),
        Err(error) => format!("FAIL no runtime: {error}"),
    }
}

/// A page left alone for `--minutes`, for the check that nothing calls home.
fn idle(data: &std::path::Path) -> String {
    let Some(local) = super::pages(data, "counter.html") else {
        return "FAIL the test pages could not be written".into();
    };
    let url = super::argument("--url").unwrap_or(local);
    let minutes: f64 = super::argument("--minutes").and_then(|m| m.parse().ok()).unwrap_or(10.);
    let (bell, _painted) = async_channel::bounded(1);
    let (tell, _events) = async_channel::bounded(64);
    let page = crate::engine::Page::open(&url, 800, 600, 1.0, bell, tell, Vec::new());
    std::thread::sleep(Duration::from_secs_f64(minutes * 60.));
    let ticks = page.paints();
    page.close();
    std::thread::sleep(Duration::from_secs(1)); // theme-exempt: letting Chromium close
    format!("left alone {minutes} min, {ticks} pictures painted\n")
}
