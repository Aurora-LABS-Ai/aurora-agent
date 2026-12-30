//! Where the window was: size, place, monitor and whether it was maximised,
//! kept in `native-window.json` in the window's own folder.
//!
//! What is saved is Windows' own placement, in the monitor's real pixels, so
//! nothing is converted between scales. A maximised window keeps the size it
//! had before, and a place no monitor shows is brought back onto one.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::{app_log, look};

const FILE: &str = "native-window.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The size and place when not maximised.
    pub normal: Rect,
    pub maximized: bool,
}

/// `rect`, moved and if need be shrunk until the whole of it is inside `area`.
pub fn inside(rect: Rect, area: Rect) -> Rect {
    let width = (rect.right - rect.left).min(area.right - area.left);
    let height = (rect.bottom - rect.top).min(area.bottom - area.top);
    let left = rect.left.clamp(area.left, area.right - width);
    let top = rect.top.clamp(area.top, area.bottom - height);
    Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn file() -> Option<PathBuf> {
    look::folder().map(|folder| folder.join(FILE))
}

pub fn load() -> Option<Saved> {
    read(&std::fs::read_to_string(file()?).ok()?)
}

fn read(words: &str) -> Option<Saved> {
    let value: Value = serde_json::from_str(words).ok()?;
    let number = |key: &str| i32::try_from(value[key].as_i64()?).ok();
    let normal = Rect {
        left: number("left")?,
        top: number("top")?,
        right: number("right")?,
        bottom: number("bottom")?,
    };
    (normal.right > normal.left && normal.bottom > normal.top).then(|| Saved {
        normal,
        maximized: value["maximized"] == true,
    })
}

fn words(saved: Saved) -> String {
    let r = saved.normal;
    json!({"left": r.left, "top": r.top, "right": r.right, "bottom": r.bottom,
        "maximized": saved.maximized})
    .to_string()
}

/// Written beside, then renamed: a program killed halfway leaves the old place.
pub fn write(saved: Saved, to: &Path) -> std::io::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = to.with_extension("json.writing");
    std::fs::write(&part, words(saved))?;
    std::fs::rename(part, to)
}

pub fn keep(saved: Saved) {
    if let Some(file) = file() {
        if let Err(error) = write(saved, &file) {
            app_log::warn(&format!("the window's place was not saved: {error}"));
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows::{apply, current, start_bounds};

#[cfg(target_os = "windows")]
mod windows {
    use gpui_kit::{point, px, size, App, Bounds, DisplayId, Pixels, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, HMONITOR, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                GetForegroundWindow, GetWindowPlacement, SetForegroundWindow, SetWindowPlacement,
                SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
                WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
            },
        },
    };

    use super::{inside, Rect, Saved};

    fn info(monitor: HMONITOR) -> Option<MONITORINFO> {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: `info` is sized as the call asks.
        (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info)
    }

    /// A placement is counted from the primary monitor's work area, not from
    /// the screen: the difference is a taskbar at the top or the left.
    fn work_offset() -> (i32, i32) {
        // SAFETY: no pointers.
        let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        info(primary).map_or((0, 0), |i| {
            (i.rcWork.left - i.rcMonitor.left, i.rcWork.top - i.rcMonitor.top)
        })
    }

    /// The saved place brought onto the nearest monitor that shows it, and
    /// that monitor.
    fn on_screen(saved: Saved) -> (Rect, HMONITOR) {
        let (dx, dy) = work_offset();
        let r = saved.normal;
        let screen = RECT {
            left: r.left + dx,
            top: r.top + dy,
            right: r.right + dx,
            bottom: r.bottom + dy,
        };
        // SAFETY: a rectangle of ours.
        let monitor = unsafe { MonitorFromRect(&screen, MONITOR_DEFAULTTONEAREST) };
        let kept = info(monitor).map_or(r, |i| {
            let area = Rect {
                left: i.rcWork.left - dx,
                top: i.rcWork.top - dy,
                right: i.rcWork.right - dx,
                bottom: i.rcWork.bottom - dy,
            };
            inside(r, area)
        });
        (kept, monitor)
    }

    /// The same place in the terms the window is opened with, so that it first
    /// appears there.
    pub fn start_bounds(saved: Saved, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
        let (r, monitor) = on_screen(saved);
        let display = cx
            .displays()
            .into_iter()
            .find(|display| u64::from(display.id()) == monitor as u64)?;
        let (mut x, mut y) = (96, 96);
        // SAFETY: two values of ours to write to.
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } != 0 {
            return None;
        }
        let scale = x as f32 / 96.0;
        let (dx, dy) = work_offset();
        let logical = |v: i32| px(v as f32 / scale);
        Some((
            display.id(),
            Bounds::new(
                point(logical(r.left + dx), logical(r.top + dy)),
                size(logical(r.right - r.left), logical(r.bottom - r.top)),
            ),
        ))
    }

    fn handle(window: &Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as HWND),
            _ => None,
        }
    }

    fn placement(window: HWND) -> Option<WINDOWPLACEMENT> {
        let mut now = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: our own window and a structure sized as the call asks.
        (unsafe { GetWindowPlacement(window, &mut now) } != 0).then_some(now)
    }

    /// Put the window exactly where it was. `focus` false leaves the keyboard
    /// where it is.
    pub fn apply(saved: Saved, focus: bool, window: &Window) {
        let Some(hwnd) = handle(window) else {
            return;
        };
        let Some(mut wanted) = placement(hwnd) else {
            return;
        };
        let (r, _) = on_screen(saved);
        wanted.rcNormalPosition = RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        wanted.showCmd = match (saved.maximized, focus) {
            (true, _) => SW_SHOWMAXIMIZED,
            (false, true) => SW_SHOWNORMAL,
            (false, false) => SW_SHOWNOACTIVATE,
        } as u32;
        // SAFETY: reads which window has the keyboard.
        let before = unsafe { GetForegroundWindow() };
        // Twice: moving to a monitor of another scale resizes the window once.
        for _ in 0..2 {
            // SAFETY: our own window and a structure Windows filled.
            unsafe { SetWindowPlacement(hwnd, &wanted) };
        }
        if !focus && saved.maximized && !before.is_null() {
            // SAFETY: a window handle Windows gave us.
            unsafe { SetForegroundWindow(before) };
        }
    }

    /// Where the window is now.
    pub fn current(window: &Window) -> Option<Saved> {
        let now = placement(handle(window)?)?;
        let r = now.rcNormalPosition;
        let maximized = now.showCmd == SW_SHOWMAXIMIZED as u32
            || (now.showCmd == SW_SHOWMINIMIZED as u32 && now.flags & WPF_RESTORETOMAXIMIZED != 0);
        Some(Saved {
            normal: Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            },
            maximized,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect { left, top, right, bottom }
    }

    #[test]
    fn a_place_off_the_screen_comes_back_whole() {
        let area = rect(0, 0, 1920, 1040);
        // Left on a monitor that is gone.
        assert_eq!(inside(rect(2500, 100, 3500, 800), area), rect(920, 100, 1920, 800));
        assert_eq!(inside(rect(-900, -50, 100, 650), area), rect(0, 0, 1000, 700));
        // Larger than this monitor.
        assert_eq!(inside(rect(10, 10, 2600, 1500), area), area);
        // Already in view: untouched.
        assert_eq!(inside(rect(5, 6, 800, 600), area), rect(5, 6, 800, 600));
    }

    #[test]
    fn what_is_saved_is_read_back_and_rubbish_is_not() {
        let saved = Saved {
            normal: rect(-1280, 0, 0, 720),
            maximized: true,
        };
        assert_eq!(read(&words(saved)), Some(saved));
        assert_eq!(read("{}"), None);
        assert_eq!(read(r#"{"left":5,"top":0,"right":5,"bottom":9}"#), None);
    }
}
