//! Making a WebView2 page. Creating one waits inside Windows' message loop,
//! so anything that also waits for the app (the message box's blinking cursor,
//! an input event) runs while we are still in the call. If the app is borrowed
//! at that moment, the window dies with "RefCell already borrowed".
//!
//! So: `build_child` is only ever called from the body of a spawned task,
//! never from inside `update`, a listener or `render`. See `../READY.md`.

use std::num::NonZeroIsize;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use wry::raw_window_handle::{HandleError, Win32WindowHandle, WindowHandle};

/// The Windows handle of a window, kept so that the page can be made after the
/// window is no longer borrowed.
#[derive(Clone, Copy)]
pub struct Parent(NonZeroIsize);

impl Parent {
    pub fn hwnd(self) -> windows_sys::Win32::Foundation::HWND {
        self.0.get() as windows_sys::Win32::Foundation::HWND
    }

    pub fn of(window: &gpui_kit::Window) -> Option<Self> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self(handle.hwnd)),
            _ => None,
        }
    }
}

impl wry::raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = Win32WindowHandle::new(self.0);
        let raw = wry::raw_window_handle::RawWindowHandle::Win32(handle);
        // SAFETY: the handle is the app's own window. If that window has been
        // closed in the meantime, Windows refuses the child and `build` fails.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

/// Hidden and without the keyboard: the panel shows it when it has a place.
pub fn build_child(parent: Parent, html: String) -> wry::Result<wry::WebView> {
    wry::WebViewBuilder::new()
        .with_html(html)
        .with_visible(false)
        .with_focused(false)
        .build_as_child(&parent)
}
