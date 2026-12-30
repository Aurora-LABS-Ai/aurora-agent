//! One off-screen page: its latest picture, its input, and the DevTools
//! protocol spoken inside the process (no network port).
use super::events::PageEvent;
use super::shared::{Shared, AT_CURSOR};
pub use super::shared::Frame;
use super::handlers;
use super::task::{on_ui, on_ui_after};
use cef::*;
use serde_json::{json, Value};

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

/// How long a DevTools call may go unanswered. Above the longest the tools ask
/// a page to wait.
const UNANSWERED_MS: i64 = 65_000;

/// How long a capture waits for the page to be painted at its new size.
const REPAINT: std::time::Duration = std::time::Duration::from_secs(5); // theme-exempt: a wait on Chromium, not motion
const REPAINT_LOOK: i64 = 20;

/// A handle to one page. Cheap to clone; every call may come from any thread.
#[derive(Clone)]
pub struct Page {
    pub(super) shared: Arc<Shared>,
}

impl Page {
    /// `width` and `height` in layout pixels; `scale` is the screen's.
    pub fn open(
        url: &str,
        width: i32,
        height: i32,
        scale: f32,
        painted: async_channel::Sender<()>,
        events: async_channel::Sender<PageEvent>,
        first_calls: Vec<(String, String)>,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        *shared.size.lock().unwrap() = (width, height, scale);
        *shared.painted.lock().unwrap() = Some(painted);
        *shared.events.lock().unwrap() = Some(events);
        // What every page needs before it loads anything, then the caller's.
        let script = json!({ "source": super::NO_ASKS }).to_string();
        let mut calls = vec![
            ("Page.enable".to_owned(), "{}".to_owned()),
            ("Page.addScriptToEvaluateOnNewDocument".to_owned(), script),
            ("Target.setAutoAttach".to_owned(), super::frames::auto_attach().to_string()),
        ];
        calls.extend(first_calls);
        *shared.first_calls.lock().unwrap() = calls;
        // The browser starts blank and goes to the address once that setup is
        // confirmed, so the first page is covered like every later one.
        *shared.first_address.lock().unwrap() = (url != "about:blank").then(|| url.to_owned());
        let page = Self { shared: shared.clone() };
        let url = "about:blank".to_owned();
        on_ui(move || {
            let mut client = handlers::client(&shared);
            let window = WindowInfo::default().set_as_windowless(Default::default());
            let settings = BrowserSettings { windowless_frame_rate: 60, background_color: 0xFFFF_FFFF, ..Default::default() };
            browser_host_create_browser(
                Some(&window),
                Some(&mut client),
                Some(&CefString::from(url.as_str())),
                Some(&settings),
                None,
                None,
            );
        });
        page
    }

    fn with_browser(&self, job: impl FnOnce(Browser) + Send + 'static) {
        let shared = self.shared.clone();
        on_ui(move || {
            let browser = shared.browser.lock().unwrap().clone();
            if let Some(browser) = browser {
                job(browser);
            }
        });
    }

    fn with_host(&self, job: impl FnOnce(BrowserHost) + Send + 'static) {
        self.with_browser(|browser| {
            if let Some(host) = browser.host() {
                job(host);
            }
        });
    }

    fn with_frame(&self, job: impl FnOnce(cef::Frame) + Send + 'static) {
        self.with_browser(|browser| {
            if let Some(frame) = browser.focused_frame().or_else(|| browser.main_frame()) {
                job(frame);
            }
        });
    }

    /// The browser is there, and what was asked of it at the start is in force:
    /// a page sent somewhere before that would miss its console and network.
    pub fn ready(&self) -> bool {
        self.shared.prepared.load(Ordering::Acquire) && self.shared.browser.lock().unwrap().is_some()
    }

    /// Keep the page where it is: it can no longer go to an address, and opens
    /// one in a new window only when the person clicks.
    pub fn seal(&self) {
        self.shared.sealed.store(true, Ordering::Release);
    }

    pub fn paints(&self) -> u64 {
        self.shared.paints.load(Ordering::Relaxed)
    }

    /// Microseconds spent copying pictures out of Chromium so far.
    pub fn copy_micros(&self) -> u64 {
        self.shared.copying.load(Ordering::Relaxed)
    }

    /// The newest picture, moved out rather than copied a second time.
    pub fn take_frame(&self) -> Frame {
        std::mem::take(&mut *self.shared.frame.lock().unwrap())
    }

    /// Where the main frame is; empty before the first load.
    pub fn url(&self) -> String {
        self.shared.url.lock().unwrap().clone()
    }

    /// What the page asked the network for.
    pub fn requests(&self) -> Vec<super::traffic::Request> {
        self.shared.traffic.lock().unwrap().requests()
    }

    /// How long no request has been in flight.
    pub fn quiet_for(&self) -> Option<std::time::Duration> {
        self.shared.traffic.lock().unwrap().quiet_for()
    }

    /// What the page raised since the last look, each already answered.
    pub fn notices(&self) -> Vec<String> {
        self.shared.take_notices()
    }

    /// A window is showing this page to the person, who can be asked for a
    /// file or whether to save a download.
    pub fn attend(&self) {
        self.shared.attended.store(true, Ordering::Relaxed);
    }

    /// The pop-up addresses asked for since the last look.
    pub fn popups(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.popups.lock().unwrap())
    }

    /// Download `address` to `path`. Only the agent's own tool calls this,
    /// after its approval.
    pub fn download(&self, address: &str, path: PathBuf) {
        *self.shared.save_next.lock().unwrap() = Some(path);
        let address = address.to_owned();
        self.with_host(move |host| host.start_download(Some(&CefString::from(address.as_str()))));
    }

    /// Whether that download has ended, and whole.
    pub fn downloaded(&self, path: &std::path::Path) -> Option<bool> {
        self.shared.saved.lock().unwrap().iter().find(|(p, _)| p == path).map(|(_, complete)| *complete)
    }

    pub fn console(&self) -> Vec<String> {
        self.shared.console.lock().unwrap().clone()
    }

    pub fn size(&self) -> (i32, i32, f32) {
        *self.shared.size.lock().unwrap()
    }

    /// Remember the room the window has for the page, so that giving back a
    /// device or a size can put the page there at once.
    pub fn set_panel(&self, width: i32, height: i32, scale: f32) {
        *self.shared.panel.lock().unwrap() = Some((width, height, scale));
    }

    /// The room the window last gave the page, if it has been drawn.
    pub fn panel(&self) -> Option<(i32, i32, f32)> {
        *self.shared.panel.lock().unwrap()
    }

    pub fn resize(&self, width: i32, height: i32, scale: f32) {
        {
            let mut size = self.shared.size.lock().unwrap();
            if *size == (width, height, scale) {
                return;
            }
            *size = (width, height, scale);
        }
        self.with_host(|host| {
            host.notify_screen_info_changed();
            host.was_resized();
        });
    }

    pub fn navigate(&self, url: &str) {
        let url = url.to_owned();
        self.with_browser(move |browser| {
            if let Some(frame) = browser.main_frame() {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
        });
    }

    pub fn back(&self) {
        self.with_browser(|b| b.go_back());
    }

    pub fn forward(&self) {
        self.with_browser(|b| b.go_forward());
    }

    pub fn reload(&self, fresh: bool) {
        self.with_browser(move |b| if fresh { b.reload_ignore_cache() } else { b.reload() });
    }

    pub fn stop(&self) {
        self.with_browser(|b| b.stop_load());
    }

    /// `factor` 1.0 is 100 %. Chromium counts zoom in steps of ×1.2.
    pub fn zoom(&self, factor: f64) {
        self.with_host(move |host| host.set_zoom_level(factor.ln() / 1.2_f64.ln()));
    }

    /// Highlight `text` in the page and go to the next or previous match.
    pub fn find(&self, text: &str, forward: bool, again: bool) {
        let text = text.to_owned();
        self.with_host(move |host| {
            host.find(Some(&CefString::from(text.as_str())), i32::from(forward), 0, i32::from(again));
        });
    }

    pub fn stop_find(&self) {
        self.with_host(|host| host.stop_finding(1));
    }

    pub fn cut(&self) {
        self.with_frame(|f| f.cut());
    }

    pub fn copy(&self) {
        self.with_frame(|f| f.copy());
    }

    pub fn paste(&self) {
        self.with_frame(|f| f.paste());
    }

    pub fn select_all(&self) {
        self.with_frame(|f| f.select_all());
    }

    pub fn focus(&self, on: bool) {
        self.with_host(move |host| host.set_focus(i32::from(on)));
    }

    pub fn dragging(&self) -> bool {
        self.shared.dragging.load(Ordering::Acquire)
    }

    pub fn mouse_move(&self, x: i32, y: i32, modifiers: u32) {
        let shared = self.shared.clone();
        self.with_host(move |host| {
            let event = MouseEvent { x, y, modifiers };
            let drag = shared.drag.lock().unwrap().take();
            match drag {
                // The first move of a page's own drag enters it; later ones are over it.
                Some((mut data, allowed, from_x, from_y)) => {
                    if from_x != i32::MIN {
                        host.drag_target_drag_enter(Some(&mut data), Some(&event), allowed);
                    }
                    host.drag_target_drag_over(Some(&event), allowed);
                    *shared.drag.lock().unwrap() = Some((data, allowed, i32::MIN, from_y));
                }
                None => host.send_mouse_move_event(Some(&event), 0),
            }
        });
    }

    /// Finish a drag the page started, dropping at `x, y`.
    pub fn drop_drag(&self, x: i32, y: i32) {
        let shared = self.shared.clone();
        self.shared.dragging.store(false, Ordering::Release);
        self.with_host(move |host| {
            let Some((_, allowed, _, _)) = shared.drag.lock().unwrap().take() else { return; };
            host.drag_target_drop(Some(&MouseEvent { x, y, modifiers: 0 }));
            host.drag_source_ended_at(x, y, allowed);
            host.drag_source_system_drag_ended();
        });
    }

    pub fn mouse_button(&self, x: i32, y: i32, modifiers: u32, button: MouseButtonType, up: bool, clicks: i32) {
        self.with_host(move |host| {
            host.send_mouse_click_event(Some(&MouseEvent { x, y, modifiers }), button, i32::from(up), clicks);
        });
    }

    pub fn wheel(&self, x: i32, y: i32, dx: i32, dy: i32, modifiers: u32) {
        self.with_host(move |host| host.send_mouse_wheel_event(Some(&MouseEvent { x, y, modifiers }), dx, dy));
    }

    pub fn key(&self, event: KeyEvent) {
        self.with_host(move |host| host.send_key_event(Some(&event)));
    }

    /// Text that was typed or chosen in an input method.
    pub fn commit_text(&self, text: &str) {
        let text = text.to_owned();
        self.with_host(move |host| host.ime_commit_text(Some(&CefString::from(text.as_str())), Some(&AT_CURSOR), 0));
    }

    /// Text still being composed, underlined in the page.
    pub fn compose_text(&self, text: &str, caret: usize) {
        let text = text.to_owned();
        self.with_host(move |host| {
            let length = text.encode_utf16().count() as u32;
            let underline = CompositionUnderline {
                range: Range { from: 0, to: length },
                color: 0xFF00_0000,
                ..Default::default()
            };
            let selection = Range { from: caret as u32, to: caret as u32 };
            host.ime_set_composition(Some(&CefString::from(text.as_str())), Some(&[underline]), Some(&AT_CURSOR), Some(&selection));
        });
    }

    pub fn finish_composition(&self) {
        self.with_host(|host| host.ime_finish_composing_text(0));
    }

    /// Answer a [`PageEvent::FileDialog`]; an empty list is Cancel.
    pub fn answer_files(&self, id: u64, paths: Vec<PathBuf>) {
        let shared = self.shared.clone();
        on_ui(move || {
            let Some(callback) = shared.files.lock().unwrap().remove(&id) else { return; };
            if paths.is_empty() {
                callback.cancel();
                return;
            }
            let mut list = CefStringList::new();
            for path in &paths {
                list.append(&path.to_string_lossy());
            }
            callback.cont(Some(&mut list));
        });
    }

    /// Answer a [`PageEvent::Download`]; `None` refuses it.
    pub fn answer_download(&self, id: u64, save_to: Option<PathBuf>) {
        let shared = self.shared.clone();
        on_ui(move || {
            let Some(callback) = shared.downloads.lock().unwrap().remove(&id) else { return; };
            // Not continuing is how CEF refuses: the download never starts.
            if let Some(path) = save_to {
                callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
            }
        });
    }

    /// The frames from other sites on this page.
    pub fn frames(&self) -> Vec<super::frames::Frame> {
        self.shared.frames.lock().unwrap().clone()
    }

    /// Ask one of those frames something.
    pub async fn devtools_in(&self, session: &str, method: &str, params: Value) -> Result<Value, String> {
        let (reply, answer) = async_channel::bounded(1);
        let (session, name) = (session.to_owned(), method.to_owned());
        let method = method.to_owned();
        let shared = self.shared.clone();
        let late = reply.clone();
        on_ui(move || {
            let browser = shared.browser.lock().unwrap().clone();
            match browser.and_then(|b| b.host()) {
                Some(host) => {
                    shared.send_in(&host, &session, &method, &params, Some(reply));
                }
                None => {
                    let _ = reply.try_send(Err("the page is not open yet".into()));
                }
            }
        });
        // A frame can vanish mid-call and never answer.
        on_ui_after(UNANSWERED_MS, move || {
            let why = format!("{name} in a frame was not answered in {} s", UNANSWERED_MS / 1000);
            if late.try_send(Err(why.clone())).is_ok() && !late.is_closed() {
                unanswered(&why);
            }
        });
        answer.recv().await.map_err(|e| e.to_string())?
    }

    /// The id of the device the page is shown as, if any.
    pub fn device(&self) -> Option<String> {
        self.shared.device.lock().unwrap().clone()
    }

    pub fn set_device(&self, id: Option<&str>) {
        *self.shared.device.lock().unwrap() = id.map(str::to_owned);
    }

    /// Whether an emulated size is in force on the page.
    pub fn emulated(&self) -> bool {
        self.shared.density.lock().unwrap().is_some()
    }

    /// Draw the picture at the density an emulation call is about to report,
    /// so the two never disagree.
    fn follow_density(&self, method: &str, params: &Value) {
        let wanted = match method {
            "Emulation.setDeviceMetricsOverride" => {
                params["deviceScaleFactor"].as_f64().filter(|d| *d > 0.0).map(|d| d as f32)
            }
            "Emulation.clearDeviceMetricsOverride" => None,
            _ => return,
        };
        let before = std::mem::replace(&mut *self.shared.density.lock().unwrap(), wanted);
        if before != wanted {
            self.with_host(|host| {
                host.notify_screen_info_changed();
                host.was_resized();
            });
        }
    }

    /// Wait until what Chromium has painted is as large as the page now is.
    /// A capture taken before that showed the old picture repeated to fill the
    /// new size.
    async fn painted_at_its_size(&self) -> Result<(), String> {
        let deadline = std::time::Instant::now() + REPAINT;
        loop {
            let (width, height, _) = self.size();
            let scale = self.shared.scale();
            let wanted = |side: i32| (side as f32 * scale).round() as u32;
            let (painted_width, painted_height) = *self.shared.painted_size.lock().unwrap();
            // A pixel or two of rounding at a fractional scale is the same size.
            if painted_width.abs_diff(wanted(width)) <= 2 && painted_height.abs_diff(wanted(height)) <= 2 {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "the page has not been repainted at its new size ({} by {}) yet, so a capture would be wrong; try again",
                    wanted(width),
                    wanted(height)
                ));
            }
            let (ring, rang) = async_channel::bounded(1);
            on_ui_after(REPAINT_LOOK, move || {
                let _ = ring.try_send(());
            });
            rang.recv().await.map_err(|e| e.to_string())?;
        }
    }

    /// Ask the page something over the DevTools protocol, inside this process.
    pub async fn devtools(&self, method: &str, params: Value) -> Result<Value, String> {
        // Queued for Chromium's thread ahead of the call itself.
        self.follow_density(method, &params);
        if method == "Page.captureScreenshot" {
            self.painted_at_its_size().await?;
        }
        let (reply, answer) = async_channel::bounded(1);
        let method = method.to_owned();
        let method_name = method.clone();
        let params = params.to_string();
        let shared = self.shared.clone();
        // The call's number, once it has left for Chromium.
        let number = Arc::new(AtomicI32::new(0));
        let sent = number.clone();
        let (refused, late_reply) = (reply.clone(), reply.clone());
        on_ui(move || {
            let browser = shared.browser.lock().unwrap().clone();
            match browser.and_then(|b| b.host()) {
                Some(host) => sent.store(shared.send_call(&host, &method, &params, Some(reply)), Ordering::Release),
                // Never leave the caller waiting for a page that is not there.
                None => {
                    let _ = refused.try_send(Err("the page is not open yet".into()));
                }
            }
        });
        // A call Chromium never answers would hang the tool: after a minute it
        // fails instead, naming itself.
        let late = self.shared.clone();
        on_ui_after(UNANSWERED_MS, move || {
            let id = number.load(Ordering::Acquire);
            let step = if id == 0 { "still queued for Chromium's thread" } else { "Chromium has it" };
            let why = format!("{method_name} (call {id}, {step}) was not answered in {} s", UNANSWERED_MS / 1000);
            let waiting = if id == 0 { late_reply.try_send(Err(why.clone())).is_ok() } else { late.answer(id, Err(why.clone())) };
            // The caller has gone when the channel is closed or already used.
            if waiting && !late_reply.is_closed() {
                unanswered(&why);
            }
        });
        answer.recv().await.map_err(|e| e.to_string())?
    }

    /// The value of a JavaScript expression in the page.
    pub async fn evaluate(&self, expression: &str) -> Result<Value, String> {
        let answer = self
            .devtools("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }))
            .await?;
        if !answer["exceptionDetails"].is_null() {
            return Err(answer["exceptionDetails"]["text"].to_string());
        }
        Ok(answer["result"]["value"].clone())
    }

    /// A PNG of the page as it is now.
    pub async fn screenshot(&self) -> Result<Vec<u8>, String> {
        let answer = self.devtools("Page.captureScreenshot", json!({ "format": "png" })).await?;
        let data = answer["data"].as_str().ok_or("no picture in the answer")?;
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
    }

    pub fn close(&self) {
        self.with_host(|host| host.close_browser(1));
    }
}

/// Written down where it can be read later: the call that never came back.
pub(super) fn unanswered(why: &str) {
    use std::io::Write as _;
    let file = crate::engine::data_folder().join("unanswered.txt");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(file, "{why}");
    }
}
