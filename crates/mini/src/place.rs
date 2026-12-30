//! Where the small window stands. The person puts it somewhere; it then opens
//! and folds from there: in the lower half of the screen its bottom edge stays
//! and it grows up, in the upper half its top edge stays and it grows down.
//!
//! Every place is worked out from that one spot, never from the place before,
//! so opening and folding a hundred times moves it nowhere. All numbers are the
//! screen's own pixels.

use std::path::Path;

use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub left: i32,
    /// The edge that stays: the bottom one when `up`, else the top one.
    pub edge: i32,
    pub up: bool,
}

impl Spot {
    /// The spot of a window the person has just put at `rect`.
    pub fn of(rect: Rect, screen: Rect) -> Self {
        let up = rect.top + rect.bottom > screen.top + screen.bottom;
        Self { left: rect.left, edge: if up { rect.bottom } else { rect.top }, up }
    }

    /// The lower right corner of a screen.
    pub fn first(screen: Rect, width: i32, margin: i32) -> Self {
        Self { left: screen.right - margin - width, edge: screen.bottom - margin, up: true }
    }

    /// The window at this spot, `width` by `height`, wholly on the screen.
    pub fn rect(self, width: i32, height: i32, screen: Rect) -> Rect {
        let top = if self.up { self.edge - height } else { self.edge };
        let left = self.left.min(screen.right - width).max(screen.left);
        let top = top.min(screen.bottom - height).max(screen.top);
        Rect { left, top, right: left + width, bottom: top + height }
    }

    pub fn read(file: &Path) -> Option<Self> {
        let value: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
        let number = |key: &str| i32::try_from(value[key].as_i64()?).ok();
        Some(Self { left: number("left")?, edge: number("edge")?, up: value["up"].as_bool()? })
    }

    /// Written beside, then renamed: a program killed halfway leaves the old one.
    pub fn write(self, file: &Path) -> std::io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = file.with_extension("json.writing");
        std::fs::write(&part, json!({"left": self.left, "edge": self.edge, "up": self.up}).to_string())?;
        std::fs::rename(part, file)
    }
}

#[cfg(target_os = "windows")]
pub use windows::Hand;

#[cfg(target_os = "windows")]
mod windows {
    use gpui_kit::{Rgba, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, RedrawWindow, HMONITOR,
            MONITORINFO, MONITOR_DEFAULTTONEAREST, RDW_INVALIDATE, RDW_UPDATENOW,
        },
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, PostMessageW, SetWindowPos,
            SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW, WM_SYSCOMMAND,
        },
    };

    use super::{Rect, Spot};

    /// Declared here: turning these features on in `windows-sys` rebuilds every
    /// crate that uses it.
    mod by_hand {
        #[link(name = "dwmapi")]
        extern "system" {
            pub fn DwmSetWindowAttribute(
                window: windows_sys::Win32::Foundation::HWND,
                attribute: u32,
                value: *const core::ffi::c_void,
                size: u32,
            ) -> i32;
        }
        #[link(name = "user32")]
        extern "system" {
            pub fn ReleaseCapture() -> i32;
        }
        pub const CORNERS: u32 = 33;
        pub const ROUND: u32 = 2;
        pub const BORDER: u32 = 34;
        /// Move, begun with the mouse on the title.
        pub const MOVE_BY_HAND: usize = 0xF012;
    }

    fn of(r: RECT) -> Rect {
        Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }

    fn work_area(monitor: HMONITOR) -> Rect {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: `info` is sized as the call asks. When it fails the area stays
        // empty, which no window is moved for.
        unsafe { GetMonitorInfoW(monitor, &mut info) };
        of(info.rcWork)
    }

    /// Windows' own handle of the small window.
    #[derive(Clone, Copy, PartialEq)]
    pub struct Hand(isize);

    impl Hand {
        pub fn of(window: &Window) -> Option<Self> {
            match HasWindowHandle::window_handle(window).ok()?.as_raw() {
                RawWindowHandle::Win32(win32) => Some(Self(win32.hwnd.get())),
                _ => None,
            }
        }

        fn hwnd(self) -> HWND {
            self.0 as HWND
        }

        pub fn rect(self) -> Rect {
            let mut r: RECT = unsafe { std::mem::zeroed() };
            // SAFETY: a rectangle of ours to write to.
            unsafe { GetWindowRect(self.hwnd(), &mut r) };
            of(r)
        }

        /// What Windows keeps around the drawn part, across and down.
        pub fn frame(self) -> (i32, i32) {
            let outer = self.rect();
            let mut inner: RECT = unsafe { std::mem::zeroed() };
            // SAFETY: a rectangle of ours to write to.
            unsafe { GetClientRect(self.hwnd(), &mut inner) };
            (outer.right - outer.left - inner.right, outer.bottom - outer.top - inner.bottom)
        }

        /// The screen this window is on, without its taskbar.
        pub fn screen(self) -> Rect {
            // SAFETY: no pointers.
            work_area(unsafe { MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST) })
        }

        /// The screen a spot is on, or the nearest when that one is gone.
        pub fn screen_of(spot: Spot, width: i32) -> Rect {
            let y = if spot.up { spot.edge - 1 } else { spot.edge };
            let at = POINT { x: spot.left + width / 2, y };
            // SAFETY: no pointers.
            work_area(unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) })
        }

        /// Move and size it, and show it, without taking the keyboard. Not to be
        /// called while the app is borrowed: the window hears its new size here.
        pub fn put(self, r: Rect) {
            // SAFETY: our own window; nothing is kept.
            unsafe {
                SetWindowPos(
                    self.hwnd(),
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                // Drawn for its new size now, not at the next frame: until then
                // the part it has grown by is black.
                RedrawWindow(self.hwnd(), std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_UPDATENOW);
            };
        }

        /// Windows' round corners and shadow, with a thin edge of this colour.
        /// Windows 10 has neither and keeps its square ones.
        pub fn dress(self, edge: Rgba) {
            let part = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
            let edge = part(edge.r) | part(edge.g) << 8 | part(edge.b) << 16;
            for (attribute, value) in [(by_hand::CORNERS, by_hand::ROUND), (by_hand::BORDER, edge)] {
                // SAFETY: a number of ours and its size.
                unsafe {
                    by_hand::DwmSetWindowAttribute(self.hwnd(), attribute, (&raw const value).cast(), 4)
                };
            }
        }

        /// The pointer is down on it and has moved: Windows moves the window
        /// with it from here on.
        pub fn carry(self) {
            // SAFETY: no pointers; the message is handled after this returns.
            unsafe {
                by_hand::ReleaseCapture();
                PostMessageW(self.hwnd(), WM_SYSCOMMAND, by_hand::MOVE_BY_HAND, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1040 };

    fn tall(r: Rect) -> i32 {
        r.bottom - r.top
    }

    #[test]
    fn it_opens_up_from_the_bottom_and_down_from_the_top() {
        let low = Spot::first(SCREEN, 340, 16);
        let line = low.rect(340, 38, SCREEN);
        assert_eq!((line.right, line.bottom), (1904, 1024));
        let open = low.rect(340, 260, SCREEN);
        assert_eq!((open.bottom, tall(open), open.left), (1024, 260, line.left));

        let high = Spot::of(Rect { left: 30, top: 20, right: 370, bottom: 58 }, SCREEN);
        let open = high.rect(340, 260, SCREEN);
        assert_eq!((open.top, open.bottom), (20, 280));
    }

    #[test]
    fn opening_and_folding_again_moves_it_nowhere() {
        // Just over the middle, so it grows down and is pushed up by the edge.
        let screen = Rect { bottom: 400, ..SCREEN };
        let line = Rect { left: 50, top: 170, right: 390, bottom: 208 };
        let spot = Spot::of(line, screen);
        assert!(!spot.up);
        assert_eq!(spot.rect(340, 300, screen).bottom, 400, "whole on the screen");
        assert_eq!(spot.rect(340, 38, screen), line);
    }

    #[test]
    fn a_spot_on_a_screen_that_is_gone_comes_back_whole() {
        let gone = Spot { left: 3000, edge: 2000, up: true };
        assert_eq!(gone.rect(340, 100, SCREEN), Rect { left: 1580, top: 940, right: 1920, bottom: 1040 });
        let gone = Spot { left: -900, edge: -50, up: false };
        assert_eq!(gone.rect(340, 100, SCREEN), Rect { left: 0, top: 0, right: 340, bottom: 100 });
    }

    #[test]
    fn the_spot_is_read_back_and_rubbish_is_not() {
        let file = std::env::temp_dir().join(format!("aurora-mini-{}.json", std::process::id()));
        let spot = Spot { left: -200, edge: 900, up: true };
        spot.write(&file).unwrap();
        assert_eq!(Spot::read(&file), Some(spot));
        std::fs::write(&file, r#"{"left": 3}"#).unwrap();
        assert_eq!(Spot::read(&file), None);
        std::fs::remove_file(&file).unwrap();
    }
}
