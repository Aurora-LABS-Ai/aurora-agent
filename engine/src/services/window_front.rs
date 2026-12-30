//! Whether a window is the one in front, asked of the operating system.
//!
//! Preferences → Notifications plays its sound "only in the background" and
//! lights the taskbar button only while Aurora is not in front. The window
//! first asked Tauri's `Window::is_focused` for that, and on Windows it cannot
//! answer: it reports keyboard focus on the top-level window itself, and the
//! page lives in a WebView2 child that takes the focus the moment the window
//! is clicked or typed in. So a window the person was typing in read as "not
//! focused" and the sound played every time (Alvan, 2026-11-10). Tauri patches
//! its focus *events* for exactly this reason, but not `is_focused`.
//!
//! The foreground window is what "in front" means, and it does not change
//! when focus moves between the page, the browser dock's own WebViews and the
//! window frame, so this asks for that instead.

/// Whether `ours` is in front, given the foreground window and the window
/// that owns the foreground one. A dialog or menu a window owns (a file
/// picker, say) counts as that window being in front. Pure, for tests.
pub fn is_in_front(foreground: usize, foreground_root_owner: usize, ours: usize) -> bool {
    ours != 0 && (foreground == ours || foreground_root_owner == ours)
}

/// Whether the window that called is the one in front.
///
/// `async` so it never runs on the window's main thread.
#[tauri::command]
pub async fn window_is_in_front(window: tauri::Window) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetAncestor, GetForegroundWindow, GA_ROOTOWNER,
        };

        let ours = window
            .hwnd()
            .map_err(|error| format!("Couldn't read the window's handle: {error}"))?
            .0 as usize;
        // SAFETY: both calls only read window-manager state and accept any
        // handle, including null (no foreground window while one is changing).
        let (foreground, root_owner) = unsafe {
            let foreground = GetForegroundWindow();
            (foreground as usize, GetAncestor(foreground, GA_ROOTOWNER) as usize)
        };
        Ok(is_in_front(foreground, root_owner, ours))
    }
    #[cfg(not(target_os = "windows"))]
    {
        window
            .is_focused()
            .map_err(|error| format!("Couldn't read the window's focus: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::is_in_front;

    #[test]
    fn the_foreground_window_is_in_front() {
        assert!(is_in_front(7, 7, 7));
    }

    #[test]
    fn a_dialog_the_window_owns_keeps_it_in_front() {
        assert!(is_in_front(9, 7, 7));
    }

    #[test]
    fn another_app_in_front_means_not_in_front() {
        assert!(!is_in_front(3, 3, 7));
    }

    #[test]
    fn no_foreground_window_means_not_in_front() {
        assert!(!is_in_front(0, 0, 7));
        assert!(!is_in_front(0, 0, 0));
    }
}
