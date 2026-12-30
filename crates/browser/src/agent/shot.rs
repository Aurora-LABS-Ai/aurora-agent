//! `browser_screenshot` here: the view, the view inside its device, or one
//! element cut out of it. The result has the engine's own shape.
use super::{frame, NativeBrowser};
use crate::tab::devices::Device;
use crate::tab::tablet;
use aurora_lib::native::{encode_for_vision, BrowserPages as _, BrowserResult};
use base64::Engine as _;
use serde_json::{json, Value};

/// Cut a box of the viewport, in the page's pixels, out of a capture of it.
fn crop(png: &[u8], element: [f64; 4], viewport: (f64, f64)) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory(png).map_err(|e| format!("the capture could not be read: {e}"))?;
    let [left, top, width, height] = element;
    let (wide, high) = (f64::from(picture.width()), f64::from(picture.height()));
    if viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return Err("the page reported a zero-size viewport".into());
    }
    // The capture's pixels per page pixel, from the two things in hand.
    let (sx, sy) = (wide / viewport.0, high / viewport.1);
    let (x, y) = (left.max(0.0), top.max(0.0));
    let (right, bottom) = ((left + width).min(viewport.0), (top + height).min(viewport.1));
    if right - x < 1.0 || bottom - y < 1.0 {
        return Err("the element is entirely outside the viewport, so a crop would be empty. Scroll it \
                    into view (browser_scroll with its selector) and capture again."
            .into());
    }
    let x_at = (x * sx).floor().clamp(0.0, wide - 1.0) as u32;
    let y_at = (y * sy).floor().clamp(0.0, high - 1.0) as u32;
    let w = (((right - x) * sx).ceil() as u32).clamp(1, picture.width() - x_at);
    let h = (((bottom - y) * sy).ceil() as u32).clamp(1, picture.height() - y_at);
    let mut out = Vec::new();
    picture
        .crop_imm(x_at, y_at, w, h)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

pub(super) async fn take(browser: &NativeBrowser, label: &str, selector: Option<&str>) -> Result<BrowserResult, String> {
    // What follows a `<` is the engine's description of an element, not CSS.
    let selector = selector.map(|s| s.split('<').next().unwrap_or("").trim()).filter(|s| !s.is_empty());
    let element = match selector {
        Some(selector) => Some(browser.element_viewport_rect(label, selector).await?),
        None => None,
    };
    let answer = browser.call_devtools(label, "Page.captureScreenshot", json!({ "format": "png" })).await?;
    let data = answer.get("data").and_then(Value::as_str).ok_or("the browser returned no image data")?;
    let base64 = base64::engine::general_purpose::STANDARD;
    let mut png = base64.decode(data).map_err(|e| format!("the capture was not valid base64: {e}"))?;
    let mut note = None;
    let path = match element {
        Some(r) => {
            png = crop(&png, [r.x, r.y, r.width, r.height], (r.viewport_width, r.viewport_height))?;
            "native-crop"
        }
        None => {
            if let Some(device) = browser.shown_as() {
                match browser.framed(device, png.clone()).await {
                    Ok(framed) => png = framed,
                    Err(why) => note = Some(format!("The page is shown without the {} frame: {why}", device.label)),
                }
            }
            "native"
        }
    };
    let (jpeg, width, height) = encode_for_vision(png);
    let mut value = json!({
        "base64": base64.encode(&jpeg),
        "mediaType": "image/jpeg",
        "width": width,
        "height": height,
        "capturePath": path,
    });
    if let Some(note) = note {
        value["note"] = json!(note);
    }
    Ok(BrowserResult { ok: true, value: Some(value), error: None })
}

impl NativeBrowser {
    /// The device the caller's page is shown as.
    fn shown_as(&self) -> Option<&'static Device> {
        self.existing().and_then(|page| page.device()).and_then(|id| Device::by_id(&id))
    }

    async fn framed(&self, device: &Device, capture: Vec<u8>) -> Result<Vec<u8>, String> {
        // A device with a status bar is drawn here, in the page's colour.
        if device.status > 0. {
            let page = self.existing().ok_or("the browser is not open")?;
            let bar = page.status_color().await?;
            return frame::drawn(device, capture, bar, &tablet::clock());
        }
        match self.skins() {
            Some(skins) => frame::framed(device, &skins, capture),
            None => Err("the window gave no device pictures".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_is_cut_out_at_the_captures_own_scale() {
        let mut picture = image::RgbaImage::from_pixel(300, 600, image::Rgba([255, 255, 255, 255]));
        picture.put_pixel(30, 60, image::Rgba([255, 0, 0, 255]));
        let mut png = Vec::new();
        picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        // A page 100 wide captured 300 wide: an element at 10,20 starts at 30,60.
        let cut = image::load_from_memory(&crop(&png, [10.0, 20.0, 5.0, 4.0], (100.0, 200.0)).unwrap()).unwrap().to_rgba8();
        assert_eq!(cut.dimensions(), (15, 12));
        assert_eq!(cut.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert!(crop(&png, [200.0, 0.0, 5.0, 5.0], (100.0, 200.0)).is_err());
    }
}
