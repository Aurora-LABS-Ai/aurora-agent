//! `browser_look`: the agent looks at its own work — before and after, a few
//! frames of an animation, or several screen sizes — as one picture.
use super::super::NativeBrowser;
use super::{page, text_arg};
use crate::engine::Page;
use async_trait::async_trait;
use aurora_lib::native::{encode_for_vision, ToolContext, ToolError, ToolExecutor, ToolSchema};
use base64::Engine as _;
use image::RgbaImage;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const GAP: u32 = 24;
const MOST_FRAMES: u64 = 8;
const MOST_SIZES: usize = 4;
const RESIZED: Duration = Duration::from_millis(500); // theme-exempt: time to lay out again

pub struct Look {
    pub browser: Arc<NativeBrowser>,
    /// Each conversation's "before".
    pub remembered: Mutex<HashMap<String, Vec<u8>>>,
}

fn failed(error: impl ToString) -> ToolError {
    ToolError::Execution(error.to_string())
}

async fn shot(page: &Page) -> Result<RgbaImage, ToolError> {
    let png = page.screenshot().await.map_err(failed)?;
    Ok(image::load_from_memory(&png).map_err(failed)?.to_rgba8())
}

/// Side by side on grey, so each picture's edge is plain.
fn sheet(pictures: &[RgbaImage]) -> Result<String, ToolError> {
    let width = pictures.iter().map(|p| p.width()).sum::<u32>() + GAP * pictures.len().saturating_sub(1) as u32;
    let height = pictures.iter().map(|p| p.height()).max().unwrap_or(1);
    let grey = image::Rgba([128, 128, 128, 255]); // theme-exempt: a mark inside a picture for the model
    let mut all = RgbaImage::from_pixel(width.max(1), height, grey);
    let mut x = 0;
    for picture in pictures {
        image::imageops::replace(&mut all, picture, i64::from(x), 0);
        x += picture.width() + GAP;
    }
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(all).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(failed)?;
    let (jpeg, width, height) = encode_for_vision(png);
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    Ok(format!("<aurora_image media_type=\"image/jpeg\" width=\"{width}\" height=\"{height}\">{data}</aurora_image>"))
}

/// The share of pixels that changed, when the two are the same size.
fn changed(before: &RgbaImage, after: &RgbaImage) -> Option<f64> {
    (before.dimensions() == after.dimensions()).then(|| {
        let different = before.pixels().zip(after.pixels()).filter(|(a, b)| a != b).count();
        different as f64 * 100. / (before.width() * before.height()).max(1) as f64
    })
}

#[async_trait]
impl ToolExecutor for Look {
    fn name(&self) -> &str {
        "browser_look"
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: "browser_look".into(),
            description: "Look at your own work as one picture. `remember` keeps the page as it is now; `compare` shows that beside the page now and how much changed; `strip` shows several moments of an animation left to right; `sizes` shows the page at several widths.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["remember", "compare", "strip", "sizes"] },
                    "frames": { "type": "integer", "description": "For strip: 2 to 8 (default 5)." },
                    "every_ms": { "type": "integer", "description": "For strip: time between frames (default 150)." },
                    "sizes": { "type": "array", "description": "For sizes: up to 4 of [width, height].", "items": { "type": "array", "items": { "type": "integer" } } }
                }
            }),
        }
    }

    async fn execute(&self, input: Value, context: &ToolContext) -> Result<String, ToolError> {
        let page = page(&self.browser)?;
        match text_arg(&input, "action") {
            Some("remember") => {
                let png = page.screenshot().await.map_err(failed)?;
                self.remembered.lock().unwrap().insert(context.thread_id.clone(), png);
                Ok("Kept. Use compare after the change.".into())
            }
            Some("compare") => {
                let kept = self.remembered.lock().unwrap().get(&context.thread_id).cloned();
                let kept = kept.ok_or_else(|| ToolError::InvalidInput("use remember first".into()))?;
                let before = image::load_from_memory(&kept).map_err(failed)?.to_rgba8();
                let after = shot(&page).await?;
                let amount = changed(&before, &after).map_or_else(|| "the size changed".into(), |p| format!("{p:.1}% of pixels changed"));
                Ok(format!("{}\nLeft: before. Right: now. {amount}.", sheet(&[before, after])?))
            }
            Some("strip") => {
                let frames = input["frames"].as_u64().unwrap_or(5).clamp(2, MOST_FRAMES);
                let every = Duration::from_millis(input["every_ms"].as_u64().unwrap_or(150).clamp(16, 2_000)); // theme-exempt: between frames
                let mut pictures = Vec::new();
                for _ in 0..frames {
                    pictures.push(shot(&page).await?);
                    tokio::time::sleep(every).await;
                }
                Ok(format!("{}\n{frames} moments, left to right, at least {} ms apart.", sheet(&pictures)?, every.as_millis()))
            }
            Some("sizes") => {
                let sizes: Vec<(u64, u64)> = input["sizes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| Some((s[0].as_u64()?.clamp(200, 2_000), s[1].as_u64()?.clamp(200, 2_000))))
                    .take(MOST_SIZES)
                    .collect();
                if sizes.is_empty() {
                    return Err(ToolError::InvalidInput("`sizes` needs [[width, height], …]".into()));
                }
                let (width, height, scale) = page.size();
                let mut pictures = Vec::new();
                for (w, h) in &sizes {
                    page.resize(*w as i32, *h as i32, scale);
                    tokio::time::sleep(RESIZED).await;
                    pictures.push(shot(&page).await?);
                }
                page.resize(width, height, scale);
                let said: Vec<String> = sizes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
                Ok(format!("{}\nLeft to right: {}.", sheet(&pictures)?, said.join(", ")))
            }
            _ => Err(ToolError::InvalidInput("`action` is remember, compare, strip or sizes".into())),
        }
    }
}
