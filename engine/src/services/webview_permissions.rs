//! Configure platform WebView native behavior and auto-grant permissions
//! that Aurora gates through its own in-app modals.
//!
//! On Windows (WebView2), this runs once per window on the WebView UI thread:
//!   1. Disables browser-chrome leaks (`IsStatusBarEnabled`, `IsZoomControlEnabled`,
//!      `IsPinchZoomEnabled`) so hovering links never shows Microsoft Edge's
//!      white bottom-left URL bar and accidental Ctrl+Wheel / touchpad pinch
//!      never warps the app chrome.
//!   2. Intercepts `PermissionRequested` to auto-allow microphone access,
//!      which Aurora already gates through its own themed modal.

use tauri::WebviewWindow;

/// Attach Aurora's native WebView settings and permission handler to a window.
pub fn install_permission_handler(window: &WebviewWindow) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_impl::install(window)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(windows)]
mod windows_impl {
    use tauri::WebviewWindow;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings5, COREWEBVIEW2_PERMISSION_KIND,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::PermissionRequestedEventHandler;
    use windows::core::Interface;

    pub(super) fn install(window: &WebviewWindow) -> Result<(), String> {
        window
            .with_webview(|platform_webview| {
                // SAFETY: we're on the WebView UI thread; the COM
                // objects are not shared across threads.
                unsafe {
                    let controller = platform_webview.controller();
                    let webview2 = match controller.CoreWebView2() {
                        Ok(v) => v,
                        Err(err) => {
                            crate::logging::log_warn(
                                "webview.permissions",
                                &format!(
                                    "CoreWebView2 unavailable, native WebView setup skipped: {err}"
                                ),
                            );
                            return;
                        }
                    };

                    // Strip browser-only chrome so the window behaves like a
                    // native desktop app rather than an embedded Edge tab.
                    if let Ok(settings) = webview2.Settings() {
                        let _ = settings.SetIsStatusBarEnabled(false);
                        let _ = settings.SetIsZoomControlEnabled(false);
                        if let Ok(settings5) = settings.cast::<ICoreWebView2Settings5>() {
                            let _ = settings5.SetIsPinchZoomEnabled(false);
                        }
                    }

                    let handler =
                        PermissionRequestedEventHandler::create(Box::new(|_sender, args| {
                            let Some(args) = args else { return Ok(()) };
                            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                            args.PermissionKind(&mut kind)?;
                            if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
                                args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                            }
                            Ok(())
                        }));

                    let mut token: i64 = 0;
                    if let Err(err) = webview2.add_PermissionRequested(&handler, &mut token) {
                        crate::logging::log_warn(
                            "webview.permissions",
                            &format!(
                                "add_PermissionRequested failed, native mic prompt will fall through: {err}"
                            ),
                        );
                    }
                }
            })
            .map_err(|err| format!("with_webview dispatch failed: {err}"))
    }
}
