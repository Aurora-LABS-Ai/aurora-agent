//! Is this window the one in front? GPUI calls the window inactive while the
//! web page inside it holds the keyboard, so Windows is asked too.

use gpui_kit::Window;

#[cfg(target_os = "windows")]
pub fn is_in_front(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    if window.is_window_active() {
        return true;
    }
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    match handle.as_raw() {
        // SAFETY: no arguments, returns a handle or null.
        RawWindowHandle::Win32(win32) => unsafe {
            GetForegroundWindow() as isize == win32.hwnd.get()
        },
        _ => false,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_in_front(window: &Window) -> bool {
    window.is_window_active()
}
