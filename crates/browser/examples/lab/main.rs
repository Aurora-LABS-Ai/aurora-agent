//! The test program: a window with a page in it, and the runs that measure it.
//!
//! `aurora_browser_lab.exe` with one of:
//! `[--minutes N]` the hidden-window run; `--input` what a person does;
//! `--stay [--overlay] [--pages N] [--film] [--url U]` keep the window open.
//! `--light` for the light look.
mod agents;
mod cost;
mod driver;
mod headless;
mod hidden;
mod layers;
mod long;
mod looks;
mod people;
mod phone;
mod pick;
mod protocol;
mod raise;
mod signin;
mod sites;
mod speed;
mod tabbed;
mod win;

use aurora_browser::engine::{data_folder, Page, PageEvent};
use aurora_browser::surface::Surface;
use aurora_browser::{agent, engine, surface, tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const PAGES: [(&str, &str); 7] = [
    ("marker.html", include_str!("../../pages/marker.html")),
    ("act.html", include_str!("../../pages/act.html")),
    ("long.html", include_str!("../../pages/long.html")),
    ("bands.html", include_str!("../../pages/bands.html")),
    ("move.html", include_str!("../../pages/move.html")),
    ("counter.html", include_str!("../../pages/counter.html")),
    ("input.html", include_str!("../../pages/input.html")),
];

fn has(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn argument(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).cloned()
}

pub fn address(file: &Path) -> String {
    format!("file:///{}", file.to_string_lossy().replace('\\', "/"))
}

/// Write the test pages beside the program; the address of one of them.
fn pages(data: &Path, wanted: &str) -> Option<String> {
    for (name, text) in PAGES {
        if let Err(error) = std::fs::write(data.join(name), text) {
            eprintln!("browser: could not write a test page: {error}");
            return None;
        }
    }
    Some(address(&data.join(wanted)))
}

/// A page and the surface that shows it, with everything it says collected.
pub struct Shown {
    pub page: Page,
    pub surface: Entity<Surface>,
    pub events: Rc<RefCell<Vec<PageEvent>>>,
}

pub fn show(url: &str, downloads: PathBuf, window: &mut Window, cx: &mut App) -> Shown {
    let (bell, painted) = async_channel::bounded(1);
    let (tell, events) = async_channel::unbounded();
    let size = window.viewport_size();
    let page = Page::open(url, f32::from(size.width) as i32, f32::from(size.height) as i32, window.scale_factor(), bell, tell, Vec::new());
    let surface = cx.new(|cx| Surface::new(page.clone(), painted, events, downloads, window, cx));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let keep = seen.clone();
    cx.subscribe(&surface, move |_, event: &PageEvent, _| {
        let mut keep = keep.borrow_mut();
        if keep.len() >= 500 {
            keep.remove(0);
        }
        keep.push(event.clone());
    })
    .detach();
    Shown { page, surface, events: seen }
}

async fn finish(data: PathBuf, file: &str, text: String, page: Page, cx: &mut AsyncApp) {
    let _ = std::fs::write(data.join(file), text);
    page.close();
    cx.background_executor().timer(Duration::from_secs(1)).await; // theme-exempt: letting Chromium close
    let _ = cx.update(|cx| cx.quit());
}

/// Called by CEF's bootstrap executable, once in every process.
///
/// # Safety
/// The bootstrap passes this module's handle and its sandbox information.
#[no_mangle]
pub unsafe extern "C" fn RunWinMain(
    instance: aurora_browser::HINSTANCE,
    _command_line: *const u16,
    _show_command: i32,
    sandbox_info: *mut u8,
) -> i32 {
    engine::run(instance, sandbox_info, main)
}

fn main() {
    if headless::wanted() {
        headless::run();
        return;
    }
    // Everything else opens a window on the person's screen, so it has to be
    // asked for in so many words.
    if !has("--show") {
        let _ = std::fs::write(data_folder().join("refused.txt"), "this mode opens a window: add --show");
        return;
    }
    let data = data_folder();
    let wanted = if has("--input") { "input.html" } else if has("--speed") { "long.html" } else if has("--layers") { "input.html" } else if has("--tab") { "counter.html" } else { "counter.html" };
    let Some(test_url) = pages(&data, wanted) else { return; };
    let url = argument("--url").unwrap_or_else(|| if has("--tab") { "about:blank".into() } else { test_url });
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        crate::surface::init(cx);
        theme::init(cx, if has("--light") { theme::Appearance::Light } else { theme::Appearance::Dark });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let mut options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(theme::COLUMN_WIDTH, theme::WINDOW_MIN_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions { title: Some("Aurora browser lab".into()), ..Default::default() }),
            ..Default::default()
        };
        // GPUI draws a window that is not in front at 30 frames a second. Ours
        // never takes the keyboard, so the speed run lifts that cap to measure
        // what a window in front does.
        if has("--speed") && !has("--behind") {
            options.inactive_frame_interval = None;
        }
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let started = Instant::now();
            let shown = show(&url, data.join("downloads"), window, cx);
            let (page, surface, events) = (shown.page, shown.surface, shown.events);
            let handle = window.window_handle();
            let win = win::handle(window);
            let overlay = has("--overlay");
            let header = has("--layers");
            let tab = has("--tab").then(|| {
                // Made-up history and servers; the tab opens on its start page.
                let web = Rc::new(crate::tab::cef::Chromium { page: page.clone(), surface: surface.clone() });
                let skins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/devices");
                let long = address(&data.join("long.html"));
                cx.new(|cx| {
                    let mut tab = crate::tab::BrowserTab::new(web, skins, window, cx);
                    tab.history.push("https://example.com/docs");
                    tab.history.push(&long);
                    tab.servers.push(crate::tab::Server { name: "Vite (made up)".into(), url: "http://localhost:5173".into() });
                    tab
                })
            });
            let stage = cx.new(|_| looks::Stage { view: surface.clone(), overlay, header, tab: tab.clone() });
            if has("--stay") {
                let pages: usize = argument("--pages").and_then(|p| p.parse().ok()).unwrap_or(1);
                let (film, url, data, page) = (has("--film"), url.clone(), data.clone(), page.clone());
                cx.spawn(async move |cx| {
                    let _extra = looks::numbers(page.clone(), url, pages, &data, cx).await;
                    if let (true, Some(win)) = (film, win) {
                        looks::film(page, win, &data, cx).await;
                    }
                    // Kept open until the window is closed.
                    std::future::pending::<()>().await;
                })
                .detach();
            } else if has("--speed") {
                let other = show(&url, data.join("downloads"), window, cx);
                let stage = stage.clone();
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let mut hands = driver::Driver { window: handle, surface, page: page.clone(), events, log: String::new() };
                    driver::sleep(cx, 1500).await;
                    speed::run(&mut hands, stage, other, &data, win, cx).await;
                    finish(data, "result-speed.txt", hands.log, page, cx).await;
                })
                .detach();
            } else if let Some(tab) = tab {
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let mut hands = driver::Driver { window: handle, surface, page: page.clone(), events, log: String::new() };
                    tabbed::run(&mut hands, tab, &data, win, cx).await;
                    finish(data, "result-tab.txt", hands.log, page, cx).await;
                })
                .detach();
            } else if has("--layers") {
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let mut hands = driver::Driver { window: handle, surface, page: page.clone(), events, log: String::new() };
                    driver::sleep(cx, 1500).await;
                    layers::run(&mut hands, &data, cx).await;
                    finish(data, "result-layers.txt", hands.log, page, cx).await;
                })
                .detach();
            } else if has("--protocol") {
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let mut hands = driver::Driver { window: handle, surface, page: page.clone(), events, log: String::new() };
                    driver::sleep(cx, 1200).await;
                    protocol::run(&mut hands, &data, cx).await;
                    finish(data, "result-protocol.txt", hands.log, page, cx).await;
                })
                .detach();
            } else if has("--input") {
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let mut hands = driver::Driver { window: handle, surface, page: page.clone(), events, log: String::new() };
                    people::run(&mut hands, &data, cx).await;
                    let failures = hands.log.lines().filter(|line| line.starts_with("FAIL")).count();
                    let text = format!("{}failures: {failures}\n", hands.log);
                    finish(data, "result-input.txt", text, page, cx).await;
                })
                .detach();
            } else {
                let minutes: f64 = argument("--minutes").and_then(|m| m.parse().ok()).unwrap_or(0.);
                let (data, page, surface) = (data.clone(), page.clone(), surface.clone());
                cx.spawn(async move |cx| {
                    let text = match hidden::run(page.clone(), surface, win, minutes, started, &data, cx).await {
                        Ok(text) => text,
                        Err(error) => format!("THE RUN STOPPED: {error}"),
                    };
                    finish(data, "result.txt", text, page, cx).await;
                })
                .detach();
            }
            stage
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("browser: the window did not open: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}


