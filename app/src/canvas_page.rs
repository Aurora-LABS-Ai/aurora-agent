//! A design in the Canvas: a page with its own look, drawn into the panel by the
//! engine the Browser tab uses, with nothing of a browser about it. No address,
//! no Back or Reload, no white before it is there, and no way out: it reaches no
//! network and follows no link by itself.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use aurora_browser::engine::{Page as Engine, PageEvent};
use aurora_browser::surface::Surface;
use aurora_canvas::Page as Design;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Task, Window,
};

use crate::{app_log, browser_tab};

/// Each open design holds a page of the engine; the ones looked at last stay.
const KEPT: usize = 4;
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(15); // theme-exempt: a wait on the engine, not motion
/// A design not drawn by then is shown as it is, so that a slow one can be seen.
pub(crate) const PATIENCE: Duration = Duration::from_secs(4); // theme-exempt: a wait on the engine, not motion

/// Every page open now: the program closes them before the engine stops.
static OPEN: Mutex<Vec<(u64, Engine)>> = Mutex::new(Vec::new());

fn open_pages() -> std::sync::MutexGuard<'static, Vec<(u64, Engine)>> {
    OPEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A page of the engine that holds one design and reaches nothing. It closes
/// when this is dropped, or with the program.
pub(crate) struct Sheet {
    number: u64,
    pub page: Engine,
}

impl Sheet {
    pub fn open(
        (width, height): (i32, i32),
        scale: f32,
        painted: async_channel::Sender<()>,
        events: async_channel::Sender<PageEvent>,
    ) -> Self {
        static NUMBERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let no_calls = serde_json::json!({ "source": NO_CALLS });
        let first = vec![("Page.addScriptToEvaluateOnNewDocument".to_owned(), no_calls.to_string())];
        let page = Engine::open("about:blank", width, height, scale, painted, events, first);
        page.seal();
        let number = NUMBERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        open_pages().push((number, page.clone()));
        Self { number, page }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        open_pages().retain(|(number, page)| {
            let mine = *number == self.number;
            if mine {
                page.close();
            }
            !mine
        });
    }
}

/// What puts a design into its blank page.
pub(crate) fn write_script(source: &str) -> String {
    // A string of JSON is a string of JavaScript.
    let words = serde_json::Value::String(document(source)).to_string();
    // The blank page was there before the script for new pages was.
    format!("{NO_CALLS}document.open();document.write({words});document.close();0")
}

/// Answers once the design is loaded and has been drawn twice.
pub(crate) const SETTLED: &str = "new Promise(function(r){var d=function(){requestAnimationFrame(function(){requestAnimationFrame(function(){r(1)})})};\
    document.readyState==='complete'?d():addEventListener('load',d)})";

/// Close what is left. Whether there was anything.
pub fn close_all() -> bool {
    let left = std::mem::take(&mut *open_pages());
    for (_, page) in &left {
        page.close();
    }
    !left.is_empty()
}

/// What a design runs under: no network at all, whatever it asks for. Pictures
/// and fonts are part of its own text.
const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
    img-src data: blob:; font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'; webrtc 'block'";

/// Calls between computers, which the engine opens beside the policy. Taken away
/// in the page and in every frame it makes.
const NO_CALLS: &str = "delete window.RTCPeerConnection;delete window.webkitRTCPeerConnection;";

/// A mock-up's links and forms lead nowhere: a place on the page is scrolled to,
/// a web address is handed to the window, the rest does nothing.
/// Scroll bars are the window's: thin, over the content (`bar.js`), no arrows.
const MANNERS: &str = concat!(
    "<style>",
    include_str!("canvas_kit/page.css"),
    "</style><script>",
    include_str!("canvas_kit/bar.js"),
    "</script><script>addEventListener('click',function(e){var a=e.target&&e.target.closest&&e.target.closest('a[href]');if(!a)return;\
var h=a.getAttribute('href')||'';e.preventDefault();\
if(h.length>1&&h[0]==='#'){var t=document.getElementById(decodeURIComponent(h.slice(1)));if(t)t.scrollIntoView({behavior:'smooth'})}\
else if(/^https?:/i.test(h)){window.open(h)}},true);\
addEventListener('submit',function(e){e.preventDefault()},true);</script>"
);

/// The ready-made pieces (`<k-hero>` and so on) a design may be written with.
const KIT: &str = concat!(
    "<style>",
    include_str!("canvas_kit/kit.css"),
    "</style><script>",
    include_str!("canvas_kit/kit.js"),
    "</script>"
);

/// The design's own page, with the policy before anything else in it.
fn document(source: &str) -> String {
    let kit = if source.contains("<k-") { KIT } else { "" };
    let head = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\"><meta charset=\"utf-8\">{MANNERS}{kit}"
    );
    let lower = source.to_ascii_lowercase();
    let after = |tag: &str| {
        let at = lower.find(tag)?;
        // `<header` is not `<head`.
        let next = lower.as_bytes().get(at + tag.len())?;
        matches!(next, b'>' | b' ' | b'\n' | b'\r' | b'\t')
            .then(|| lower[at..].find('>').map(|end| at + end + 1))?
    };
    match after("<head").or_else(|| after("<html")).or_else(|| after("<!doctype")) {
        Some(at) => format!("{}{head}{}", &source[..at], &source[at..]),
        None => format!("<!doctype html>{head}{source}"),
    }
}

struct CanvasPage {
    _sheet: Sheet,
    surface: Entity<Surface>,
    /// It has been drawn once; until then the panel's own colour covers it.
    there: bool,
    seen: Instant,
    _load: Task<()>,
    _events: Subscription,
}

impl CanvasPage {
    fn new(source: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (painted, paints) = async_channel::unbounded();
        let (events, happened) = async_channel::unbounded();
        let sheet = Sheet::open((1, 1), window.scale_factor(), painted, events);
        let page = sheet.page.clone();

        let surface = cx.new(|cx| {
            let mut surface =
                Surface::new(page.clone(), paints, happened, std::env::temp_dir(), window, cx);
            surface.plain = true;
            surface
        });
        let followed = cx.subscribe_in(&surface, window, |_, _, event, window, cx| {
            // Web addresses only: a design never names a file of the person's.
            if let PageEvent::NewWindow(address) = event {
                if address.starts_with("https://") || address.starts_with("http://") {
                    ui::open_link(address, window, cx);
                }
            }
        });
        let write = write_script(source);
        let load = cx.spawn(async move |this, cx| {
            let started = Instant::now();
            // The size comes with the first layout, so that the design is laid
            // out once and not first in a page one pixel wide.
            while started.elapsed() < PATIENCE && !(page.ready() && page.size().0 > 1) {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
            page.zoom(1.);
            let (ready, wide) = (page.ready(), page.size().0);
            let opened = started.elapsed().as_millis();
            // Counted before the design goes in: one that never moves again is
            // painted once, and that picture may come before the page has settled.
            let before = page.paints();
            if let Err(error) = page.evaluate(&write).await {
                app_log::warn(&format!("a canvas was not loaded: {error}"));
            }
            if let Err(error) = page.evaluate(SETTLED).await {
                app_log::warn(&format!("a canvas did not settle: {error}"));
            }
            let laid_out = started.elapsed().as_millis();
            while started.elapsed() < PATIENCE && page.paints() == before {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
            app_log::append(
                "INFO",
                &format!(
                    "a canvas was drawn in {} ms (open {opened}, ready {ready}, {wide} wide; laid out {laid_out}; pictures {before} to {})",
                    started.elapsed().as_millis(),
                    page.paints()
                ),
            );
            // Fails only once the page is gone.
            let _ = this.update(cx, |this, cx| {
                this.there = true;
                cx.notify();
            });
        });
        Self {
            _sheet: sheet,
            surface,
            there: false,
            seen: Instant::now(),
            _load: load,
            _events: followed,
        }
    }
}

impl Render for CanvasPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.seen = Instant::now();
        let cover = theme::get(cx).color.conversation;
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(self.surface.clone())
            .when(!self.there, |page| {
                page.child(div().absolute().inset_0().bg(cover))
            })
    }
}

/// The designs that are open, by chat, document and version.
#[derive(Default)]
struct Designs(HashMap<String, Entity<CanvasPage>>);

impl Global for Designs {}

/// Let the Canvas draw designs, in a program that has the engine.
pub fn offer(cx: &mut App) {
    if !browser_tab::offered() {
        return;
    }
    cx.set_global(Designs::default());
    aurora_lib::native::set_canvas_camera(std::sync::Arc::new(crate::canvas_camera::Camera));
    aurora_canvas::set_live_page(
        &[aurora_canvas::Kind::Html],
        |design: &Design, window, cx| {
            let key = format!("{}\n{}\n{}", design.chat, design.artifact, design.version);
            if let Some(page) = cx.global::<Designs>().0.get(&key) {
                return Some(page.clone().into_any_element());
            }
            let page = cx.new(|cx| CanvasPage::new(&design.source, window, cx));
            let mut old: Vec<(Instant, String)> = {
                let designs = &cx.global::<Designs>().0;
                designs.iter().map(|(key, page)| (page.read(cx).seen, key.clone())).collect()
            };
            old.sort();
            let extra = (old.len() + 1).saturating_sub(KEPT);
            let designs = &mut cx.global_mut::<Designs>().0;
            for (_, key) in old.into_iter().take(extra) {
                designs.remove(&key);
            }
            designs.insert(key, page.clone());
            Some(page.into_any_element())
        },
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_comes_before_anything_the_design_says() {
        for source in [
            "<!doctype html><html><head><title>x</title></head><body>hi</body></html>",
            "<html lang=\"en\"><body><header>hi</header></body></html>",
            "<!DOCTYPE html>\n<h1>hi</h1>",
            "<h1>hi</h1><script>fetch('https://x.y')</script>",
        ] {
            let page = document(source);
            let policy = page.find("Content-Security-Policy").expect("the policy");
            for later in ["<title", "<body", "<h1", "<script>fetch"] {
                if let Some(at) = page.find(later) {
                    assert!(policy < at, "{later} in {page}");
                }
            }
            assert!(page.to_lowercase().starts_with("<!doctype") || source.starts_with("<html"), "{page}");
            assert!(page.contains("hi"));
        }
        assert!(POLICY.starts_with("default-src 'none'") && !POLICY.contains("http"));
    }

    #[test]
    fn the_kit_comes_only_with_a_design_that_uses_it() {
        assert!(!document("<h1>hi</h1>").contains("customElements.define"));
        let page = document("<k-board><k-hero title=\"hi\"></k-hero></k-board>");
        assert!(page.contains("customElements.define") && page.contains("@layer kit"));
        // The kit would end its own block early.
        assert_eq!(include_str!("canvas_kit/kit.js").matches("</script").count(), 0);
        assert_eq!(include_str!("canvas_kit/kit.css").matches("</style").count(), 0);
    }

    /// The agent's guide (`engine/src/tools/canvas/native.md`) names every
    /// piece, look and picture there is, and none that is not.
    #[test]
    fn the_guide_and_the_kit_name_the_same_pieces() {
        let guide = include_str!("../../engine/src/tools/canvas/native.md");
        let (js, css) = (include_str!("canvas_kit/kit.js"), include_str!("canvas_kit/kit.css"));
        let build = &js[js.find("const BUILD = {").expect("the pieces")..];
        let pieces: std::collections::BTreeSet<&str> = build
            .split("\"k-")
            .skip(1)
            .filter_map(|rest| rest.split_once("\"(el)").map(|(name, _)| name))
            .filter(|name| name.chars().all(|c| c.is_ascii_lowercase()))
            .collect();
        assert!(pieces.len() > 20, "{pieces:?}");
        for piece in &pieces {
            assert!(guide.contains(&format!("<k-{piece}")), "the guide does not name k-{piece}");
        }
        for named in guide.split("<k-").skip(1) {
            let name: String = named.chars().take_while(char::is_ascii_lowercase).collect();
            assert!(pieces.contains(name.as_str()), "there is no k-{name}");
        }
        for look in css.split("k-board[look=").skip(1).filter_map(|rest| rest.split(']').next()) {
            assert!(guide.contains(&format!("`{look}`")), "the guide does not name the look {look}");
        }
        let scenes = &js[js.find("const SCENES = {").expect("the pictures")..js.find("const THINGS").expect("their end")];
        for line in scenes.lines().skip(1) {
            if let Some((name, _)) = line.trim().split_once(':').filter(|(n, _)| n.chars().all(|c| c.is_ascii_lowercase()) && !n.is_empty()) {
                assert!(guide.contains(&format!("`{name}`")), "the guide does not name the picture {name}");
            }
        }
    }
}
