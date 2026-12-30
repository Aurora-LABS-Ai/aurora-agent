//! A photographed canvas as the model reads it, whoever took the photograph:
//! today's app in a hidden WebView2 window (`canvas_capture`), the native window
//! with the engine of its Browser tab ([`CanvasCamera`]).

use std::path::Path;
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;

use crate::api::aurora_image::MAX_EDGE;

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

    /// What this window could not draw of a text document's layout parts
    /// (`aurora-ui` and the other fences), as the person sees it said there.
    fn problems(&self, markdown: &str) -> Vec<String>;
}

static CAMERA: OnceLock<Arc<dyn CanvasCamera>> = OnceLock::new();

/// Said once, before the first turn, by a window that can draw canvases itself.
pub fn set_camera(camera: Arc<dyn CanvasCamera>) {
    let _ = CAMERA.set(camera);
}

pub fn camera() -> Option<Arc<dyn CanvasCamera>> {
    CAMERA.get().cloned()
}

/// Cut a tall capture into parts, top to bottom, as PNG. A model is shown every
/// image fitted inside [`MAX_EDGE`] px, so one 900×6000 picture would arrive 235 px
/// wide and unreadable; parts keep text legible. A part is [`PART_ASPECT`] × its
/// width, or taller when `most` of them would not reach the end: up to
/// `MAX_EDGE` that costs no sharpness, and a phone's width needs it.
fn split_into(png: &[u8], most: usize) -> Result<Vec<Vec<u8>>, String> {
    let image = image::load_from_memory(png).map_err(|e| format!("could not read the capture: {e}"))?;
    let (width, height) = (image.width(), image.height());
    let usual = (f64::from(width) * PART_ASPECT).round() as u32;
    let to_the_end = height.div_ceil(most.max(1) as u32).min(MAX_EDGE);
    let part_height = usual.max(to_the_end).max(1);
    let mut parts = Vec::new();
    for index in 0..height.div_ceil(part_height).max(1) {
        let top = index * part_height;
        let h = part_height.min(height - top);
        let part = image.crop_imm(0, top, width, h);
        let mut bytes = std::io::Cursor::new(Vec::new());
        part.write_to(&mut bytes, image::ImageFormat::Png)
            .map_err(|e| format!("could not encode part {}: {e}", index + 1))?;
        parts.push(bytes.into_inner());
    }
    Ok(parts)
}

/// How tall a part usually is, as a multiple of its width.
const PART_ASPECT: f64 = 1.4;
/// The most parts shown for one canvas; what is left is saved beside them.
const MAX_PARTS: usize = 4;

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
    let parts = split_into(&shot.png, most)?;
    let total = parts.len();
    let shown = total.min(most);
    let mut markers = String::new();
    let (mut saved, mut unseen) = (Vec::new(), Vec::new());
    for (index, part) in parts.into_iter().enumerate() {
        let (jpeg, width, height) = crate::api::aurora_image::encode_for_vision(part);
        let path = match screenshots.map(|dir| crate::services::browser_pages::save_screenshot(dir, &jpeg)) {
            Some(Ok(path)) => Some(path),
            Some(Err(reason)) => {
                crate::logging::log_warn("canvas.screenshot", &format!("not saved: {reason}"));
                None
            }
            None => None,
        };
        if index >= shown {
            unseen.extend(path);
            continue;
        }
        let src = path
            .as_deref()
            .map(|path| format!(" src=\"{}\"", crate::api::aurora_image::escape_attr(path)))
            .unwrap_or_default();
        saved.extend(path);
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
    if total > shown {
        caption.push_str(&match shown {
            1 => "\nOnly the first is shown here.".to_string(),
            shown => format!("\nOnly the first {shown} are shown here."),
        });
        if !unseen.is_empty() {
            caption.push_str(&format!(" See the rest with file_read: {}", unseen.join(", ")));
        }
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
        assert!(text.contains("in 2 parts top to bottom.\nOnly the first is shown here."));
    }

    fn sizes(png: &[u8], most: usize) -> Vec<(u32, u32)> {
        let parts = split_into(png, most).unwrap();
        parts.iter().map(|part| image::load_from_memory(part).unwrap()).map(|p| (p.width(), p.height())).collect()
    }

    #[test]
    fn a_canvas_is_cut_into_readable_parts_to_its_very_end() {
        assert_eq!(sizes(&shot(900, 700).png, MAX_PARTS), [(900, 700)]);
        assert_eq!(sizes(&shot(900, 3000).png, MAX_PARTS), [(900, 1260), (900, 1260), (900, 480)]);
        // A phone's width used to stop at 2184 of its 4814 px.
        let phone = sizes(&shot(390, 4814).png, MAX_PARTS);
        assert_eq!((phone.len(), phone.iter().map(|part| part.1).sum::<u32>()), (4, 4814));
        // The tallest that is drawn, at every width: all of it, and none made smaller.
        for width in [MIN_WIDTH, 390, DEFAULT_WIDTH] {
            let parts = sizes(&shot(width, MAX_HEIGHT).png, MAX_PARTS);
            assert!(parts.len() <= MAX_PARTS && parts.iter().all(|part| part.1 <= MAX_EDGE), "{width}: {parts:?}");
        }
    }

    #[test]
    fn what_is_not_shown_is_saved_and_named() {
        let folder = tempfile::tempdir().unwrap();
        let designs = ["Bold", "Quiet", "Playful"].map(|name| (Some(name.to_string()), shot(390, 3000)));
        let text = result_of_designs(&designs, "Red", "v1", 390, Some(folder.path())).unwrap();
        assert_eq!(text.matches("<aurora_image ").count(), 3);
        assert_eq!(text.matches("See the rest with file_read: ").count(), 3);
        let files: Vec<_> = std::fs::read_dir(folder.path()).unwrap().map(|file| file.unwrap().path()).collect();
        assert_eq!(files.len(), 6);
        for file in files {
            assert!(text.contains(file.to_str().unwrap()), "{file:?} is not named");
        }
    }
}
