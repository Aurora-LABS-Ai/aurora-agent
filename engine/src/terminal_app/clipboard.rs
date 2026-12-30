//! A picture on the clipboard, for Ctrl+V in the message box.
//!
//! A terminal pastes text only. When the clipboard holds a picture and no
//! text, Windows Terminal passes Ctrl+V through as a key, so the app reads the
//! clipboard itself and turns the picture into an "image N" pill. Text pastes
//! still arrive as a bracketed paste and never come here.

//!
//! The other way round, text selected with the mouse ([`super::selection`])
//! is put on the clipboard from here.

use super::composer::PastedImage;

/// Put `text` on the clipboard.
pub fn write_text(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("could not open the clipboard: {e}"))?;
    clipboard.set_text(text).map_err(|e| format!("could not copy to the clipboard: {e}"))
}

/// The clipboard's picture as PNG, `Ok(None)` when it holds none.
pub fn read_image() -> Result<Option<PastedImage>, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("could not open the clipboard: {e}"))?;
    let data = match clipboard.get_image() {
        Ok(data) => data,
        Err(arboard::Error::ContentNotAvailable) => return Ok(None),
        Err(e) => return Err(format!("could not read the picture on the clipboard: {e}")),
    };
    let (width, height) = (data.width as u32, data.height as u32);
    let rgba = image::RgbaImage::from_raw(width, height, data.bytes.into_owned())
        .ok_or_else(|| "the clipboard's picture had the wrong size for its pixels".to_string())?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("could not turn the clipboard's picture into a PNG: {e}"))?;
    Ok(Some(PastedImage { png, width, height }))
}
