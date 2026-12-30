//! "Inspect element" on a real page (`--agent --pick`): today's page scripts,
//! a click through Chromium's own input, and what comes back.
use super::agents::Run;
use super::address;
use crate::agent::NativeBrowser;
use crate::engine::{Page, PageEvent};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// Long enough for a click to come back through the page and the binding.
const HEARD: Duration = Duration::from_millis(500); // theme-exempt: the test's own wait

async fn mouse(page: &Page, kind: &str) {
    let at = json!({ "type": kind, "x": 60, "y": 60, "button": "left", "clickCount": 1 });
    if let Err(error) = page.devtools("Input.dispatchMouseEvent", at).await {
        eprintln!("browser: {error}");
    }
}

async fn click(page: &Page) {
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        mouse(page, kind).await;
    }
    tokio::time::sleep(HEARD).await;
}

fn said(events: &async_channel::Receiver<PageEvent>) -> (Vec<Value>, usize) {
    let (mut picks, mut ended) = (Vec::new(), 0);
    while let Ok(event) = events.try_recv() {
        match event {
            PageEvent::Picked(element) => picks.push(element),
            PageEvent::InspectEnded => ended += 1,
            _ => {}
        }
    }
    (picks, ended)
}

pub(super) async fn steps(run: &mut Run, browser: &NativeBrowser, data: &Path) {
    let who = "i";
    let _ = run.call(who, "browser_navigate", json!({ "url": address(&data.join("marker.html")) })).await;
    let page = browser.page_of(who);
    let Some(feeds) = browser.take_feeds(who) else {
        run.check("pick: the page's events", "taken already", &["never"], &[]);
        return;
    };
    let count = "window.__n = window.__n || 0; if (!window.__c) { window.__c = 1; addEventListener('click', () => window.__n++); }";
    let _ = page.evaluate(count).await;
    said(&feeds.events);

    let on = page.inspect(true, "#2f90eb", "#ffffff").await;
    run.check("inspect turns on", &format!("{on:?}"), &["Ok"], &[]);
    click(&page).await;
    click(&page).await;
    let (picks, _) = said(&feeds.events);
    let first = picks.first().cloned().unwrap_or_default().to_string();
    run.check("a click picks, and picking stays on", &format!("{} picks", picks.len()), &["2 picks"], &[]);
    run.check("what the pick carries", &first, &["\"selector\":\"div#mark\"", "\"tagName\":\"div\"", "boundingRect", "styles", "siblings", "marker.html"], &[]);
    let reached = page.evaluate("window.__n").await;
    run.check("the page was not clicked", &format!("{reached:?}"), &["Number(0)"], &[]);

    let escape = json!({ "type": "keyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27 });
    let _ = page.devtools("Input.dispatchKeyEvent", escape).await;
    tokio::time::sleep(HEARD).await;
    let (_, ended) = said(&feeds.events);
    run.check("Escape on the page asks for it to end", &format!("{ended} ends"), &["1 ends"], &[]);
    let off = page.inspect(false, "#2f90eb", "#ffffff").await;
    let outline = page.evaluate("document.querySelectorAll('[data-aurora-inspector]').length").await;
    run.check("off takes the outline away", &format!("{off:?} {outline:?}"), &["Ok", "Number(0)"], &[]);
    click(&page).await;
    let (picks, _) = said(&feeds.events);
    let reached = page.evaluate("window.__n").await;
    run.check("and a click is the page's again", &format!("{} picks {reached:?}", picks.len()), &["0 picks", "Number(1)"], &[]);
    // A page calling the binding by itself is not listened to.
    let _ = page.evaluate("window.auroraPicked(JSON.stringify({cmd:'aurora_record_picked_element',args:{payload:{selector:'x'}}}))").await;
    tokio::time::sleep(HEARD).await;
    run.check("a page cannot pick for the person", &format!("{} picks", said(&feeds.events).0.len()), &["0 picks"], &[]);
    browser.close(who);
}
