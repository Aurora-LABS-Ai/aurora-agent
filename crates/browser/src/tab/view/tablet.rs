//! The tablet in the tab: its pictures, kept until the clock or the page's
//! colour changes, and the looks that change them.
use super::BrowserTab;
use crate::tab::devices::{Box2, Device, Layout};
use crate::tab::tablet::{self, OVERHANG};
use gpui_kit::*;
use image::RgbaImage;
use std::sync::Arc;
use std::time::Duration;

/// Pixels to the unit: the tablet's own density.
const SHARP: f32 = 2.;
/// How often the clock and the page's colour are looked at.
const TICK: Duration = Duration::from_secs(20); // theme-exempt: a phone's clock, not motion

#[derive(Clone)]
pub(super) struct Pictures {
    of: ([u8; 3], String),
    frame: Arc<RenderImage>,
    strip: Arc<RenderImage>,
    mask: Arc<RenderImage>,
}

fn shown(mut picture: RgbaImage) -> Arc<RenderImage> {
    // GPUI reads blue, green, red, alpha.
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(picture)]))
}

fn draw(device: &Device, color: [u8; 3], time: String) -> Result<Pictures, String> {
    let (width, height) = ((device.screen.width * SHARP) as u32, (device.screen.height * SHARP) as u32);
    Ok(Pictures {
        frame: shown(tablet::frame(device, SHARP)),
        strip: shown(tablet::status_bar(device, SHARP, color, &time)?),
        mask: shown(tablet::mask(device, width, height)),
        of: (color, time),
    })
}

impl BrowserTab {
    /// Read the page's colour for the status bar, if one is on screen.
    pub(super) fn read_status_color(&mut self, cx: &mut Context<Self>) {
        if self.device.is_none_or(|d| d.status == 0.) {
            return;
        }
        let color = self.web.status_color(cx);
        cx.spawn(async move |tab, cx| {
            let Some(color) = color.await else { return };
            let _ = tab.update(cx, |tab, cx| {
                tab.status_color = color;
                cx.notify();
            });
        })
        .detach();
    }

    /// Look again every little while, for as long as there is a status bar.
    pub(super) fn keep_status(&mut self, cx: &mut Context<Self>) {
        self.read_status_color(cx);
        if self.device.is_none_or(|d| d.status == 0.) {
            self._clock = Task::ready(());
            return;
        }
        self._clock = cx.spawn(async move |tab, cx| loop {
            cx.background_executor().timer(TICK).await;
            let again = tab.update(cx, |tab, cx| {
                tab.read_status_color(cx);
                cx.notify();
            });
            if again.is_err() {
                return;
            }
        });
    }

    /// The tablet around the page: the frame, the status bar, the page under
    /// it, the screen's corners over both.
    pub(super) fn tablet(&mut self, device: &Device, layout: &Layout) -> AnyElement {
        let of = (self.status_color, tablet::clock());
        if self.pictures.as_ref().is_none_or(|p| p.of != of) {
            match draw(device, of.0, of.1) {
                Ok(pictures) => self.pictures = Some(pictures),
                Err(error) => eprintln!("browser: the tablet could not be drawn: {error}"),
            }
        }
        let at = |b: Box2| div().absolute().left(px(b.x)).top(px(b.y)).w(px(b.width)).h(px(b.height));
        let picture = |image: &Arc<RenderImage>| img(ImageSource::Render(image.clone())).size_full();
        let around = OVERHANG * layout.scale;
        let frame = Box2 {
            x: layout.frame.x - around,
            y: layout.frame.y - around,
            width: layout.frame.width + around * 2.,
            height: layout.frame.height + around * 2.,
        };
        let strip = Box2 { height: layout.page.y - layout.screen.y, ..layout.screen };
        let pictures = self.pictures.as_ref();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .children(pictures.map(|p| at(frame).child(picture(&p.frame))))
            .children(pictures.map(|p| at(strip).debug_selector(|| "status-bar".into()).child(picture(&p.strip))))
            .child(at(layout.page).child(self.web.view()))
            .children(pictures.map(|p| at(layout.screen).child(picture(&p.mask))))
            .into_any_element()
    }
}
