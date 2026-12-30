//! The decoded pictures, held only while they are near the screen. GPUI keeps
//! whatever `img(path)` loads for as long as the program runs, which with a
//! large library is gigabytes, so the pixels are decoded and owned here and
//! given back when they leave the view.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::{App, RenderImage, Window};

/// Pictures kept beyond the ones on screen, so a small scroll asks nothing.
const SPARE: usize = 48;

pub(crate) enum Shot {
    Asked,
    Ready(Arc<RenderImage>),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Shots {
    held: HashMap<String, Shot>,
    /// When each was last wanted.
    seen: HashMap<String, u64>,
    frame: u64,
}

impl Shots {
    pub fn get(&self, id: &str) -> Option<&Shot> {
        self.held.get(id)
    }

    pub fn put(&mut self, id: String, shot: Shot) {
        self.held.insert(id, shot);
    }

    /// Decoded pictures held now, and their bytes.
    pub fn held(&self) -> (usize, usize) {
        self.held
            .values()
            .filter_map(|shot| match shot {
                Shot::Ready(image) => Some(image.size(0)),
                _ => None,
            })
            .fold((0, 0), |(count, bytes), size| {
                let pixels = i32::from(size.width) as usize * i32::from(size.height) as usize;
                (count + 1, bytes + pixels * 4)
            })
    }

    /// Call after a draw with what it drew: the rest, past a few spares, is
    /// released, oldest first.
    pub fn keep(&mut self, wanted: &HashSet<String>, window: &mut Window, cx: &mut App) {
        self.frame += 1;
        for id in wanted {
            self.seen.insert(id.clone(), self.frame);
        }
        let mut idle: Vec<(u64, String)> = self
            .held
            .iter()
            .filter(|(id, shot)| !wanted.contains(*id) && matches!(shot, Shot::Ready(_)))
            .map(|(id, _)| (self.seen.get(id).copied().unwrap_or(0), id.clone()))
            .collect();
        if idle.len() <= SPARE {
            return;
        }
        idle.sort_unstable();
        for (_, id) in idle.drain(..idle.len() - SPARE) {
            self.release(&id, window, cx);
        }
    }

    pub fn release(&mut self, id: &str, window: &mut Window, cx: &mut App) {
        self.seen.remove(id);
        if let Some(Shot::Ready(image)) = self.held.remove(id) {
            cx.drop_image(image, Some(window));
        }
    }
}

/// A picture file as pixels GPUI draws, no larger than `edge` on a side. Run it
/// off the window's thread.
pub(crate) fn decode(path: &Path, edge: u32) -> Result<Arc<RenderImage>, String> {
    decode_tile(path, edge, false)
}

pub(crate) fn decode_tile(path: &Path, edge: u32, hidden: bool) -> Result<Arc<RenderImage>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let picture = if hidden {
        // Keep only coarse colours. Blur before upload, never in a second paint.
        let mut small = picture.thumbnail(40, 40).blur(5.).into_rgba8();
        for pixel in small.pixels_mut() {
            let [r, g, b, _] = pixel.0.map(f32::from);
            let grey = 0.21 * r + 0.72 * g + 0.07 * b;
            for channel in &mut pixel.0[..3] {
                *channel = (0.7 * f32::from(*channel) + 0.3 * grey).round() as u8;
            }
        }
        image::DynamicImage::ImageRgba8(small)
    } else if picture.width() > edge || picture.height() > edge {
        picture.thumbnail(edge, edge)
    } else {
        picture
    };
    let mut pixels = picture.into_rgba8();
    // GPUI draws blue first.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}
