//! The DevTools calls today's browser tools rely on that no other run makes
//! (`--protocol`), so ENGINE.md says "works" only for what was called.
use super::driver::{sleep, Driver};
use super::address;
use gpui_kit::AsyncApp;
use serde_json::{json, Value};
use std::path::Path;

async fn call(d: &mut Driver, name: &str, method: &str, params: Value) -> Value {
    let answer = d.page.devtools(method, params).await;
    d.check(name, answer.is_ok(), format!("{method}{}", answer.as_ref().err().map(|e| format!(": {e}")).unwrap_or_default()));
    answer.unwrap_or(Value::Null)
}

/// Width and height from a PNG's header.
fn png_size(answer: &Value) -> (u32, u32) {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(answer["data"].as_str().unwrap_or("")).unwrap_or_default();
    let number = |at: usize| bytes.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    (number(16), number(20))
}

pub async fn run(d: &mut Driver, data: &Path, cx: &mut AsyncApp) {
    call(d, "page events on", "Page.enable", json!({})).await;
    // The console capture is a script that runs before the page's own.
    call(d, "script before every page", "Page.addScriptToEvaluateOnNewDocument", json!({ "source": "window.__early = document.readyState" })).await;
    call(d, "navigate", "Page.navigate", json!({ "url": address(&data.join("long.html")) })).await;
    d.expect(cx, "script ran before the page", "window.__early === 'loading' && document.title === 'Long page'", "window.__early").await;
    sleep(cx, 500).await;

    let seen = call(d, "screenshot", "Page.captureScreenshot", json!({ "format": "png" })).await;
    let viewport = png_size(&seen);
    let height = d.value("document.documentElement.scrollHeight").await.as_f64().unwrap_or(0.).min(6000.);
    let width = d.value("innerWidth").await.as_f64().unwrap_or(0.);
    let full = call(d, "full page screenshot", "Page.captureScreenshot",
        json!({ "format": "png", "captureBeyondViewport": true, "clip": { "x": 0, "y": 0, "width": width, "height": height, "scale": 1 } })).await;
    let whole = png_size(&full);
    d.check("full page is taller than the view", whole.1 > viewport.1 * 2, format!("view {viewport:?}, full {whole:?}, page {width}x{height}"));

    for (name, value) in [("dark", "dark"), ("light", "light")] {
        call(d, &format!("{name} colour scheme"), "Emulation.setEmulatedMedia", json!({ "features": [{ "name": "prefers-color-scheme", "value": value }] })).await;
        d.expect(cx, &format!("page sees {name}"), &format!("matchMedia('(prefers-color-scheme: {value})').matches"), "1").await;
    }
    call(d, "media reset", "Emulation.setEmulatedMedia", json!({ "media": "", "features": [] })).await;
    call(d, "accessibility on", "Accessibility.enable", json!({})).await;
    let tree = call(d, "accessibility tree", "Accessibility.getFullAXTree", json!({})).await;
    let nodes = tree["nodes"].as_array().map_or(0, Vec::len);
    d.check("tree has nodes", nodes > 100, nodes);
}
