//! Photograph a canvas the way the Canvas panel draws it, without touching the
//! user's screen — what `canvas_screenshot` hands the model.
//!
//! ## Why a window of its own
//!
//! A canvas is an `<iframe>` inside the agent window, not a native page, so
//! the browser tools' capture (`ICoreWebView2::CapturePreview`, one call on a
//! webview) has nothing to point at; and capturing the agent window itself
//! needs the canvas on screen, which would mean moving the user's dock. So the
//! window builds the canvas document exactly as the panel does and hands it
//! here; it is drawn in a dedicated webview window parked off every monitor and
//! photographed with the same `CapturePreview` call the browser uses.
//!
//! ## Why the extra browser switches
//!
//! Measured 2026-11-20 (Edge, same engine): a page in a window off every
//! monitor IS drawn, but the engine marks it hidden (`document.hidden` true)
//! and throttles it to near-frozen — a 100 ms counter advanced 9 times in 10 s.
//! A canvas that draws after loading, animates in, or fills a chart a moment
//! later would be photographed half-built. With native occlusion tracking and
//! background throttling switched off it reported visible and ran at full
//! speed. Those switches go on THIS window only: on the agent window they would
//! keep it drawing at full cost behind every other app. WebView2 starts one
//! browser per storage folder with one set of switches, hence its own folder
//! (`paths::canvas_capture_webview_dir`).
//!
//! ## Isolation
//!
//! The canvas runs inside a sandboxed `<iframe>` (`allow-scripts`, opaque
//! origin), exactly as in the panel. The host page is Aurora's own empty
//! `canvas-capture.html`, in a window no capability names, so model-written
//! code reaches neither Aurora's commands nor the network (the canvas
//! document's own CSP still applies).
//!
//! The host page must have a real address. On `about:blank` the first
//! sandboxed frame crashed the whole WebView2 browser (`site_instance_impl.cc
//! Check failed: has_site_`, reproduced in Edge 158, 2026-11-20).
//!
//! ## Never waiting forever
//!
//! A DevTools call or a capture on a browser that died never answers. Every
//! step has its own time limit and the whole capture has one; on any failure
//! the window is closed, so the next capture starts a fresh browser.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, LogicalSize, Manager, Size, Webview, WebviewUrl, WebviewWindowBuilder};

use crate::services::browser_devtools::call_devtools;
use crate::services::browser_native_capture::capture_webview_png;
use crate::services::canvas_picture::{CanvasCapture, MAX_HEIGHT, MAX_WIDTH, MIN_WIDTH};

/// The capture window's label. Not in any capability file, so it has no IPC.
pub const CAPTURE_LABEL: &str = "aurora-canvas-capture";

/// wry's own defaults (it drops them when any argument is passed), plus the
/// three that keep an off-screen window drawing at full speed.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion \
     --disable-backgrounding-occluded-windows --disable-renderer-backgrounding";

/// Parked off every monitor. Not -32000: Windows uses that for minimized windows.
const PARK_X: f64 = -20_000.0;
const PARK_Y: f64 = -20_000.0;

/// Height used when the canvas never reports its own.
const FALLBACK_HEIGHT: u32 = 900;
/// The shortest window drawn, so a tiny canvas still has room to lay out.
const MIN_HEIGHT: u32 = 200;

/// How long a canvas gets to load and settle before it is photographed as is.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(8);
/// A reported height that has not changed for this long is the final one.
const STABLE_FOR: Duration = Duration::from_millis(400);
/// A loaded document that never reports a height (html, svg) is taken after this.
const NO_REPORT_GRACE: Duration = Duration::from_millis(1_200);

/// The longest one question to the page (or one photograph) may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a whole capture may take, start to finish.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(30);

/// One capture at a time: there is one window, and a second canvas loaded into
/// it mid-capture would be photographed in the first one's place.
static CAPTURE_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

/// Draw `html` (a complete canvas document) at `width` CSS pixels on
/// `background`, and photograph all of it.
pub async fn capture(app: &AppHandle, html: &str, width: u32, background: &str) -> Result<CanvasCapture, String> {
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return Err(format!("width must be {MIN_WIDTH}-{MAX_WIDTH} CSS pixels, got {width}"));
    }
    let _one_at_a_time = CAPTURE_LOCK.lock().await;

    let result = match tokio::time::timeout(CAPTURE_TIMEOUT, capture_inner(app, html, width, background)).await {
        Ok(result) => result,
        Err(_) => Err(format!(
            "the canvas screenshot did not finish within {} s",
            CAPTURE_TIMEOUT.as_secs()
        )),
    };
    if let Err(err) = &result {
        // A browser that crashed or stopped answering is not reused.
        crate::logging::log_warn("canvas_capture", &format!("capture failed, closing the window: {err}"));
        close_window(app);
    }
    result
}

/// Close the capture window; the next capture builds a fresh one.
fn close_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(CAPTURE_LABEL) {
        if let Err(err) = window.destroy() {
            crate::logging::log_warn("canvas_capture", &format!("could not close the capture window: {err}"));
        }
    }
}

async fn capture_inner(app: &AppHandle, html: &str, width: u32, background: &str) -> Result<CanvasCapture, String> {
    let webview = ensure_webview(app)?;
    resize(app, width, FALLBACK_HEIGHT)?;
    wait_for_blank_page(&webview).await?;

    evaluate(&webview, &load_script(html, background)?).await?;
    let settled = wait_until_settled(&webview).await?;

    let content_height = settled.height.unwrap_or(FALLBACK_HEIGHT);
    let drawn_height = content_height.clamp(MIN_HEIGHT, MAX_HEIGHT);
    resize(app, width, drawn_height)?;
    // One layout + paint at the new size before the frame is taken.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let png = capture_png(&webview).await?;
    // Leave nothing running: the next canvas starts from a blank page, and a
    // canvas with timers must not keep the window busy between captures.
    let _ = evaluate(&webview, "document.body.innerHTML = ''; true").await;

    Ok(CanvasCapture {
        png,
        content_height,
        drawn_height,
        runtime_error: settled.error,
        height_guessed: settled.height.is_none(),
    })
}

/// The capture window's webview, built on first use.
fn ensure_webview(app: &AppHandle) -> Result<Webview, String> {
    if let Some(webview) = app.get_webview(CAPTURE_LABEL) {
        return Ok(webview);
    }
    // A real page, never `about:blank` (see the module notes).
    WebviewWindowBuilder::new(app, CAPTURE_LABEL, WebviewUrl::App("canvas-capture.html".into()))
        .title("Aurora canvas capture")
        .inner_size(f64::from(MAX_WIDTH.min(1_000)), f64::from(FALLBACK_HEIGHT))
        .position(PARK_X, PARK_Y)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .visible(true)
        .additional_browser_args(BROWSER_ARGS)
        .data_directory(crate::paths::canvas_capture_webview_dir())
        .build()
        .map_err(|e| format!("could not open the canvas capture window: {e}"))?;
    hide_from_alt_tab(app);
    app.get_webview(CAPTURE_LABEL)
        .ok_or_else(|| "the canvas capture window opened but has no page".to_string())
}

/// `skip_taskbar` keeps the window off the taskbar but not out of Alt+Tab; a
/// tool window is left out of both. Best-effort: failing costs an extra entry
/// in Alt+Tab, never a capture.
fn hide_from_alt_tab(app: &AppHandle) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        };
        let Some(window) = app.get_webview_window(CAPTURE_LABEL) else {
            return;
        };
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let hwnd = hwnd.0 as windows_sys::Win32::Foundation::HWND;
        // SAFETY: `hwnd` is this process's own live window; only its extended
        // style bits are changed.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let style = (style | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

fn resize(app: &AppHandle, width: u32, height: u32) -> Result<(), String> {
    let window = app
        .get_webview_window(CAPTURE_LABEL)
        .ok_or_else(|| "the canvas capture window is gone".to_string())?;
    window
        .set_size(Size::Logical(LogicalSize::new(f64::from(width), f64::from(height))))
        .map_err(|e| format!("could not size the canvas capture window: {e}"))?;
    // Keep it parked: a resize must never bring it onto a monitor.
    let _ = window.set_position(tauri::Position::Logical(tauri::LogicalPosition::new(PARK_X, PARK_Y)));
    Ok(())
}

async fn evaluate(webview: &Webview, expression: &str) -> Result<Value, String> {
    let call = call_devtools(
        webview,
        "Runtime.evaluate",
        json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }),
    );
    let response = tokio::time::timeout(STEP_TIMEOUT, call)
        .await
        .map_err(|_| format!("the canvas capture page stopped answering (no reply in {} s)", STEP_TIMEOUT.as_secs()))?
        .map_err(|e| format!("the canvas capture page did not answer: {e}"))?;
    if let Some(details) = response.get("exceptionDetails") {
        return Err(format!("the canvas capture page script failed: {details}"));
    }
    Ok(response
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

/// A freshly built window may still be loading `about:blank`.
async fn wait_for_blank_page(webview: &Webview) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(state) = evaluate(webview, "document.readyState").await {
            if state.as_str() == Some("complete") {
                return Ok(());
            }
        }
        if Instant::now() > deadline {
            return Err("the canvas capture window never finished opening".to_string());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Put the canvas into a sandboxed frame on the blank page and start listening
/// for its height reports and crash reports (the same `aurora-canvas` messages
/// the panel listens to).
fn load_script(html: &str, background: &str) -> Result<String, String> {
    let doc = serde_json::to_string(html).map_err(|e| format!("canvas document: {e}"))?;
    let bg = serde_json::to_string(background).map_err(|e| format!("background: {e}"))?;
    Ok(format!(
        r#"(() => {{
  const doc = {doc};
  const bg = {bg};
  document.documentElement.style.cssText = 'margin:0;background:' + bg;
  document.body.style.cssText = 'margin:0;background:' + bg;
  document.body.innerHTML = '';
  const state = window.__auroraCapture = {{ height: 0, loaded: false, error: null, changedAt: Date.now(), loadedAt: 0 }};
  window.onmessage = (event) => {{
    const data = event.data;
    if (!data || data.source !== 'aurora-canvas' || event.source !== frame.contentWindow) return;
    if (data.type === 'size') {{
      const h = Math.ceil(Number(data.height));
      if (Number.isFinite(h) && h > 0 && h !== state.height) {{ state.height = h; state.changedAt = Date.now(); }}
    }} else if (data.type === 'error') {{
      state.error = String(data.message || 'the canvas crashed').slice(0, 2000);
    }}
  }};
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.setAttribute('referrerpolicy', 'no-referrer');
  frame.style.cssText = 'display:block;border:0;width:100%;height:100vh;background:' + bg;
  frame.onload = () => {{ state.loaded = true; state.loadedAt = Date.now(); }};
  frame.srcdoc = doc;
  document.body.appendChild(frame);
  return true;
}})()"#
    ))
}

struct Settled {
    /// The canvas's own height, or `None` when it never reported one.
    height: Option<u32>,
    error: Option<String>,
}

/// Wait for the canvas to load and its reported height to stop changing.
async fn wait_until_settled(webview: &Webview) -> Result<Settled, String> {
    let started = Instant::now();
    let mut last: Option<Value> = None;
    loop {
        let raw = evaluate(
            webview,
            "(() => { const s = window.__auroraCapture; return s ? { height: s.height, loaded: s.loaded, error: s.error, sinceChange: Date.now() - s.changedAt, sinceLoad: s.loadedAt ? Date.now() - s.loadedAt : 0 } : null; })()",
        )
        .await?;
        if !raw.is_null() {
            let loaded = raw.get("loaded").and_then(Value::as_bool).unwrap_or(false);
            let height = raw.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
            let since_change = Duration::from_millis(raw.get("sinceChange").and_then(Value::as_u64).unwrap_or(0));
            let since_load = Duration::from_millis(raw.get("sinceLoad").and_then(Value::as_u64).unwrap_or(0));
            let error = raw.get("error").and_then(Value::as_str).map(str::to_string);
            if loaded && height > 0 && since_change >= STABLE_FOR {
                return Ok(Settled { height: Some(height), error });
            }
            if loaded && height == 0 && since_load >= NO_REPORT_GRACE {
                return Ok(Settled { height: None, error });
            }
            last = Some(raw);
        }
        if started.elapsed() > SETTLE_TIMEOUT {
            // Photograph what is there rather than nothing, and say so.
            let height = last
                .as_ref()
                .and_then(|v| v.get("height"))
                .and_then(Value::as_u64)
                .filter(|h| *h > 0)
                .map(|h| h as u32);
            let error = last
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| Some("the canvas was still loading after 8 s; this is how far it got".to_string()));
            return Ok(Settled { height, error });
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `CapturePreview`, retried briefly: a page that has not painted at its new
/// size yet fails the call and succeeds a moment later (same as the browser).
async fn capture_png(webview: &Webview) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let shot = tokio::time::timeout(STEP_TIMEOUT, capture_webview_png(webview))
            .await
            .map_err(|_| format!("the canvas photograph did not come back in {} s", STEP_TIMEOUT.as_secs()))?;
        match shot {
            Ok(Some(png)) => return Ok(png),
            Ok(None) => return Err("canvas screenshots need Windows (WebView2)".to_string()),
            Err(err) if Instant::now() > deadline => return Err(format!("could not photograph the canvas: {err}")),
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::canvas_picture::{split_into_parts, MAX_PARTS};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::DynamicImage::new_rgb8(width, height);
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_short_canvas_is_one_part() {
        let (parts, needed) = split_into_parts(&png(900, 700)).unwrap();
        assert_eq!((parts.len(), needed), (1, 1));
    }

    #[test]
    fn a_tall_canvas_is_cut_into_readable_parts_top_to_bottom() {
        // 900 wide → parts of 1260; 3000 tall needs 3 (1260, 1260, 480).
        let (parts, needed) = split_into_parts(&png(900, 3000)).unwrap();
        assert_eq!((parts.len(), needed), (3, 3));
        let last = image::load_from_memory(&parts[2]).unwrap();
        assert_eq!((last.width(), last.height()), (900, 480));
    }

    #[test]
    fn a_very_tall_canvas_stops_at_the_part_limit_and_says_how_many_it_needed() {
        let (parts, needed) = split_into_parts(&png(400, 6000)).unwrap();
        assert_eq!(parts.len(), MAX_PARTS);
        assert_eq!(needed, 11);
    }

    #[test]
    fn the_capture_page_only_believes_its_own_frame() {
        let script = load_script("<p>x</p>", "#141414").unwrap();
        assert!(script.contains("event.source !== frame.contentWindow"));
        assert!(script.contains("'sandbox', 'allow-scripts'"));
        // The document travels as a JSON string, so a quote in it cannot end it.
        let tricky = load_script("a'); alert(1); ('", "#000").unwrap();
        assert!(tricky.contains(r#""a'); alert(1); ('""#));
    }
}
