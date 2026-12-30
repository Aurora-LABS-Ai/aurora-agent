//! The test that decides: with the window out of sight, the agent opens a page,
//! clicks, types, waits for a change, scrolls and takes a screenshot, and the
//! picture must show the page as it is at that moment.
use super::win::Handle;
use crate::engine::Page;
use crate::surface::Surface;
use aurora_theme as theme;
use gpui_kit::{
    div, size, AppContext as _, AsyncApp, Context, Entity, IntoElement, Render, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

struct Cover;
impl Render for Cover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(theme::get(cx).color.rail)
    }
}

async fn sleep(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await; // theme-exempt: test pacing
}

/// Wait until `what` is true in the page, at most `ms`.
async fn until(page: &Page, cx: &mut AsyncApp, what: &str, ms: u64) -> Result<u128, String> {
    let start = Instant::now();
    loop {
        if page.evaluate(what).await.unwrap_or(Value::Null) == json!(true) {
            return Ok(start.elapsed().as_millis());
        }
        if start.elapsed().as_millis() as u64 > ms {
            return Err(format!("gave up waiting for {what}"));
        }
        sleep(cx, 25).await;
    }
}

/// The counter as the picture shows it, from the row of black and white squares.
fn read_bits(png: &[u8], scale: f32) -> Result<u64, String> {
    let picture = image::load_from_memory(png).map_err(|e| e.to_string())?.to_rgb8();
    let y = (5. * scale) as u32;
    let mut value = 0u64;
    for bit in 0..24 {
        let x = ((bit as f32 * 10. + 5.) * scale) as u32;
        let pixel = picture.get_pixel_checked(x, y).ok_or("the picture is too small")?;
        if pixel[0] < 128 {
            value |= 1 << bit;
        }
    }
    Ok(value)
}

async fn number(page: &Page, expression: &str) -> Result<f64, String> {
    page.evaluate(expression).await?.as_f64().ok_or_else(|| format!("{expression} is not a number"))
}

/// Middle of an element, in the page's layout pixels.
async fn middle(page: &Page, id: &str) -> Result<(f64, f64), String> {
    let code = format!("(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()");
    let at = page.evaluate(&code).await?;
    Ok((at[0].as_f64().ok_or("no x")?, at[1].as_f64().ok_or("no y")?))
}

/// Everything the agent does, once. `Err` is a fail.
async fn drive(page: &Page, cx: &mut AsyncApp, state: &str, url: &str, scale: f32, data: &Path, log: &mut String) -> Result<(), String> {
    let start = Instant::now();
    page.devtools("Page.navigate", json!({ "url": url })).await?;
    sleep(cx, 100).await;
    until(page, cx, "document.readyState === 'complete' && window.ticks >= 3", 10_000).await?;
    let loaded = start.elapsed().as_millis();

    let (x, y) = middle(page, "go").await?;
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        page.devtools("Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 })).await?;
    }
    let waited = until(page, cx, "document.getElementById('later').textContent === 'done 1'", 10_000).await?;

    let (fx, fy) = middle(page, "field").await?;
    for kind in ["mousePressed", "mouseReleased"] {
        page.devtools("Input.dispatchMouseEvent", json!({ "type": kind, "x": fx, "y": fy, "button": "left", "clickCount": 1 })).await?;
    }
    page.devtools("Input.insertText", json!({ "text": "hello ওয়ার্ল্ড" })).await?;
    for kind in ["keyDown", "keyUp"] {
        page.devtools("Input.dispatchKeyEvent", json!({ "type": kind, "key": "a", "text": if kind == "keyDown" { "a" } else { "" }, "windowsVirtualKeyCode": 65 })).await?;
    }
    until(page, cx, "document.getElementById('said').textContent === 'hello ওয়ার্ল্ডa'", 5_000).await?;

    page.devtools("Input.dispatchMouseEvent", json!({ "type": "mouseWheel", "x": 100, "y": 300, "deltaX": 0, "deltaY": 400 })).await?;
    until(page, cx, "window.scrollY > 100", 5_000).await?;
    page.evaluate("window.scrollTo(0, 0)").await?;
    until(page, cx, "window.scrollY === 0", 5_000).await?;
    sleep(cx, 300).await;

    let before = number(page, "window.ticks").await? as u64;
    let shot = Instant::now();
    let png = page.screenshot().await?;
    let shot_ms = shot.elapsed().as_millis();
    let after = number(page, "window.ticks").await? as u64;
    std::fs::write(data.join(format!("shot-{state}.png")), &png).map_err(|e| e.to_string())?;
    let seen = read_bits(&png, scale)?;
    let current = seen + 1 >= before && seen <= after;
    let _ = writeln!(
        log,
        "{} {state}: load {loaded} ms, click-to-change {waited} ms, screenshot {shot_ms} ms; page counter {before}..{after}, picture shows {seen}",
        if current { "PASS" } else { "FAIL" }
    );
    if current { Ok(()) } else { Err("the screenshot is out of date".into()) }
}

/// Ticks and painted frames over `ms`, to show nothing is slowed.
async fn pace(page: &Page, cx: &mut AsyncApp, state: &str, ms: u64, log: &mut String) -> Result<(), String> {
    page.evaluate("window.longest_gap = 0").await?;
    let (ticks, frames, paints, start) = (
        number(page, "window.ticks").await?,
        number(page, "window.frames_drawn").await?,
        page.paints(),
        Instant::now(),
    );
    sleep(cx, ms).await;
    let seconds = start.elapsed().as_secs_f64();
    let ticked = number(page, "window.ticks").await? - ticks;
    let drawn = number(page, "window.frames_drawn").await? - frames;
    let painted = page.paints() - paints;
    let gap = number(page, "window.longest_gap").await?;
    let rate = ticked / seconds;
    let _ = writeln!(
        log,
        "{} {state}: over {seconds:.0} s, {rate:.2} timer ticks/s (10 expected), longest gap {gap:.0} ms, {:.0} animation frames/s, {:.0} painted frames/s",
        if rate > 9.5 && gap < 400. { "PASS" } else { "FAIL" },
        drawn / seconds,
        painted as f64 / seconds
    );
    Ok(())
}

pub(super) async fn run(
    page: Page,
    view: Entity<Surface>,
    window: Option<Handle>,
    minutes: f64,
    started: Instant,
    data: &Path,
    cx: &mut AsyncApp,
) -> Result<String, String> {
    let window = window.ok_or("no window handle")?;
    let mut log = String::new();
    while !page.ready() {
        sleep(cx, 20).await;
        if started.elapsed() > Duration::from_secs(30) { // theme-exempt: test timeout
            return Err("Chromium made no page within 30 s".into());
        }
    }
    page.devtools("Page.enable", json!({})).await?;
    page.devtools("Runtime.enable", json!({})).await?;
    until(&page, cx, "document.readyState === 'complete'", 15_000).await?;
    let _ = writeln!(log, "first page ready {} ms after the window was made", started.elapsed().as_millis());
    let url = page.evaluate("location.href").await?.as_str().unwrap_or_default().to_owned();
    let scale = number(&page, "window.devicePixelRatio").await? as f32;
    let version = page.evaluate("navigator.userAgent").await?;
    let _ = writeln!(log, "scale {scale}; {}", version.as_str().unwrap_or_default());

    // A failed step is a FAIL line; the count at the end reads them.
    let check = |result: Result<(), String>, log: &mut String, state: &str| {
        if let Err(error) = result {
            let _ = writeln!(log, "FAIL {state}: {error}");
        }
    };
    check(drive(&page, cx, "visible", &url, scale, data, &mut log).await, &mut log, "visible");
    check(pace(&page, cx, "visible", 5_000, &mut log).await, &mut log, "visible");

    // Not the selected tab: the window no longer draws the page.
    let _ = view.update(cx, |v, cx| { v.shown = false; cx.notify(); });
    check(drive(&page, cx, "tab-not-selected", &url, scale, data, &mut log).await, &mut log, "tab-not-selected");
    check(pace(&page, cx, "tab-not-selected", 5_000, &mut log).await, &mut log, "tab-not-selected");
    let _ = view.update(cx, |v, cx| { v.shown = true; cx.notify(); });

    // Covered: a second window of ours, same place and size, on top.
    let cover = cx.update(|cx| {
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(theme::COLUMN_WIDTH, theme::WINDOW_MIN_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions { title: Some("Cover".into()), ..Default::default() }),
            ..Default::default()
        };
        cx.open_window(options, |_, cx| cx.new(|_| Cover))
    });
    let cover = cover.await.map_err(|e| format!("{e:#}"))?;
    sleep(cx, 500).await;
    if let Ok(Some(handle)) = cover.update(cx, |_, w, _| super::win::handle(w)) {
        window.go_under(handle);
    }
    sleep(cx, 500).await;
    check(drive(&page, cx, "covered", &url, scale, data, &mut log).await, &mut log, "covered");
    check(pace(&page, cx, "covered", 5_000, &mut log).await, &mut log, "covered");
    let _ = cover.update(cx, |_, w, _| w.remove_window());

    window.minimize();
    sleep(cx, 1_500).await;
    let _ = writeln!(log, "window minimized: {}", window.minimized());
    check(drive(&page, cx, "minimized-at-once", &url, scale, data, &mut log).await, &mut log, "minimized-at-once");
    let wait = (minutes * 60_000.) as u64;
    if wait > 0 {
        check(pace(&page, cx, &format!("minimized-{minutes}min"), wait, &mut log).await, &mut log, "minimized wait");
        let _ = writeln!(log, "window still minimized: {}", window.minimized());
        // Without loading the page again: the screenshot of the old page first.
        let before = number(&page, "window.ticks").await? as u64;
        let png = page.screenshot().await?;
        let after = number(&page, "window.ticks").await? as u64;
        std::fs::write(data.join("shot-after-wait.png"), &png).map_err(|e| e.to_string())?;
        let seen = read_bits(&png, scale)?;
        let current = seen + 1 >= before && seen <= after;
        let _ = writeln!(log, "{} same page after the wait: counter {before}..{after}, picture shows {seen}",
            if current { "PASS" } else { "FAIL" });
        check(drive(&page, cx, "minimized-after-wait", &url, scale, data, &mut log).await, &mut log, "minimized-after-wait");
    }
    window.restore();
    sleep(cx, 1_000).await;
    check(drive(&page, cx, "restored", &url, scale, data, &mut log).await, &mut log, "restored");
    let _ = writeln!(log, "page size {:?}; console lines {:?}", page.size(), page.console());
    let tree = page.devtools("Accessibility.getFullAXTree", json!({})).await?;
    let _ = writeln!(log, "accessibility tree: {} nodes", tree["nodes"].as_array().map_or(0, Vec::len));
    page.devtools("Emulation.setDeviceMetricsOverride", json!({ "width": 390, "height": 844, "deviceScaleFactor": 2, "mobile": false })).await?;
    let narrow = number(&page, "window.innerWidth").await?;
    page.devtools("Emulation.clearDeviceMetricsOverride", json!({})).await?;
    let _ = writeln!(log, "viewport emulation: window.innerWidth {narrow} (390 asked)");
    let failures = log.lines().filter(|line| line.starts_with("FAIL")).count();
    let _ = writeln!(log, "failures: {failures}");
    Ok(log)
}
