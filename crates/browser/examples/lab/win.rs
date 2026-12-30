//! Minimizing and restoring our own test window without taking the keyboard.
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE,
};

#[derive(Clone, Copy)]
pub struct Handle(isize);

pub fn handle(window: &Window) -> Option<Handle> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(Handle(h.hwnd.get())),
        _ => None,
    }
}

impl Handle {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut std::ffi::c_void)
    }

    pub fn minimize(self) {
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_SHOWMINNOACTIVE);
        }
    }

    pub fn restore(self) {
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
        }
    }

    /// Put this window directly under `cover`, activating nothing.
    pub fn go_under(self, cover: Handle) {
        unsafe {
            let _ = SetWindowPos(self.hwnd(), Some(cover.hwnd()), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    /// A new size in screen pixels, activating nothing.
    pub fn resize(self, width: i32, height: i32) {
        unsafe {
            let _ = SetWindowPos(self.hwnd(), None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    pub fn minimized(self) -> bool {
        unsafe { IsIconic(self.hwnd()).as_bool() }
    }
}
