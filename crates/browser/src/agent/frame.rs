//! The picture `browser_screenshot` gives for a page shown as a device: the
//! device's frame, the page on its screen, its island or camera over it.
use crate::tab::devices::Device;
use crate::tab::tablet;
use image::{imageops, DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::path::Path;

/// Behind the device, where its frame is see-through.
const STAGE: Rgba<u8> = Rgba([24, 24, 24, 255]); // theme-exempt: inside a picture for the model, not on screen

fn read(file: &Path) -> Result<RgbaImage, String> {
    image::open(file).map(|i| i.to_rgba8()).map_err(|e| format!("{}: {e}", file.display()))
}

fn png(picture: RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(picture)
        .write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Put `page` on the screen of the frame picture, and `mask` over it. The
/// frame's own pixels give the size: `device.frame` units are `frame.width()`.
pub fn compose(device: &Device, frame: &RgbaImage, mask: &RgbaImage, page: &RgbaImage) -> RgbaImage {
    let per_unit = frame.width() as f32 / device.frame.0;
    let at = |v: f32| (v * per_unit).round() as u32;
    let (x, y) = (at(device.screen.x), at(device.screen.y));
    let (width, height) = (at(device.screen.width).max(1), at(device.screen.height).max(1));
    let fit = |picture: &RgbaImage| {
        if picture.dimensions() == (width, height) {
            picture.clone()
        } else {
            imageops::resize(picture, width, height, imageops::FilterType::Triangle)
        }
    };
    let mut out = RgbaImage::from_pixel(frame.width(), frame.height(), STAGE);
    imageops::overlay(&mut out, frame, 0, 0);
    imageops::overlay(&mut out, &fit(page), x.into(), y.into());
    imageops::overlay(&mut out, &fit(mask), x.into(), y.into());
    out
}

fn decoded(capture: &[u8]) -> Result<RgbaImage, String> {
    Ok(image::load_from_memory(capture).map_err(|e| format!("the capture: {e}"))?.to_rgba8())
}

/// The page's capture inside the device's own pictures from `skins`.
pub fn framed(device: &Device, skins: &Path, capture: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some((frame, mask)) = device.skin else { return Err("this device has no pictures".into()) };
    png(compose(device, &read(&skins.join(frame))?, &read(&skins.join(mask))?, &decoded(&capture)?))
}

/// The capture inside a device that is drawn, its status bar above the page.
pub fn drawn(device: &Device, capture: Vec<u8>, bar: [u8; 3], time: &str) -> Result<Vec<u8>, String> {
    let dressed = tablet::dress(device, &decoded(&capture)?, bar, time)?;
    let mut out = RgbaImage::from_pixel(dressed.width(), dressed.height(), STAGE);
    imageops::overlay(&mut out, &dressed, 0, 0);
    png(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_sits_on_the_frames_screen_under_its_mask() {
        let device = Device::by_id("iphone").expect("listed");
        // Frame pictures are three pixels to the unit, as the real ones.
        let frame = RgbaImage::from_pixel(1437, 2967, Rgba([0, 0, 0, 0]));
        let mut mask = RgbaImage::from_pixel(1320, 2868, Rgba([0, 0, 0, 0]));
        mask.put_pixel(660, 90, Rgba([0, 0, 0, 255]));
        let page = RgbaImage::from_pixel(1320, 2868, Rgba([255, 0, 0, 255]));
        let out = compose(device, &frame, &mask, &page);
        assert_eq!(out.dimensions(), (1437, 2967));
        assert_eq!(*out.get_pixel(0, 0), STAGE, "outside the screen");
        assert_eq!(out.get_pixel(58, 51).0, [255, 0, 0, 255], "the page starts at the screen");
        assert_eq!(out.get_pixel(57, 51), &STAGE);
        assert_eq!(out.get_pixel(58 + 660, 51 + 90).0, [0, 0, 0, 255], "the island covers it");
        assert_eq!(out.get_pixel(58 + 1319, 51 + 2867).0, [255, 0, 0, 255]);
    }
}
