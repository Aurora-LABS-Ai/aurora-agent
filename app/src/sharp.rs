//! Tells Windows that this program draws for the screen it is on.
//!
//! A program that does not is drawn at 100% and stretched like a photo: on a
//! screen at 150% every letter is soft. Neither CEF's bootstrap (its manifest
//! says nothing) nor GPUI says it, only Chromium does when it starts, and it
//! does not start in a second window. So the window says it itself, first.

#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::HiDpi::{
    GetAwarenessFromDpiAwarenessContext, GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_PER_MONITOR_AWARE,
};

/// Whether this program draws in the screen's own pixels.
#[cfg(target_os = "windows")]
fn is_sharp() -> bool {
    // SAFETY: both only read this thread's setting.
    unsafe {
        GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) == DPI_AWARENESS_PER_MONITOR_AWARE
    }
}

/// To be called before anything makes a window. `Err` says that the window
/// will be stretched.
pub fn draw_sharp() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if is_sharp() {
            return Ok(());
        }
        // SAFETY: a constant is passed and nothing is kept.
        let set = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if set == 0 || !is_sharp() {
            return Err(format!(
                "Windows stretches this window, its text is soft: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_never_stretched() {
        assert_eq!(draw_sharp(), Ok(()));
        assert!(is_sharp());
        // Said twice (Chromium has said it already): still fine.
        assert_eq!(draw_sharp(), Ok(()));
    }
}
