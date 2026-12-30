//! How a browser page is being VIEWED: as a device, at a zoom level, with its
//! window rounded to a device screen's corners.
//!
//! The dock's browser tools (device, zoom) set these per page, and three other
//! places read them back:
//!
//! - `BrowserManager::navigate` re-applies a chosen device instead of clearing
//!   the emulation, so a phone view survives typing a new address — the same
//!   as DevTools' device mode.
//! - The agent's click tools (`tools/browser/input_tools.rs`) convert page
//!   coordinates with [`input_scale`]. A device shown shrunk to fit the panel,
//!   or a zoomed page, is PAINTED at a different size than its CSS pixels, and
//!   `Input.dispatchMouseEvent` takes painted coordinates. Measured against
//!   Chromium: with a 0.5 fit-scale, a click at a button's CSS centre hit empty
//!   page; the same click at centre × 0.5 hit the button.
//! - `BrowserManager::set_bounds` re-clips the page window's corners whenever
//!   the page moves or resizes ([`apply_corners`]).
//!
//! Settings live in a process-wide map keyed by page label, like the agent's
//! own emulation record in `tools/browser/state.rs`.

use std::sync::LazyLock;

use dashmap::DashMap;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::Webview;

use crate::services::browser_devtools::call_devtools;
pub use crate::services::browser_pages::DeviceSpec;

#[derive(Debug, Clone)]
struct ViewSettings {
    device: Option<DeviceSpec>,
    zoom: f64,
    /// The shape the page window is cut to: rounded corners (bottom only under
    /// a status bar, all four on a full-screen phone) and the island / camera
    /// hole ([`ScreenShape`]).
    shape: ScreenShape,
    /// How far the AGENT's own viewport (`browser_set_viewport`) is shrunk to
    /// fit the panel; 1 = actual size. Set by the panel through
    /// [`fit_agent_frame`]; a device the user picked carries its own scale.
    frame_scale: f64,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self { device: None, zoom: 1.0, shape: ScreenShape::default(), frame_scale: 1.0 }
    }
}

static VIEWS: LazyLock<DashMap<String, ViewSettings>> = LazyLock::new(DashMap::new);

pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 5.0;

/// Painted pixels per CSS pixel for a page: the device's fit-scale times the
/// zoom. Pure, so the rule is testable without a webview.
pub fn input_scale_of(device_scale: Option<f64>, zoom: f64) -> f64 {
    let scale = device_scale.unwrap_or(1.0) * zoom;
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// What to multiply a page (CSS) coordinate by to aim a DevTools input event
/// at it. 1 for a page shown at actual size.
pub fn input_scale(label: &str) -> f64 {
    VIEWS
        .get(label)
        .map(|v| {
            let fit = v.device.as_ref().map(|d| d.scale).unwrap_or(v.frame_scale);
            input_scale_of(Some(fit), v.zoom)
        })
        .unwrap_or(1.0)
}

/// The fit scale of the agent's own viewport on `label` (1 when it is shown at
/// actual size, or no viewport is set).
pub fn frame_scale(label: &str) -> f64 {
    VIEWS.get(label).map(|v| v.frame_scale).unwrap_or(1.0)
}

/// Record that the agent's viewport is shown at actual size again: it was just
/// set or cleared, and the panel has not fitted it yet.
pub fn reset_frame_scale(label: &str) {
    if let Some(mut v) = VIEWS.get_mut(label) {
        v.frame_scale = 1.0;
    }
}

/// A fit scale the browser accepts: above 0, at most 1 (a viewport is only
/// ever SHRUNK to fit; one smaller than the panel is shown at actual size).
pub fn valid_frame_scale(scale: f64) -> Result<f64, String> {
    if scale.is_finite() && scale > 0.04 && scale <= 1.0 {
        Ok(scale)
    } else {
        Err(format!("fit scale {scale} is outside 0.05-1"))
    }
}

/// Shrink the agent's own `width`×`height` viewport to fit the panel, the way a
/// device frame is: the page keeps its CSS size and is PAINTED at `scale`.
///
/// Without it a viewport wider than the panel (the agent's "desktop size",
/// 1440×900 in a 1170px dock) was drawn at actual size in a panel-sized
/// window: the right side was cut off and the page looked broken. Recorded so
/// the agent's clicks are aimed at the painted position ([`input_scale`]).
pub async fn fit_agent_frame(
    webview: &Webview,
    label: &str,
    viewport: (f64, f64, f64, bool),
    scale: f64,
) -> Result<(), String> {
    let scale = valid_frame_scale(scale)?;
    let (width, height, device_scale_factor, mobile) = viewport;
    devtools(
        webview,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": width.round() as i64,
            "height": height.round() as i64,
            "deviceScaleFactor": device_scale_factor,
            "mobile": mobile,
            "scale": scale,
        }),
    )
    .await?;
    VIEWS.entry(label.to_string()).or_default().frame_scale = scale;
    Ok(())
}

/// The device a page is shown as, if any.
pub fn device(label: &str) -> Option<DeviceSpec> {
    VIEWS.get(label).and_then(|v| v.device.clone())
}

/// Forget a page's device without touching the browser — the agent's own
/// viewport tool has just replaced the emulation with its own.
///
/// The device's screen shape goes with it: the next move or resize
/// ([`apply_corners`]) must square the page again. Kept, a desktop-size page
/// the agent set after the user picked a phone stayed cut to the phone's
/// rounded corners with the island's hole near its top.
pub fn forget_device(label: &str) {
    if let Some(mut v) = VIEWS.get_mut(label) {
        v.device = None;
        v.shape = ScreenShape::default();
    }
}

/// The page is closed: drop everything recorded for it.
pub fn forget(label: &str) {
    VIEWS.remove(label);
}

async fn devtools(webview: &Webview, method: &str, params: Value) -> Result<Value, String> {
    call_devtools(webview, method, params)
        .await
        .map_err(|err| format!("{method}: {err}"))
}

async fn apply_device(webview: &Webview, d: &DeviceSpec) -> Result<(), String> {
    devtools(
        webview,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": d.width.round() as i64,
            "height": d.height.round() as i64,
            "deviceScaleFactor": d.device_scale_factor,
            "mobile": d.mobile,
            "scale": d.scale,
        }),
    )
    .await?;
    // Metrics alone change layout, not input: without touch the page keeps
    // taking the mouse branch of every feature test.
    devtools(
        webview,
        "Emulation.setTouchEmulationEnabled",
        json!({ "enabled": d.mobile, "maxTouchPoints": if d.mobile { 5 } else { 0 } }),
    )
    .await?;
    devtools(webview, "Emulation.setUserAgentOverride", json!({ "userAgent": d.user_agent })).await?;
    Ok(())
}

async fn clear_device_overrides(webview: &Webview) -> Result<(), String> {
    devtools(webview, "Emulation.clearDeviceMetricsOverride", Value::Null).await?;
    devtools(webview, "Emulation.setTouchEmulationEnabled", json!({ "enabled": false })).await?;
    // An empty override restores the browser's own identity (checked against
    // Chromium: the default UA and 0 touch points come back).
    devtools(webview, "Emulation.setUserAgentOverride", json!({ "userAgent": "" })).await?;
    Ok(())
}

/// Show a page as `device`, or at its natural size with `None`.
///
/// The record is only updated once the browser has accepted the change, so
/// the click conversion never describes an emulation that did not happen.
pub async fn set_device(webview: &Webview, label: &str, device: Option<DeviceSpec>) -> Result<(), String> {
    match &device {
        Some(d) => {
            d.validate()?;
            apply_device(webview, d).await?;
        }
        None => clear_device_overrides(webview).await?,
    }
    VIEWS.entry(label.to_string()).or_default().device = device;
    Ok(())
}

/// After `navigate`: put the chosen device back, since navigation clears
/// emulation. `false` when the page has no device, so the caller clears.
pub fn reapply_after_navigate(webview: &Webview, label: &str) -> bool {
    let Some(d) = device(label) else {
        return false;
    };
    let handle = webview.clone();
    let label = label.to_string();
    tauri::async_runtime::spawn(async move {
        if let Err(err) = apply_device(&handle, &d).await {
            eprintln!("[browser-view] could not re-apply the device on '{label}' after navigating: {err}");
        }
    });
    true
}

/// Zoom a page, the browser's own zoom (Ctrl+/Ctrl- in a browser).
pub fn set_zoom(webview: &Webview, label: &str, zoom: f64) -> Result<f64, String> {
    if !zoom.is_finite() {
        return Err("zoom must be a number".into());
    }
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    webview.set_zoom(zoom).map_err(|err| format!("set zoom failed: {err}"))?;
    VIEWS.entry(label.to_string()).or_default().zoom = zoom;
    Ok(zoom)
}

/// A hole in a phone's screen the page must not show through: the Dynamic
/// Island (wider than tall: a pill) or a punch-hole camera (square: a circle).
/// In the page window's logical pixels, from its top-left corner.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
pub struct Cutout {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The shape a page window is cut to, so it looks like a phone's screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScreenShape {
    /// Corner radius, logical px (0 = square).
    pub radius: f64,
    /// Round the TOP corners too. Off when a status bar sits above the page
    /// (its top edge meets the bar, not a corner); on for a full-screen phone.
    pub round_top: bool,
    /// The island / camera hole, cut out of the page.
    pub cutout: Option<Cutout>,
}

/// Record the whole screen shape for a page: a full-screen phone has all four
/// corners rounded and its island or camera cut out, so the page fills the
/// screen and the hole hides what is under it, as on the real device. Applied
/// by the next [`apply_corners`], which `set_bounds` runs on every move and
/// resize.
pub fn set_screen_shape(label: &str, shape: ScreenShape) {
    let radius = if shape.radius.is_finite() { shape.radius.clamp(0.0, 200.0) } else { 0.0 };
    let cutout = shape.cutout.filter(|c| {
        [c.x, c.y, c.width, c.height].iter().all(|v| v.is_finite()) && c.width > 0.0 && c.height > 0.0
    });
    VIEWS.entry(label.to_string()).or_default().shape = ScreenShape { radius, round_top: shape.round_top, cutout };
}

/// A rounded rectangle in physical pixels: `(left, top, right, bottom,
/// ellipse)`, the arguments of `CreateRoundRectRgn` (which excludes the right
/// and bottom edges, hence the +1 where the edge must be kept).
pub type RoundRect = (i32, i32, i32, i32, i32);

/// The region a `width`×`height` (logical) page window is cut to: the outer
/// shape, and the hole to subtract from it. `None` means "no clipping".
pub fn screen_region(
    width: f64,
    height: f64,
    shape: &ScreenShape,
    scale_factor: f64,
) -> Option<(RoundRect, Option<RoundRect>)> {
    let s = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
    let px = |v: f64| (v * s).round() as i32;
    let r = px(shape.radius).max(0);
    if r == 0 && shape.cutout.is_none() {
        return None;
    }
    let (w, h) = (px(width), px(height));
    // A square-topped shape starts ABOVE the window by one radius, so its
    // rounded top corners fall outside it.
    let top = if shape.round_top { 0 } else { -r };
    let outer = (0, top, w + 1, h + 1, r * 2);
    let hole = shape.cutout.map(|c| {
        let (l, t) = (px(c.x), px(c.y));
        let (cw, ch) = (px(c.width), px(c.height));
        // Ends fully round: a pill for the island, a circle for a camera.
        (l, t, l + cw, t + ch, cw.min(ch))
    });
    Some((outer, hole))
}

/// Clip a page's window to its recorded screen shape at `width`×`height`.
///
/// Only the page's OWN container window is ever clipped: wry hosts each child
/// webview in a `WRY_WEBVIEW` child window, and the controller's parent is that
/// window. The class is checked before clipping, so a change in how wry hosts
/// pages can never round off Aurora's main window instead.
pub fn apply_corners(webview: &Webview, label: &str, width: f64, height: f64) {
    let shape = VIEWS.get(label).map(|v| v.shape).unwrap_or_default();
    let scale = webview.window().scale_factor().unwrap_or(1.0);
    let region = screen_region(width, height, &shape, scale);
    #[cfg(windows)]
    windows_impl::apply(webview, label, region);
    #[cfg(not(windows))]
    let _ = (webview, region);
}

#[cfg(windows)]
mod windows_impl {
    use tauri::Webview;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{CombineRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;

    use super::RoundRect;

    fn is_page_container(hwnd: HWND) -> bool {
        let mut buf = [0u16; 64];
        // SAFETY: `buf` outlives the call and its length is passed in.
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "WRY_WEBVIEW"
    }

    pub(super) fn apply(webview: &Webview, label: &str, region: Option<(RoundRect, Option<RoundRect>)>) {
        let label = label.to_string();
        let dispatched = webview.with_webview(move |platform| {
            // SAFETY: runs on the webview's UI thread; the handles are used
            // only inside this closure.
            unsafe {
                let mut parent = windows::Win32::Foundation::HWND::default();
                if let Err(err) = platform.controller().ParentWindow(&mut parent) {
                    eprintln!("[browser-view] '{label}': no page window to round ({err})");
                    return;
                }
                let hwnd = parent.0 as HWND;
                if !is_page_container(hwnd) {
                    eprintln!("[browser-view] '{label}': page window is not a WRY_WEBVIEW container; not clipping");
                    return;
                }
                match region {
                    None => {
                        SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
                    }
                    Some(((l, t, r, b, e), hole)) => {
                        let rgn = CreateRoundRectRgn(l, t, r, b, e, e);
                        if rgn.is_null() {
                            eprintln!("[browser-view] '{label}': could not create the corner region");
                            return;
                        }
                        // The island / camera: cut out of the page, so the
                        // frame's black shape underneath shows through it.
                        if let Some((hl, ht, hr, hb, he)) = hole {
                            let cut = CreateRoundRectRgn(hl, ht, hr, hb, he, he);
                            if cut.is_null() {
                                eprintln!("[browser-view] '{label}': could not create the island region");
                            } else {
                                CombineRgn(rgn, rgn, cut, RGN_DIFF);
                                DeleteObject(cut);
                            }
                        }
                        // On success the system owns the region; on failure it is ours.
                        if SetWindowRgn(hwnd, rgn, 1) == 0 {
                            DeleteObject(rgn);
                            eprintln!("[browser-view] '{label}': could not clip the page window");
                        }
                    }
                }
            }
        });
        if let Err(err) = dispatched {
            eprintln!("[browser-view] could not reach the page window: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_at_actual_size_is_aimed_at_its_css_coordinates() {
        assert_eq!(input_scale_of(None, 1.0), 1.0);
    }

    #[test]
    fn a_shrunk_device_and_a_zoom_multiply() {
        assert!((input_scale_of(Some(0.5), 1.0) - 0.5).abs() < 1e-9);
        assert!((input_scale_of(Some(0.5), 1.5) - 0.75).abs() < 1e-9);
        assert!((input_scale_of(None, 1.25) - 1.25).abs() < 1e-9);
    }

    #[test]
    fn a_nonsense_scale_falls_back_to_actual_size() {
        assert_eq!(input_scale_of(Some(0.0), 1.0), 1.0);
        assert_eq!(input_scale_of(Some(f64::NAN), 1.0), 1.0);
    }

    #[test]
    fn under_a_status_bar_corners_round_only_the_bottom_and_scale_with_the_display() {
        // 200x400 logical at 150% with a 20px radius → 300x600 physical, r=30.
        let bottom = ScreenShape { radius: 20.0, round_top: false, cutout: None };
        assert_eq!(screen_region(200.0, 400.0, &bottom, 1.5), Some(((0, -30, 301, 601, 60), None)));
        assert_eq!(screen_region(200.0, 400.0, &ScreenShape::default(), 1.5), None);
    }

    #[test]
    fn a_full_screen_phone_rounds_all_four_corners_and_cuts_out_its_island() {
        // iPhone 18 Pro Max at half size: island 116.3 x 34.3 at 161.7, 13.3.
        let island = Cutout { x: 80.8, y: 6.7, width: 58.2, height: 17.2 };
        let shape = ScreenShape { radius: 29.0, round_top: true, cutout: Some(island) };
        let (outer, hole) = screen_region(220.0, 478.0, &shape, 2.0).unwrap();
        assert_eq!(outer, (0, 0, 441, 957, 116));
        // A pill: its ends are as round as it is tall.
        assert_eq!(hole, Some((162, 13, 278, 47, 34)));
    }

    #[test]
    fn a_square_cutout_is_a_circle() {
        let camera = Cutout { x: 90.0, y: 4.0, width: 10.0, height: 10.0 };
        let shape = ScreenShape { radius: 4.0, round_top: true, cutout: Some(camera) };
        let (_, hole) = screen_region(192.0, 416.0, &shape, 1.0).unwrap();
        assert_eq!(hole, Some((90, 4, 100, 14, 10)));
    }

    #[test]
    fn a_nonsense_cutout_is_dropped_not_cut() {
        let label = "browser-test-bad-cutout";
        set_screen_shape(
            label,
            ScreenShape {
                radius: 10.0,
                round_top: true,
                cutout: Some(Cutout { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }),
            },
        );
        assert_eq!(VIEWS.get(label).unwrap().shape.cutout, None);
        forget(label);
    }

    #[test]
    fn device_sizes_outside_the_browsers_range_are_refused() {
        let ok = DeviceSpec {
            width: 393.0,
            height: 782.0,
            device_scale_factor: 3.0,
            mobile: true,
            user_agent: "x".into(),
            scale: 0.45,
            id: "iphone".into(),
        };
        assert!(ok.validate().is_ok());
        assert!(DeviceSpec { width: 0.0, ..ok.clone() }.validate().is_err());
        assert!(DeviceSpec { scale: 0.0, ..ok.clone() }.validate().is_err());
        assert!(DeviceSpec { device_scale_factor: 9.0, ..ok }.validate().is_err());
    }

    #[test]
    fn the_input_scale_follows_the_recorded_device_and_zoom() {
        let label = "browser-test-input-scale";
        VIEWS.insert(
            label.into(),
            ViewSettings {
                device: Some(DeviceSpec {
                    width: 393.0,
                    height: 782.0,
                    device_scale_factor: 3.0,
                    mobile: true,
                    user_agent: "x".into(),
                    scale: 0.4,
                    id: String::new(),
                }),
                zoom: 1.0,
                shape: ScreenShape {
                    radius: 22.0,
                    round_top: true,
                    cutout: Some(Cutout { x: 120.0, y: 10.0, width: 90.0, height: 26.0 }),
                },
                frame_scale: 1.0,
            },
        );
        assert!((input_scale(label) - 0.4).abs() < 1e-9);
        forget_device(label);
        assert_eq!(input_scale(label), 1.0);
        // The phone's corners and island hole must not outlive the phone.
        assert_eq!(VIEWS.get(label).unwrap().shape, ScreenShape::default());
        forget(label);
        assert_eq!(input_scale("browser-never-seen"), 1.0);
    }

    #[test]
    fn the_agents_fitted_viewport_aims_clicks_at_its_painted_size() {
        let label = "browser-test-frame-fit";
        VIEWS.insert(label.into(), ViewSettings { frame_scale: 0.8125, ..ViewSettings::default() });
        assert!((input_scale(label) - 0.8125).abs() < 1e-9);
        assert!((frame_scale(label) - 0.8125).abs() < 1e-9);
        reset_frame_scale(label);
        assert_eq!(input_scale(label), 1.0);
        forget(label);
    }

    #[test]
    fn a_fit_scale_only_ever_shrinks() {
        assert_eq!(valid_frame_scale(0.8125), Ok(0.8125));
        assert_eq!(valid_frame_scale(1.0), Ok(1.0));
        assert!(valid_frame_scale(1.2).is_err());
        assert!(valid_frame_scale(0.0).is_err());
        assert!(valid_frame_scale(f64::NAN).is_err());
    }
}
