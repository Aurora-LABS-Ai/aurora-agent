//! The device views on a screen scaled to 150% (`--agent --device`): the two
//! faults an agent reported on 2026-12-25, a screenshot that showed the page
//! four times with no frame, and a reset that reported the size from before it.
use super::agents::Run;
use super::address;
use crate::agent::NativeBrowser;
use aurora_lib::native::find_marker;
use base64::Engine as _;
use serde_json::json;
use std::path::Path;

/// The side panel the report was made in.
const PANEL: (i32, i32, f32) = (646, 1118, 1.5);

fn picture(answer: &str) -> Option<image::RgbImage> {
    let body = find_marker(answer, 0)?.body.trim().to_owned();
    let bytes = base64::engine::general_purpose::STANDARD.decode(body).ok()?;
    Some(image::load_from_memory(&bytes).ok()?.to_rgb8())
}

/// The box around every red pixel, as shares of the picture.
fn red_area(picture: &image::RgbImage) -> Option<(f32, f32, f32, f32)> {
    let (w, h) = picture.dimensions();
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for (x, y, p) in picture.enumerate_pixels() {
        if p.0[0] > 200 && p.0[1] < 60 && p.0[2] < 60 {
            let (l, t, r, b) = found.unwrap_or((x, y, x, y));
            found = Some((l.min(x), t.min(y), r.max(x), b.max(y)));
        }
    }
    let (l, t, r, b) = found?;
    Some((l as f32 / w as f32, t as f32 / h as f32, r as f32 / w as f32, b as f32 / h as f32))
}

fn shot(run: &mut Run, what: &str, answer: &str, size: (u32, u32)) {
    let Some(picture) = picture(answer) else {
        run.check(what, answer, &["a picture"], &[]);
        return;
    };
    // Kept beside the report, to be looked at.
    let name = what.split_whitespace().take(2).collect::<Vec<_>>().join("-").replace(':', "");
    if let Err(error) = picture.save(crate::engine::data_folder().join(format!("{name}.png"))) {
        eprintln!("browser: the picture was not kept: {error}");
    }
    let got = picture.dimensions();
    let red = red_area(&picture);
    // One square, in the top left quarter.
    let once = red.is_some_and(|(_, _, right, bottom)| right < 0.5 && bottom < 0.5);
    let near = got.0.abs_diff(size.0) <= 2 && got.1.abs_diff(size.1) <= 2;
    run.check(what, &format!("once {once}, size {near}: {got:?}, red {red:?}"), &["once true", "size true"], &[]);
}

/// The agent's own navigation keeps its size; an address the person types
/// drops it, on that page only.
async fn typed(run: &mut Run, browser: &NativeBrowser) {
    let (who, width) = ("p", "[innerWidth, innerHeight].join('x')");
    let _ = run.call(who, "browser_set_viewport", json!({ "width": 390, "height": 700 })).await;
    let _ = run.call(who, "browser_navigate", json!({ "reload": true })).await;
    let seen = run.call(who, "browser_evaluate", json!({ "expression": width })).await;
    run.check("the agent's reload keeps its size", &seen, &["390x700"], &["ERROR"]);
    // A second tab the person opened: typing there is not typing here.
    let _ = browser.page_of("user-1");
    browser.person_typed("user-1");
    let status = run.call(who, "browser_status", json!({})).await;
    run.check("another tab's address leaves the size", &status, &["EMULATED"], &["ERROR"]);
    browser.person_typed(who);
    let status = run.call(who, "browser_status", json!({})).await;
    run.check("a typed address ends the size's record", &status, &[], &["EMULATED", "ERROR"]);
    let mut seen = String::new();
    for _ in 0..40 {
        seen = run.call(who, "browser_evaluate", json!({ "expression": width })).await;
        if seen.contains("646x1118") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await; // theme-exempt: the test's own wait
    }
    run.check("and the page is the panel again", &seen, &["646x1118"], &["ERROR"]);
    browser.close("user-1");
}

pub(super) async fn steps(run: &mut Run, browser: &NativeBrowser, data: &Path) {
    let who = "p";
    browser.set_skins(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/devices"));
    let _ = run.call(who, "browser_navigate", json!({ "url": address(&data.join("marker.html")) })).await;
    let page = browser.page_of(who);
    // What the window's surface does while the tab is in front.
    page.set_panel(PANEL.0, PANEL.1, PANEL.2);
    page.resize(PANEL.0, PANEL.1, PANEL.2);

    // The tablet's frame is drawn, 564 by 782 units with its buttons.
    for (device, size) in [("iphone", (760, 1568)), ("android", (769, 1568)), ("tablet", (1131, 1568))] {
        let set = run.call(who, "browser_set_viewport", json!({ "device": device })).await;
        run.check(&format!("{device} is set"), &set, &["built-in"], &["ERROR"]);
        let answer = run.call(who, "browser_screenshot", json!({})).await;
        shot(run, &format!("{device}: one page inside its frame"), &answer, size);
        let element = run.call(who, "browser_screenshot", json!({ "selector": "#mark" })).await;
        run.check(&format!("{device}: one element"), &element, &["<aurora_image"], &["ERROR"]);
        let square = picture(&element).map(|p| (p.width(), p.height(), red_area(&p)));
        // The crop is the square itself, red from edge to edge.
        let whole = square.and_then(|(_, _, red)| red).is_some_and(|(l, t, r, b)| l < 0.05 && t < 0.05 && r > 0.95 && b > 0.95);
        run.check(&format!("{device}: the crop is the element"), &format!("{whole}: {square:?}"), &["true:"], &[]);
        let reset = run.call(who, "browser_set_viewport", json!({ "reset": true })).await;
        run.check(&format!("{device}: reset reports the panel's size"), &reset, &["now measures 646x1118"], &["ERROR"]);
        let status = run.call(who, "browser_evaluate", json!({ "expression": "[innerWidth, innerHeight, devicePixelRatio].join('x')" })).await;
        run.check(&format!("{device}: the page is the panel again"), &status, &["646x1118x1.5"], &["ERROR"]);
    }

    typed(run, browser).await;

    let _ = run.call(who, "browser_set_viewport", json!({ "width": 1440, "height": 900 })).await;
    let desk = run.call(who, "browser_screenshot", json!({})).await;
    shot(run, "a desktop size is one page", &desk, (1440, 900));
    let reset = run.call(who, "browser_set_viewport", json!({ "reset": true })).await;
    run.check("reset after a size reports the panel's", &reset, &["now measures 646x1118"], &["ERROR"]);
    browser.close(who);
}
