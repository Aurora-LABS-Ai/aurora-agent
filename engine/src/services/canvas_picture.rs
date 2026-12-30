//! A photographed canvas as the model reads it, whoever took the photograph:
//! today's app in a hidden WebView2 window (`canvas_capture`), the native window
//! with the engine of its Browser tab ([`CanvasCamera`]).

use std::path::Path;
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;

/// Widths a canvas may be drawn at, in CSS pixels.
pub const MIN_WIDTH: u32 = 320;
pub const MAX_WIDTH: u32 = 1_600;
/// Width a canvas is drawn at when the agent names none: about the panel's.
pub const DEFAULT_WIDTH: u32 = 900;
/// The tallest canvas drawn; past it the bottom is left out and said so.
pub const MAX_HEIGHT: u32 = 6_000;

/// What came back: the PNG of the whole canvas, and what is worth telling the
/// model about how it was drawn.
pub struct CanvasCapture {
    pub png: Vec<u8>,
    /// The canvas's own height in CSS pixels (before [`MAX_HEIGHT`]).
    pub content_height: u32,
    /// The height actually drawn.
    pub drawn_height: u32,
    /// The canvas crashed while running (its message), or `None`.
    pub runtime_error: Option<String>,
    /// The canvas never reported a height, so a fixed one was used.
    pub height_guessed: bool,
}

/// What a client without WebView2 windows draws a canvas with.
#[async_trait]
pub trait CanvasCamera: Send + Sync {
    /// Draw `source` (a saved `html` or `svg` canvas) `width` CSS pixels wide,
    /// off screen, and photograph all of it: one picture, or one for each of the
    /// designs a canvas switches between, with its name.
    async fn photograph(
        &self,
        source: &str,
        svg: bool,
        width: u32,
    ) -> Result<Vec<(Option<String>, CanvasCapture)>, String>;
}

static CAMERA: OnceLock<Arc<dyn CanvasCamera>> = OnceLock::new();

/// Said once, before the first turn, by a window that can draw canvases itself.
pub fn set_camera(camera: Arc<dyn CanvasCamera>) {
    let _ = CAMERA.set(camera);
}

pub fn camera() -> Option<Arc<dyn CanvasCamera>> {
    CAMERA.get().cloned()
}

/// Cut a tall capture into parts no taller than [`PART_ASPECT`] × its width,
/// at most [`MAX_PARTS`]. A model is shown every image fitted inside 1568 px,
/// so one 900×6000 picture would arrive 235 px wide and unreadable; parts keep
/// text legible. Returns PNG bytes per part, top to bottom, and how many parts
/// the whole canvas would have needed.
pub fn split_into_parts(png: &[u8]) -> Result<(Vec<Vec<u8>>, usize), String> {
    split_into(png, MAX_PARTS)
}

fn split_into(png: &[u8], most: usize) -> Result<(Vec<Vec<u8>>, usize), String> {
    let image = image::load_from_memory(png).map_err(|e| format!("could not read the capture: {e}"))?;
    let (width, height) = (image.width(), image.height());
    let part_height = ((f64::from(width) * PART_ASPECT).round() as u32).max(1);
    let needed = height.div_ceil(part_height).max(1) as usize;
    let mut parts = Vec::new();
    for index in 0..needed.min(most) {
        let top = index as u32 * part_height;
        let h = part_height.min(height - top);
        let part = image.crop_imm(0, top, width, h);
        let mut bytes = std::io::Cursor::new(Vec::new());
        part.write_to(&mut bytes, image::ImageFormat::Png)
            .map_err(|e| format!("could not encode part {}: {e}", index + 1))?;
        parts.push(bytes.into_inner());
    }
    Ok((parts, needed))
}

/// The tallest a part may be, as a multiple of its width.
pub const PART_ASPECT: f64 = 1.4;
/// The most parts returned for one canvas.
pub const MAX_PARTS: usize = 4;

/// The tool result the model reads: one `<aurora_image>` marker per part (saved
/// in `screenshots`, the conversation's folder, like a browser capture) and a
/// caption saying what was drawn.
pub fn result_text(
    shot: &CanvasCapture,
    title: &str,
    version_tag: &str,
    width: u32,
    screenshots: Option<&Path>,
) -> Result<String, String> {
    let (markers, caption) = told(shot, title, version_tag, width, screenshots, MAX_PARTS)?;
    Ok(format!("{markers}{caption}"))
}

/// The same for a canvas that switches between designs: each is shown, so none
/// is judged unseen. The parts are shared out among them, at least one each.
pub fn result_of_designs(
    shots: &[(Option<String>, CanvasCapture)],
    title: &str,
    version_tag: &str,
    width: u32,
    screenshots: Option<&Path>,
) -> Result<String, String> {
    if let [(None, shot)] = shots {
        return result_text(shot, title, version_tag, width, screenshots);
    }
    let most = (MAX_PARTS / shots.len().max(1)).max(1);
    let (mut markers, mut captions) = (String::new(), Vec::new());
    for (name, shot) in shots {
        let title = match name {
            Some(name) => format!("{title}: {name}"),
            None => title.to_string(),
        };
        let (marker, caption) = told(shot, &title, version_tag, width, screenshots, most)?;
        markers.push_str(&marker);
        captions.push(caption);
    }
    Ok(format!("{markers}{}", captions.join("\n")))
}

fn told(
    shot: &CanvasCapture,
    title: &str,
    version_tag: &str,
    width: u32,
    screenshots: Option<&Path>,
    most: usize,
) -> Result<(String, String), String> {
    let (parts, needed) = split_into(&shot.png, most)?;
    let total = parts.len();
    let mut markers = String::new();
    let mut saved = Vec::new();
    for (index, part) in parts.into_iter().enumerate() {
        let (jpeg, width, height) = crate::api::aurora_image::encode_for_vision(part);
        let src = match screenshots {
            Some(dir) => match crate::services::browser_pages::save_screenshot(dir, &jpeg) {
                Ok(path) => {
                    saved.push(path.clone());
                    format!(" src=\"{}\"", crate::api::aurora_image::escape_attr(&path))
                }
                Err(reason) => {
                    crate::logging::log_warn("canvas.screenshot", &format!("not saved: {reason}"));
                    String::new()
                }
            },
            None => String::new(),
        };
        let name = if total > 1 {
            format!("{title} ({}/{total})", index + 1)
        } else {
            title.to_string()
        };
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        markers.push_str(&format!(
            "<aurora_image media_type=\"{mt}\" width=\"{width}\" height=\"{height}\"{src} name=\"{name}\">{b64}</aurora_image>\n",
            mt = crate::api::aurora_image::ENCODED_MEDIA_TYPE,
            name = crate::api::aurora_image::escape_attr(&name),
        ));
    }

    let mut caption = format!(
        "Screenshot of canvas “{title}” {version_tag}, drawn at {width}px wide ({height}px tall)",
        height = shot.drawn_height,
    );
    if total > 1 {
        caption.push_str(&format!(", in {total} parts top to bottom"));
    }
    caption.push('.');
    if needed > total {
        caption.push_str(&format!(
            "\nOnly the first {total} of {needed} parts are shown; the rest of the canvas is below them."
        ));
    }
    if shot.content_height > shot.drawn_height {
        caption.push_str(&format!(
            "\nThe canvas is {}px tall; only the top {}px was drawn.",
            shot.content_height, shot.drawn_height
        ));
    }
    if shot.height_guessed {
        caption.push_str("\nThe canvas did not report its height, so a fixed height was drawn.");
    }
    if let Some(error) = &shot.runtime_error {
        caption.push_str(&format!("\nThe canvas reported an error while running: {error}"));
    }
    if !saved.is_empty() {
        caption.push_str(&format!("\nSaved to {}", saved.join(", ")));
    }
    Ok((markers, caption))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(width: u32, height: u32) -> CanvasCapture {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        CanvasCapture {
            png: bytes.into_inner(),
            content_height: height,
            drawn_height: height,
            runtime_error: None,
            height_guessed: false,
        }
    }

    /// Word for word what today's app has always answered.
    #[test]
    fn one_canvas_is_told_as_before() {
        let text = result_text(&shot(900, 3000), "Plan \"A\"", "v2", 900, None).unwrap();
        assert_eq!(text.matches("<aurora_image ").count(), 3);
        assert!(text.contains("name=\"Plan &quot;A&quot; (1/3)\""), "{}", &text[..200]);
        assert!(text.ends_with(
            "</aurora_image>\nScreenshot of canvas “Plan \"A\"” v2, drawn at 900px wide (3000px tall), in 3 parts top to bottom."
        ));
        let same = result_of_designs(&[(None, shot(900, 3000))], "Plan \"A\"", "v2", 900, None).unwrap();
        assert_eq!(same, text);
    }

    #[test]
    fn every_design_of_a_canvas_is_shown_by_name() {
        let designs = ["Bold", "Quiet", "Playful"].map(|name| (Some(name.to_string()), shot(900, 3000)));
        let text = result_of_designs(&designs, "Red", "v1", 900, None).unwrap();
        assert_eq!(text.matches("<aurora_image ").count(), 3);
        for name in ["Red: Bold", "Red: Quiet", "Red: Playful"] {
            assert!(text.contains(&format!("Screenshot of canvas “{name}” v1")), "{name}");
        }
        assert!(text.contains("Only the first 1 of 3 parts are shown"));
    }
}
