//! What stands behind an opened picture: a still of this window, softened.
//! GPUI cannot blur what is already drawn, so the window asks Windows for its
//! own picture. It stays in memory and goes when the picture is closed.

use std::sync::Arc;

use gpui_kit::{RenderImage, Window};

/// The still is this many times smaller than the window: soft anyway, and
/// quick to soften further.
const SMALLER: i32 = 4;
/// Three passes of a box this wide come to today's `blur(8px)`.
const REACH: usize = 3;
/// How much of the colour stays (`saturate(0.85)`).
const COLOUR: f32 = 0.85;

/// This window, for asking from another thread.
#[derive(Clone, Copy)]
pub(super) struct Handle(isize);

/// `None` where there is no such window (a headless one).
pub(super) fn handle(window: &Window) -> Option<Handle> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(win32) => Some(Handle(win32.hwnd.get())),
        _ => None,
    }
}

/// Never on the window's own thread: Windows asks that thread to draw.
pub(super) fn still(of: Handle) -> Result<Arc<RenderImage>, String> {
    let (width, height, mut pixels) = small_copy(of)?;
    soften(&mut pixels, width, height);
    let picture = image::RgbaImage::from_raw(width as u32, height as u32, pixels)
        .ok_or("the window's picture has another size than it said")?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

/// The window's inside, made small: width, height, and its pixels as GPUI
/// takes them (blue, green, red, opaque).
#[cfg(target_os = "windows")]
fn small_copy(of: Handle) -> Result<(usize, usize, Vec<u8>), String> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows_sys::Win32::Storage::Xps::{PrintWindow, PW_CLIENTONLY};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT};

    let hwnd = of.0 as *mut core::ffi::c_void;
    // SAFETY: plain GDI on a window of this program. Everything made here is
    // given back below on every path, and `pixels` is as large as `GetDIBits`
    // is told.
    unsafe {
        let mut inside: RECT = std::mem::zeroed();
        if GetClientRect(hwnd, &mut inside) == 0 {
            return Err("the window has no size".into());
        }
        let (wide, high) = (inside.right, inside.bottom);
        let (width, height) = (wide / SMALLER, high / SMALLER);
        if width < 1 || height < 1 {
            return Err("the window is too small to copy".into());
        }
        let screen = GetDC(hwnd);
        let (full, small) = (CreateCompatibleDC(screen), CreateCompatibleDC(screen));
        let full_sheet = CreateCompatibleBitmap(screen, wide, high);
        let small_sheet = CreateCompatibleBitmap(screen, width, height);
        let full_before = SelectObject(full, full_sheet);
        let small_before = SelectObject(small, small_sheet);

        let drawn = PrintWindow(hwnd, full, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        SetStretchBltMode(small, HALFTONE);
        let copied = drawn && StretchBlt(small, 0, 0, width, height, full, 0, 0, wide, high, SRCCOPY) != 0;
        // A sheet may not be selected while its pixels are read.
        SelectObject(small, small_before);
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let mut about: BITMAPINFO = std::mem::zeroed();
        about.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let read = copied
            && GetDIBits(
                small,
                small_sheet,
                0,
                height as u32,
                pixels.as_mut_ptr().cast(),
                &mut about,
                DIB_RGB_COLORS,
            ) == height;

        SelectObject(full, full_before);
        DeleteObject(full_sheet);
        DeleteObject(small_sheet);
        DeleteDC(full);
        DeleteDC(small);
        ReleaseDC(hwnd, screen);
        if !read {
            return Err("Windows gave no picture of the window".into());
        }
        Ok((width as usize, height as usize, pixels))
    }
}

#[cfg(not(target_os = "windows"))]
fn small_copy(_: Handle) -> Result<(usize, usize, Vec<u8>), String> {
    Err("only made on Windows".into())
}

/// Blurred, a little greyer, and opaque.
fn soften(pixels: &mut Vec<u8>, width: usize, height: usize) {
    for _ in 0..3 {
        // Each pass turns the sheet on its side, so two of them do both ways.
        *pixels = blur_across_and_turn(pixels, width, height);
        *pixels = blur_across_and_turn(pixels, height, width);
    }
    for pixel in pixels.chunks_exact_mut(4) {
        let grey = 0.072 * f32::from(pixel[0]) + 0.715 * f32::from(pixel[1]) + 0.213 * f32::from(pixel[2]);
        for part in &mut pixel[..3] {
            *part = (grey + (f32::from(*part) - grey) * COLOUR).round() as u8;
        }
        pixel[3] = 255;
    }
}

fn blur_across_and_turn(from: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut to = vec![0u8; from.len()];
    let count = (REACH * 2 + 1) as u32;
    for y in 0..height {
        for part in 0..3 {
            // Past an edge the edge itself goes on.
            let at = |x: isize| {
                let x = x.clamp(0, width as isize - 1) as usize;
                u32::from(from[(y * width + x) * 4 + part])
            };
            let reach = REACH as isize;
            let mut sum: u32 = (-reach..=reach).map(at).sum();
            for x in 0..width {
                to[(x * height + y) * 4 + part] = (sum / count) as u8;
                let x = x as isize;
                sum = sum + at(x + reach + 1) - at(x - reach);
            }
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_even_sheet_stays_as_it_is_and_an_edge_becomes_soft() {
        let (width, height) = (24, 10);
        let mut even = [90u8, 90, 90, 0].repeat(width * height);
        soften(&mut even, width, height);
        assert!(even.chunks_exact(4).all(|p| p == [90, 90, 90, 255]));

        let mut edge: Vec<u8> = (0..width * height)
            .flat_map(|at| if at % width < width / 2 { [0, 0, 0, 0] } else { [240, 240, 240, 0] })
            .collect();
        soften(&mut edge, width, height);
        let row: Vec<u8> = (0..width).map(|x| edge[(5 * width + x) * 4]).collect();
        assert!(row.windows(2).all(|two| two[0] <= two[1]), "{row:?}");
        assert!(row[0] < 5 && row[width - 1] > 230, "{row:?}");
        assert!(row.windows(2).all(|two| two[1] - two[0] < 60), "still sharp: {row:?}");
    }
}
