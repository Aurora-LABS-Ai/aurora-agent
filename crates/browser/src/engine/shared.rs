//! What Chromium's callbacks and the window both hold: the latest picture, the
//! replies being waited for, and what a page has asked.
use super::events::PageEvent;
use cef::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Mutex;

/// A picture Chromium painted: blue, green, red, alpha.
#[derive(Clone, Default)]
pub struct Frame {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// A list the page draws over itself (`<select>`), in layout pixels.
#[derive(Default)]
pub(super) struct Popup {
    shown: bool,
    x: i32,
    y: i32,
    pub(super) frame: Frame,
}

pub(super) type Reply = async_channel::Sender<Result<Value, String>>;

/// CEF's "no replacement range". Leaving it out means position 0, which loses
/// the text.
pub(super) const AT_CURSOR: Range = Range { from: u32::MAX, to: u32::MAX };

#[derive(Default)]
pub(super) struct Shared {
    pub(super) frame: Mutex<Frame>,
    /// The view alone, kept while a list is open so the list can be redrawn.
    pub(super) under: Mutex<Frame>,
    pub(super) popup: Mutex<Popup>,
    pub(super) paints: AtomicU64,
    /// Time spent copying Chromium's pictures, for measuring.
    pub(super) copying: AtomicU64,
    /// The page's size in layout pixels, and the screen's scale.
    pub(super) size: Mutex<(i32, i32, f32)>,
    /// The size of the picture Chromium last painted of the page.
    pub(super) painted_size: Mutex<(u32, u32)>,
    /// The pixel density the page is told it has, while something is emulated.
    /// The picture has to be drawn at this density too: at the screen's own,
    /// a capture came out as the page repeated to fill the larger size.
    pub(super) density: Mutex<Option<f32>>,
    /// The id of the device the page is shown as.
    pub(super) device: Mutex<Option<String>>,
    /// The size the page has when it is shown as nothing but itself.
    pub(super) panel: Mutex<Option<(i32, i32, f32)>>,
    pub(super) browser: Mutex<Option<Browser>>,
    pub(super) watch: Mutex<Option<Registration>>,
    pub(super) drag: Mutex<Option<(DragData, DragOperationsMask, i32, i32)>>,
    pub(super) dragging: AtomicBool,
    pub(super) pending: Mutex<HashMap<i32, Reply>>,
    pub(super) next: AtomicI32,
    pub(super) waiting: AtomicU64,
    pub(super) files: Mutex<HashMap<u64, FileDialogCallback>>,
    pub(super) downloads: Mutex<HashMap<u64, BeforeDownloadCallback>>,
    pub(super) console: Mutex<Vec<String>>,
    /// Rung when a new picture is there.
    pub(super) painted: Mutex<Option<async_channel::Sender<()>>>,
    pub(super) events: Mutex<Option<async_channel::Sender<PageEvent>>>,
    /// The address the main frame is at.
    pub(super) url: Mutex<String>,
    /// DevTools calls to make as soon as the browser exists.
    pub(super) first_calls: Mutex<Vec<(String, String)>>,
    /// The last of them, and whether Chromium has answered it.
    pub(super) setup_id: AtomicI32,
    /// The highest call answered so far. Some are answered while they are being
    /// sent, before their number is known to be the one waited for.
    pub(super) answered: AtomicI32,
    pub(super) prepared: AtomicBool,
    /// Frames from other sites, each with a DevTools session.
    pub(super) frames: Mutex<Vec<super::frames::Frame>>,
    /// Where the page goes once it is prepared.
    pub(super) first_address: Mutex<Option<String>>,
    pub(super) traffic: Mutex<super::traffic::Traffic>,
    /// Addresses the page tried to open in a new window.
    pub(super) popups: Mutex<Vec<String>>,
    /// Where the next download goes, when the agent asked for it.
    pub(super) save_next: Mutex<Option<std::path::PathBuf>>,
    pub(super) saved: Mutex<Vec<(std::path::PathBuf, bool)>>,
    /// What the page raised and how it was answered, for the agent.
    notices: Mutex<Vec<String>>,
    /// A person is looking at this page and can be asked.
    pub(super) attended: AtomicBool,
    /// The person is picking elements: only then is a pick taken.
    pub(super) inspecting: AtomicBool,
    /// It holds what it was given and may go nowhere ([`super::Page::seal`]).
    pub(super) sealed: AtomicBool,
}

impl Shared {
    /// Picture pixels for each of the page's own.
    pub(super) fn scale(&self) -> f32 {
        self.density.lock().unwrap().unwrap_or(self.size.lock().unwrap().2)
    }
}

/// Draw the open list into the view's picture.
fn overlay(under: &Frame, popup: &Popup, scale: f32, out: &mut Frame) {
    out.bytes.clear();
    out.bytes.extend_from_slice(&under.bytes);
    out.width = under.width;
    out.height = under.height;
    let (left, top) = ((popup.x as f32 * scale) as i64, (popup.y as f32 * scale) as i64);
    let row = popup.frame.width as i64;
    for y in 0..popup.frame.height as i64 {
        let to_y = top + y;
        if to_y < 0 || to_y >= out.height as i64 {
            continue;
        }
        let from_x = (-left).max(0);
        let to_x = left + from_x;
        let length = (row - from_x).min(out.width as i64 - to_x);
        if length <= 0 {
            continue;
        }
        let from = ((y * row + from_x) * 4) as usize;
        let to = ((to_y * out.width as i64 + to_x) * 4) as usize;
        let length = length as usize * 4;
        out.bytes[to..to + length].copy_from_slice(&popup.frame.bytes[from..from + length]);
    }
}

fn copy_into(frame: &mut Frame, bytes: &[u8], width: u32, height: u32) {
    frame.bytes.clear();
    frame.bytes.extend_from_slice(bytes);
    frame.width = width;
    frame.height = height;
}

impl Shared {
    pub(super) fn send(&self, event: PageEvent) {
        if let Some(events) = self.events.lock().unwrap().as_ref() {
            let _ = events.try_send(event);
        }
    }

    fn ring(&self) {
        self.paints.fetch_add(1, Ordering::Relaxed);
        if let Some(bell) = self.painted.lock().unwrap().as_ref() {
            // Full means the window has not drawn the last one yet.
            let _ = bell.try_send(());
        }
    }

    pub(super) fn view_painted(&self, bytes: &[u8], width: u32, height: u32) {
        let started = std::time::Instant::now();
        *self.painted_size.lock().unwrap() = (width, height);
        {
            let popup = self.popup.lock().unwrap();
            let mut frame = self.frame.lock().unwrap();
            if popup.shown {
                let mut under = self.under.lock().unwrap();
                copy_into(&mut under, bytes, width, height);
                overlay(&under, &popup, self.scale(), &mut frame);
            } else {
                copy_into(&mut frame, bytes, width, height);
            }
        }
        self.copying.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        self.ring();
    }

    pub(super) fn popup_painted(&self, bytes: &[u8], width: u32, height: u32) {
        {
            let mut popup = self.popup.lock().unwrap();
            copy_into(&mut popup.frame, bytes, width, height);
            let under = self.under.lock().unwrap();
            if !under.bytes.is_empty() {
                overlay(&under, &popup, self.scale(), &mut self.frame.lock().unwrap());
            }
        }
        self.ring();
    }

    pub(super) fn popup_shown(&self, shown: bool) {
        let mut popup = self.popup.lock().unwrap();
        popup.shown = shown;
        popup.frame = Frame::default();
        // The window has taken the picture the list goes over, so the painter
        // asks for the view again and `view_painted` keeps it here.
        self.under.lock().unwrap().bytes.clear();
    }

    pub(super) fn popup_placed(&self, x: i32, y: i32) {
        let mut popup = self.popup.lock().unwrap();
        popup.x = x;
        popup.y = y;
    }

    /// Send one DevTools method, and give its number. **UI thread only**: CEF
    /// wants each number larger than the one before it, so the number is taken
    /// here, in the order the calls leave. Taken by the caller's thread, two
    /// callers could send out of order; CEF then renumbered the late one
    /// without saying, its answer came back under a number nobody was waiting
    /// for, and the tool hung.
    pub(super) fn send_call(&self, host: &BrowserHost, method: &str, params: &str, reply: Option<Reply>) -> i32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(reply) = reply {
            self.pending.lock().unwrap().insert(id, reply);
        }
        let parsed = parse_json(Some(&CefString::from(params)), JsonParserOptions::default());
        let mut dictionary = parsed.and_then(|v| v.dictionary());
        let used = host.execute_dev_tools_method(id, Some(&CefString::from(method)), dictionary.as_mut());
        if used == 0 {
            self.answer(id, Err("the DevTools call was not accepted".into()));
        } else if used != id {
            // Should not happen any more. If it does, wait under CEF's number.
            super::page::unanswered(&format!("{method}: sent as call {id}, Chromium numbered it {used}"));
            let mut pending = self.pending.lock().unwrap();
            if let Some(reply) = pending.remove(&id) {
                pending.insert(used, reply);
            }
            self.next.fetch_max(used, Ordering::Relaxed);
            return used;
        }
        id
    }

    /// What was asked of the page at the start is in force: it may be used, and
    /// goes to its first address.
    pub(super) fn set_up(&self) {
        self.prepared.store(true, Ordering::Release);
        let frame = self.browser.lock().unwrap().as_ref().and_then(|b| b.main_frame());
        let Some(frame) = frame else { return };
        let address = self.first_address.lock().unwrap().take();
        if let Some(address) = address {
            frame.load_url(Some(&CefString::from(address.as_str())));
        }
    }

    /// `false` when nobody was waiting for this call any more.
    pub(super) fn answer(&self, id: i32, result: Result<Value, String>) -> bool {
        self.answered.fetch_max(id, Ordering::AcqRel);
        if id == self.setup_id.load(Ordering::Acquire) {
            self.set_up();
        }
        let waiting = self.pending.lock().unwrap().remove(&id);
        let was_waiting = waiting.is_some();
        if let Some(reply) = waiting {
            let _ = reply.try_send(result);
        }
        was_waiting
    }

    /// One thing the agent has to know about. A page that loops on a dialog
    /// fills this once, not for ever.
    pub(super) fn tell(&self, line: String) {
        let mut notices = self.notices.lock().unwrap();
        if notices.len() < 10 && !notices.contains(&line) {
            notices.push(line);
        }
    }

    pub(super) fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut *self.notices.lock().unwrap())
    }

    pub(super) fn log(&self, line: String) {
        let mut console = self.console.lock().unwrap();
        if console.len() >= 500 {
            console.remove(0);
        }
        console.push(line);
    }

    pub(super) fn keep_file_dialog(&self, callback: FileDialogCallback) -> u64 {
        let id = self.waiting.fetch_add(1, Ordering::Relaxed) + 1;
        self.files.lock().unwrap().insert(id, callback);
        id
    }

    pub(super) fn keep_download(&self, callback: BeforeDownloadCallback) -> u64 {
        let id = self.waiting.fetch_add(1, Ordering::Relaxed) + 1;
        self.downloads.lock().unwrap().insert(id, callback);
        id
    }
}

