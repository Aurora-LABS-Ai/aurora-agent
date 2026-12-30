//! Today's tablet, drawn: the devices.css iPad Pro frame and the status bar
//! above the page (`DeviceFrame.tsx`, `.agw-devstatus`). The same pictures
//! serve the tab and `browser_screenshot`.
//!
//! These are the device's own measures and colours, not the window's theme.
use super::devices::Device;
use image::{imageops, Rgba, RgbaImage};

/// What the frame's buttons stick out by, in the frame's units.
pub const OVERHANG: f32 = 2.;
/// The strip's colour before the page has been asked.
pub const UNREAD: [u8; 3] = [255, 255, 255];

const INK_DARK: [u8; 3] = [0x11, 0x11, 0x11]; // theme-exempt: the device's own colour
const INK_LIGHT: [u8; 3] = [0xff, 0xff, 0xff]; // theme-exempt: the device's own colour

fn rgb([r, g, b]: [u8; 3]) -> Rgba<u8> { // theme-exempt: a solid pixel of the device picture, from the colour given
    Rgba([r, g, b, 255])
}

/// Black or white, whichever reads on `bar` (today's `statusBarInk`).
pub fn ink(bar: [u8; 3]) -> [u8; 3] {
    let channel = |v: u8| {
        let s = f32::from(v) / 255.;
        if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let luminance = 0.2126 * channel(bar[0]) + 0.7152 * channel(bar[1]) + 0.0722 * channel(bar[2]);
    if luminance > 0.179 { INK_DARK } else { INK_LIGHT }
}

/// How much of the pixel at `(x, y)` lies inside the rounded box, 0 to 1.
fn covered(x: f32, y: f32, area: [f32; 4], radius: f32) -> f32 {
    let [left, top, width, height] = area;
    let dx = (x - (left + width / 2.)).abs() - (width / 2. - radius);
    let dy = (y - (top + height / 2.)).abs() - (height / 2. - radius);
    let outside = dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius;
    (0.5 - outside).clamp(0., 1.)
}

fn blend(picture: &mut RgbaImage, x: u32, y: u32, color: Rgba<u8>, amount: f32) {
    if amount <= 0. {
        return;
    }
    let under = picture.get_pixel_mut(x, y);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    // Onto nothing, the colour itself at that much cover.
    if under.0[3] == 0 {
        *under = Rgba([color.0[0], color.0[1], color.0[2], (amount * 255.).round() as u8]);
    } else {
        *under = Rgba([mix(under.0[0], color.0[0]), mix(under.0[1], color.0[1]), mix(under.0[2], color.0[2]), under.0[3].max((amount * 255.).round() as u8)]);
    }
}

/// A rounded box, in pixels.
fn fill(picture: &mut RgbaImage, area: [f32; 4], radius: f32, color: Rgba<u8>) {
    let [left, top, width, height] = area;
    let to_x = ((left + width).ceil().max(0.) as u32).min(picture.width());
    let to_y = ((top + height).ceil().max(0.) as u32).min(picture.height());
    for y in top.floor().max(0.) as u32..to_y {
        for x in left.floor().max(0.) as u32..to_x {
            blend(picture, x, y, color, covered(x as f32 + 0.5, y as f32 + 0.5, area, radius));
        }
    }
}

/// The frame at `k` pixels to the unit, with `OVERHANG` around it for the
/// buttons. The screen's place in it is the device's, moved by the overhang.
pub fn frame(device: &Device, k: f32) -> RgbaImage {
    let (width, height) = (device.frame.0, device.frame.1);
    let side = |units: f32| ((units + OVERHANG * 2.) * k).round() as u32;
    let mut out = RgbaImage::new(side(width), side(height));
    let mut part = |x: f32, y: f32, w: f32, h: f32, radius: f32, color: [u8; 3]| {
        fill(&mut out, [(x + OVERHANG) * k, (y + OVERHANG) * k, w * k, h * k], radius * k, rgb(color)); // theme-exempt: the tablet's own case, as devices.css colours it
    };
    // The buttons on the edge.
    part(width - 76., -2., 36., 3., 0., [0xba, 0xbd, 0xbf]);
    part(width - 1., 63., 3., 32., 0., [0xba, 0xbd, 0xbf]);
    part(width - 1., 100., 3., 32., 0., [0xba, 0xbd, 0xbf]);
    // The rim, the light ring inside it, the black surround.
    part(0., 0., width, height, 36., [0xba, 0xbd, 0xbf]);
    part(1., 1., width - 2., height - 2., 35., [0xe2, 0xe3, 0xe4]);
    part(3., 3., width - 6., height - 6., 33., [0x0d, 0x0d, 0x0d]);
    let s = device.screen;
    part(s.x - 2., s.y - 2., s.width + 4., s.height + 4., 11., [0x12, 0x12, 0x12]);
    part(s.x, s.y, s.width, s.height, device.corner, [0, 0, 0]);
    // Camera and sensors.
    let middle = width / 2.;
    for x in [middle - 30., middle - 50., middle + 40.] {
        part(x, 12., 10., 10., 5., [0x1a, 0x1a, 0x1a]);
    }
    part(middle - 3., 14., 6., 6., 3., [0x24, 0x55, 0x5e]);
    out
}

/// What lies over the screen: its rounded corners, clear elsewhere.
pub fn mask(device: &Device, width: u32, height: u32) -> RgbaImage {
    let radius = device.corner * width as f32 / device.screen.width;
    let area = [0., 0., width as f32, height as f32];
    RgbaImage::from_fn(width, height, |x, y| {
        let inside = covered(x as f32 + 0.5, y as f32 + 0.5, area, radius);
        Rgba([0x12, 0x12, 0x12, ((1. - inside) * 255.).round() as u8])
    })
}

/// The strip above the page: the clock at the left, signal and battery at the
/// right, `k` pixels to the unit.
pub fn status_bar(device: &Device, k: f32, bar: [u8; 3], time: &str) -> Result<RgbaImage, String> {
    let (width, height) = ((device.screen.width * k).round() as u32, (device.status * k).round() as u32);
    let mut out = RgbaImage::from_pixel(width.max(1), height.max(1), rgb(bar)); // theme-exempt: the page's own colour, on the device's bar
    let color = rgb(ink(bar)); // theme-exempt: the device's own black or white ink
    // 16 units of type and 30 of room at each end, as today's at full size.
    let (em, pad) = (16. * k, 30. * k);
    let text = text::draw(time, em)?;
    let top = (height as f32 - text.height() as f32) / 2.;
    for (x, y, p) in text.enumerate_pixels() {
        let (x, y) = (x + pad as u32, y + top.max(0.) as u32);
        if x < out.width() && y < out.height() {
            blend(&mut out, x, y, color, f32::from(p.0[0]) / 255.);
        }
    }
    let middle = height as f32 / 2.;
    // The battery: an outline, four fifths full.
    let (bw, bh, line) = (1.5 * em, 0.72 * em, 0.09 * em);
    let (bx, by) = (width as f32 - pad - bw, middle - bh / 2.);
    fill(&mut out, [bx, by, bw, bh], 0.2 * em, color);
    fill(&mut out, [bx + line, by + line, bw - line * 2., bh - line * 2.], 0.2 * em - line, rgb(bar)); // theme-exempt: the battery's hollow, the page's colour
    fill(&mut out, [bx + line + 0.1 * em, by + line + 0.1 * em, bw - line * 2. - 0.45 * em, bh - line * 2. - 0.2 * em], 0.08 * em, color);
    // The signal: a right triangle, its upright at the right.
    let (sw, sh) = (1.05 * em, 0.7 * em);
    let (sx, sy) = (bx - 0.35 * em - sw, middle - sh / 2.);
    for y in sy.max(0.) as u32..((sy + sh).ceil() as u32).min(out.height()) {
        for x in sx.max(0.) as u32..((sx + sw).ceil() as u32).min(out.width()) {
            let (u, v) = ((x as f32 + 0.5 - sx) / sw, (y as f32 + 0.5 - sy) / sh);
            // Above the diagonal from bottom left to top right is clear.
            let below = ((u + v - 1.) * sh.min(sw) + 0.5).clamp(0., 1.);
            if u <= 1. && v <= 1. {
                blend(&mut out, x, y, color, below);
            }
        }
    }
    Ok(out)
}

/// The whole tablet around a capture of its page, at the capture's own size.
pub fn dress(device: &Device, page: &RgbaImage, bar: [u8; 3], time: &str) -> Result<RgbaImage, String> {
    let k = page.width() as f32 / device.screen.width;
    let mut out = frame(device, k);
    let at = |v: f32| ((v + OVERHANG) * k).round() as i64;
    let (x, y) = (at(device.screen.x), at(device.screen.y));
    let strip = status_bar(device, k, bar, time)?;
    imageops::overlay(&mut out, &strip, x, y);
    imageops::overlay(&mut out, page, x, y + i64::from(strip.height()));
    let screen = mask(device, page.width(), (device.screen.height * k).round() as u32);
    imageops::overlay(&mut out, &screen, x, y);
    Ok(out)
}

/// The phone's clock: hours and minutes of this PC.
pub fn clock() -> String {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    twelve_hour(now.wHour, now.wMinute)
}

fn twelve_hour(hour: u16, minute: u16) -> String {
    let hour = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour}:{minute:02}")
}

/// Words as a grey picture: how much each pixel is inked. Windows draws them,
/// off screen, in the face today's bar uses on this system.
mod text {
    use image::RgbaImage;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::*;

    pub fn draw(words: &str, em: f32) -> Result<RgbaImage, String> {
        let wide: Vec<u16> = words.encode_utf16().collect();
        // Everything made here is given back before returning.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err("Windows gave nothing to draw on".into());
            }
            let font = CreateFontW(
                -(em.round() as i32), 0, 0, 0, 600, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0,
                w!("Segoe UI"), // theme-exempt: the tablet's clock face, as today's status bar on Windows
            );
            let old_font = SelectObject(dc, font.into());
            let mut size = SIZE::default();
            let measured = GetTextExtentPoint32W(dc, &wide, &mut size).as_bool();
            let (width, height) = (size.cx.max(1), size.cy.max(1));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // Top row first.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let drawn = match bitmap {
                Ok(bitmap) if measured && !bits.is_null() => {
                    let old = SelectObject(dc, bitmap.into());
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, COLORREF(0x00ff_ffff));
                    let ok = TextOutW(dc, 0, 0, &wide).as_bool();
                    let _ = GdiFlush();
                    let length = width as usize * height as usize * 4;
                    let bytes = std::slice::from_raw_parts(bits as *const u8, length).to_vec();
                    SelectObject(dc, old);
                    let _ = DeleteObject(bitmap.into());
                    ok.then_some(bytes).and_then(|b| RgbaImage::from_raw(width as u32, height as u32, b))
                }
                Ok(bitmap) => {
                    let _ = DeleteObject(bitmap.into());
                    None
                }
                Err(_) => None,
            };
            SelectObject(dc, old_font);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            drawn.ok_or_else(|| "Windows could not draw the clock".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tablet() -> &'static Device {
        Device::by_id("tablet").expect("listed")
    }

    #[test]
    fn the_page_sits_under_the_status_bar_in_the_frame() {
        // Today's numbers: an 834 wide page, 24 units of bar off a 720 screen.
        assert_eq!(tablet().page_size(), (834, 1156));
        let page = RgbaImage::from_pixel(1004, 1392, Rgba([255, 0, 0, 255]));
        let out = dress(tablet(), &page, [0, 0, 128], "12:00").expect("drawn");
        // Two pixels to the unit, with the buttons' two units around.
        assert_eq!(out.dimensions(), (1128, 1564));
        let at = |x: u32, y: u32| out.get_pixel((x + 2) * 2, (y + 2) * 2).0;
        assert_eq!(out.get_pixel(0, 0).0[3], 0, "outside the frame is clear");
        assert_eq!(at(10, 400), [0x0d, 0x0d, 0x0d, 255], "the surround");
        assert_eq!(at(280, 29 + 3), [0, 0, 128, 255], "the bar takes the page's colour");
        assert_eq!(at(280, 29 + 24 + 4), [255, 0, 0, 255], "the page starts under it");
        assert_eq!(at(280, 29 + 718), [255, 0, 0, 255], "and ends at the screen's foot");
        assert_eq!(out.get_pixel((29 + 2) * 2, (29 + 2) * 2).0, [0x12, 0x12, 0x12, 255], "the corner is round");
    }

    #[test]
    fn the_bar_reads_on_light_and_dark_pages() {
        assert_eq!(ink([255, 255, 255]), INK_DARK);
        assert_eq!(ink([20, 20, 30]), INK_LIGHT);
        assert_eq!(twelve_hour(0, 5), "12:05");
        assert_eq!(twelve_hour(15, 40), "3:40");
        let bar = status_bar(tablet(), 2., [255, 255, 255], "3:40").expect("drawn");
        let inked = |from: u32, to: u32| (from..to).flat_map(|x| (0..48).map(move |y| (x, y))).filter(|&(x, y)| bar.get_pixel(x, y).0[0] < 100).count();
        assert!(inked(50, 150) > 40, "the clock is there");
        assert!(inked(850, 950) > 100, "signal and battery are there");
        assert_eq!(inked(300, 700), 0);
    }
}
