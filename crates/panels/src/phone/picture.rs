//! The live picture: asked of the window at the size it is drawn, asked again
//! when that size changes by much, and ended when the phone or the tab goes.
//!
//! A frame is the width and height (u32, little-endian) and then a JPEG. Only
//! the newest waiting frame is decoded, off the window's thread.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;

use super::Phone;

/// A new watch restarts the emulator's stream, so a resize waits to settle.
const SETTLE: Duration = Duration::from_millis(300); // theme-exempt: waiting for a resize, not motion
/// A size this much off the one asked for is asked again.
const OFF: f32 = 0.15;
const SKIN_FRAME: &str = "galaxy-s24-ultra/frame-titanium-black.png";
const SKIN_MASK: &str = "galaxy-s24-ultra/screen-mask.png";

pub(crate) struct Picture {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
}

/// The device pictures, upright and turned a quarter to the left.
pub(crate) struct Skin {
    pub frame: [Arc<RenderImage>; 2],
    pub mask: [Arc<RenderImage>; 2],
}

/// GPUI reads a picture's bytes as blue, green, red, alpha.
fn render_image(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn decode(bytes: &[u8]) -> Result<Picture, String> {
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|four| four.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let (Some(width), Some(height), Some(jpeg)) =
        (word(0), word(4), bytes.get(8..).filter(|j| !j.is_empty()))
    else {
        return Err("the frame was cut short".into());
    };
    let pixels = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .map_err(|error| format!("the frame could not be read: {error}"))?
        .into_rgba8();
    if width == 0 || height == 0 {
        return Err("the frame has no size".into());
    }
    Ok(Picture {
        image: render_image(pixels),
        width,
        height,
    })
}

fn load_skin(folder: PathBuf) -> Result<Skin, String> {
    let read = |name: &str| {
        image::open(folder.join(name))
            .map(|picture| picture.into_rgba8())
            .map_err(|error| format!("{name}: {error}"))
    };
    let both = |upright: image::RgbaImage| {
        let turned = image::imageops::rotate270(&upright);
        [render_image(upright), render_image(turned)]
    };
    Ok(Skin {
        frame: both(read(SKIN_FRAME)?),
        mask: both(read(SKIN_MASK)?),
    })
}

impl Phone {
    /// Read the device pictures once; without them the screen stays plain.
    pub(super) fn read_skin(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.hooks.skins.clone() else {
            return;
        };
        let read = cx.background_executor().spawn(async move { load_skin(folder) });
        cx.spawn(async move |this, cx| {
            let skin = read.await;
            let _ = this.update(cx, |this, cx| {
                match skin {
                    Ok(skin) => this.skin = Some(skin),
                    Err(error) => eprintln!("phone: the device pictures were not read: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stop the stream and forget its picture.
    pub(super) fn unwatch(&mut self, cx: &mut App) {
        self.live = None;
        self.reader = None;
        self.sizing = None;
        self.asked_size = None;
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture.image, None);
        }
    }

    /// The size the picture would be drawn at, in the screen's own pixels.
    fn wanted(&self, scale: f32) -> Option<(u32, u32)> {
        let room = self.screen.room();
        let size = (
            (f32::from(room.size.width) * scale).round() as u32,
            (f32::from(room.size.height) * scale).round() as u32,
        );
        (size.0 > 1 && size.1 > 0).then_some(size)
    }

    /// Ask for the picture once the room is known, and again after a resize.
    pub(super) fn size_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(serial), Some((w, h))) =
            (self.watching.clone(), self.wanted(window.scale_factor()))
        else {
            return;
        };
        let Some((was_w, was_h)) = self.asked_size else {
            return self.watch(serial, (w, h), window, cx);
        };
        let off = |was: u32, now: u32| was.abs_diff(now) as f32 / was.max(1) as f32 > OFF;
        if !off(was_w, w) && !off(was_h, h) {
            self.sizing = None;
            return;
        }
        // Frames redraw the tab many times a second: the wait starts again
        // only when the size itself has moved.
        if self.sizing.as_ref().is_some_and(|(target, _)| *target == (w, h)) {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(serial) = this.watching.clone() {
                    this.watch(serial, (w, h), window, cx);
                }
            });
        });
        self.sizing = Some(((w, h), task));
    }

    fn watch(&mut self, serial: String, size: (u32, u32), window: &mut Window, cx: &mut Context<Self>) {
        // The old stream ends before the new one starts; its last picture
        // stays until the first new frame.
        self.live = None;
        self.reader = None;
        self.sizing = None;
        self.asked_size = Some(size);
        let Some(watch) = &self.hooks.watch else {
            self.unavailable = Some("The live phone picture needs the Aurora desktop app.".into());
            cx.notify();
            return;
        };
        // One place for the newest frame: an older one still waiting is lost.
        let (send, frames) = async_channel::bounded::<Vec<u8>>(1);
        match watch(&serial, size.0, size.1, send) {
            Ok(live) => self.live = Some(live),
            Err(reason) => {
                self.unavailable = Some(reason);
                cx.notify();
                return;
            }
        }
        self.unavailable = None;
        self.reader = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(bytes) = frames.recv().await {
                let read = cx
                    .background_executor()
                    .spawn(async move { decode(&bytes) })
                    .await;
                let kept = this.update_in(cx, |this, window, cx| match read {
                    Ok(picture) => {
                        if let Some(old) = this.picture.replace(picture) {
                            // A frame a second left in the atlas fills memory.
                            cx.drop_image(old.image, Some(window));
                        }
                        cx.notify();
                    }
                    Err(error) => eprintln!("phone: {error}"),
                });
                if kept.is_err() {
                    break;
                }
            }
        }));
    }
}
