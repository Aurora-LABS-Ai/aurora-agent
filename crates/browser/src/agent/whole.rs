//! `browser_screenshot {"full_page": true}` here. The engine's own way asks
//! Chromium for what is below the view (`captureBeyondViewport`); a browser that
//! draws into memory has only the view, and gave its top again and again down
//! the picture (Alvan's agent, 2026-12-28). So the page is taken one view at a
//! time and joined. A taller view is no way out: `100vh` would grow with it.
use super::NativeBrowser;
use aurora_lib::native::{encode_for_vision, BrowserPages as _, BrowserResult};
use base64::Engine as _;
use image::{imageops, RgbaImage};
use serde_json::{json, Value};

/// How far down a page is taken, as today.
const MOST: f64 = 6_000.0;

/// Walk down the page so what appears on scroll has appeared, then measure it.
/// Bars that stay on screen would stand in every view: a sticky one goes back to
/// its place in the page, a fixed one is shown once, at the top or the bottom
/// (`AT`). One that covers the view is the page's ground and stays.
const OPEN: &str = r"(async () => {
  const page = document.scrollingElement || document.documentElement;
  const kept = { x: scrollX, y: scrollY, bars: [] };
  window.__auroraWhole = kept;
  const pause = (ms) => new Promise((done) => setTimeout(done, ms));
  const to = (y) => scrollTo({ top: y, left: 0, behavior: 'instant' });
  const step = Math.max(200, Math.floor(innerHeight * 0.8));
  for (let y = 0; y < Math.min(page.scrollHeight, MOST); y += step) { to(y); await pause(120); }
  to(0);
  await pause(700);
  for (const el of document.querySelectorAll('*')) {
    const how = getComputedStyle(el).position;
    if (how !== 'fixed' && how !== 'sticky') continue;
    const box = el.getBoundingClientRect();
    if (how === 'fixed' && box.width >= innerWidth * 0.9 && box.height >= innerHeight * 0.9) continue;
    kept.bars.push({ el, style: el.getAttribute('style'), fixed: how === 'fixed', low: box.top > innerHeight / 2 });
    if (how === 'sticky') {
      el.style.setProperty('position', 'relative', 'important');
      el.style.setProperty('inset', 'auto', 'important');
    }
  }
  return { width: innerWidth, view: innerHeight, height: Math.max(page.scrollHeight, innerHeight) };
})()";

/// Go to one view and say where the page really is once it is drawn.
const AT: &str = r"(async () => {
  for (const bar of (window.__auroraWhole || { bars: [] }).bars) {
    if (!bar.fixed) continue;
    if (bar.low ? LAST : FIRST) bar.el.style.removeProperty('visibility');
    else bar.el.style.setProperty('visibility', 'hidden', 'important');
  }
  scrollTo({ top: TOP, left: 0, behavior: 'instant' });
  const drawn = new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  await Promise.race([drawn, new Promise((done) => setTimeout(done, 300))]);
  await new Promise((done) => setTimeout(done, 80));
  return scrollY;
})()";

const DONE: &str = r"(() => {
  const kept = window.__auroraWhole;
  if (!kept) return;
  delete window.__auroraWhole;
  for (const { el, style } of kept.bars) style === null ? el.removeAttribute('style') : el.setAttribute('style', style);
  scrollTo({ top: kept.y, left: kept.x, behavior: 'instant' });
})()";

/// The views on one sheet, each at its own place, cut off at `height`. `scale`
/// is the capture's pixels per page pixel.
fn join(views: &[(f64, RgbaImage)], height: f64, scale: f64) -> Result<RgbaImage, String> {
    let wide = views.first().ok_or("no part of the page was captured")?.1.width();
    let mut sheet = RgbaImage::new(wide, (height * scale).round().max(1.0) as u32);
    for (top, view) in views {
        imageops::replace(&mut sheet, view, 0, (top * scale).round() as i64);
    }
    Ok(sheet)
}

struct Page {
    width: f64,
    view: f64,
    height: f64,
}

async fn views(browser: &NativeBrowser, label: &str, page: &Page) -> Result<Vec<(f64, RgbaImage)>, String> {
    let end = page.height.min(MOST);
    let count = (end / page.view).ceil().max(1.0) as usize;
    let mut taken = Vec::with_capacity(count);
    for n in 0..count {
        let go = AT
            .replace("TOP", &(n as f64 * page.view).to_string())
            .replace("FIRST", &(n == 0).to_string())
            .replace("LAST", &(n + 1 == count).to_string());
        // The last view stops where the page does, over the end of the one before.
        let top = browser.devtools_evaluate(label, &go, 5_000).await?.as_f64().unwrap_or(0.0);
        let answer = browser.call_devtools(label, "Page.captureScreenshot", json!({ "format": "png" })).await?;
        let data = answer.get("data").and_then(Value::as_str).ok_or("the browser returned no image data")?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| format!("the capture was not valid base64: {e}"))?;
        let view = image::load_from_memory(&png).map_err(|e| format!("the capture could not be read: {e}"))?;
        taken.push((top, view.into_rgba8()));
    }
    Ok(taken)
}

pub(super) async fn take(browser: &NativeBrowser, label: &str) -> Result<BrowserResult, String> {
    let open = OPEN.replace("MOST", &MOST.to_string());
    let measured = browser.devtools_evaluate(label, &open, 15_000).await;
    let captured = match &measured {
        Ok(size) => {
            let side = |name: &str| size.get(name).and_then(Value::as_f64).unwrap_or(0.0);
            let page = Page { width: side("width"), view: side("view"), height: side("height") };
            if page.width <= 0.0 || page.view <= 0.0 {
                Err("the page reported no size, so there is nothing to capture".to_string())
            } else {
                views(browser, label, &page).await.map(|views| (page, views))
            }
        }
        Err(why) => Err(format!("the page could not be prepared for a full-page capture: {why}")),
    };
    // Whatever happened, the page gets its bars and its place back.
    let restored = browser.devtools_evaluate(label, DONE, 5_000).await;
    let (page, views) = captured?;
    let end = page.height.min(MOST);
    let scale = f64::from(views.first().map_or(0, |(_, view)| view.width())) / page.width;
    let sheet = join(&views, end, scale)?;
    let mut png = Vec::new();
    sheet
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("the picture could not be written: {e}"))?;
    let (jpeg, width, height) = encode_for_vision(png);
    let mut note = String::from(
        "Taken one screen at a time and joined. Bars that stay on screen while the page scrolls are shown once. \
         For small text, scroll there (browser_scroll) and capture the viewport.",
    );
    if page.height > end {
        note.push_str(&format!(
            " The page is {}px tall; this capture stops at {end}px. Scroll and capture the viewport to see the rest.",
            page.height.round()
        ));
    }
    if let Err(why) = restored {
        note.push_str(&format!(" The page may not be back at its place: {why}."));
    }
    Ok(BrowserResult {
        ok: true,
        value: Some(json!({
            "base64": base64::engine::general_purpose::STANDARD.encode(&jpeg),
            "mediaType": "image/jpeg",
            "width": width,
            "height": height,
            "capturePath": "native-full-page",
            "pageHeight": page.height.round(),
            "note": note,
        })),
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_view_stands_at_its_own_place_and_the_last_over_the_one_before() {
        let view = |shade: u8| RgbaImage::from_pixel(4, 20, image::Rgba([shade, 0, 0, 255]));
        // A page 25 tall seen 10 at a time, two pixels each: the last view is at 15.
        let sheet = join(&[(0.0, view(1)), (10.0, view(2)), (15.0, view(3))], 25.0, 2.0).unwrap();
        assert_eq!(sheet.dimensions(), (4, 50));
        let at = |y: u32| sheet.get_pixel(0, y).0[0];
        assert_eq!([at(0), at(19), at(20), at(29), at(30), at(49)], [1, 1, 2, 2, 3, 3]);
        // Cut off where the capture stops, not at a whole view.
        assert_eq!(join(&[(0.0, view(1)), (10.0, view(2))], 13.0, 2.0).unwrap().height(), 26);
        assert!(join(&[], 10.0, 1.0).is_err());
    }
}
