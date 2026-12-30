//! Native version of SilkPlaceholder.tsx and the pending WallTile edge.
//! Keep one small texture per visible job, not a sequence of full-size images.

use std::sync::Arc;
use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::{canvas, px, rgb, App, Hsla, IntoElement, RenderImage, Styled, Window};
#[cfg(test)]
use gpui_kit::rgba;
use image::{Frame, RgbaImage};

#[derive(Clone, Copy, PartialEq)]
struct Style {
    accent: Hsla,
    line: Hsla,
    info: Hsla,
    radius: f32,
    width: f32,
    height: f32,
    still: bool,
}

struct Silk {
    start: Instant,
    last: Option<(Style, u64, Arc<RenderImage>)>,
}

#[derive(IntoElement)]
pub struct Placeholder(pub gpui_kit::SharedString);

impl gpui_kit::RenderOnce for Placeholder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        surface(self.0, window, cx)
    }
}

pub fn surface(id: impl Into<gpui_kit::ElementId>, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let state = window.use_keyed_state(id, cx, |_, cx| {
        cx.on_release(|silk: &mut Silk, cx| {
            if let Some((_, _, image)) = silk.last.take() {
                cx.drop_image(image, None);
            }
        }).detach();
        Silk { start: Instant::now(), last: None }
    });
    canvas(|_, _, _| (), move |bounds, _, window, cx| {
        if !bounds.intersects(&window.content_mask().bounds) { return; }
        let t = theme::get(cx);
        let style = Style {
            accent: t.color.accent, line: t.color.accent_line, info: t.color.info,
            radius: t.radius.lg.into(), width: bounds.size.width.into(),
            height: bounds.size.height.into(), still: t.reduce_motion || cx.reduce_motion(),
        };
        if !style.still { window.request_animation_frame(); }
        let image = state.update(cx, |silk, cx| {
            let tick = if style.still { 0 } else { silk.start.elapsed().as_millis() as u64 * 30 / 1000 };
            if let Some((old, time, image)) = &silk.last {
                if *old == style && *time == tick { return image.clone(); }
            }
            let pixels = frame(style, tick as f32 / 30.0);
            let image = Arc::new(RenderImage::new(vec![Frame::new(pixels)]));
            if let Some((_, _, old)) = silk.last.replace((style, tick, image.clone())) {
                cx.drop_image(old, Some(window));
            }
            image
        });
        if let Err(error) = window.paint_image(bounds, bounds, px(style.radius).into(), image, 0, false) {
            eprintln!("Could not paint the image placeholder: {error}");
        }
    }).absolute().top_0().left_0().size_full()
}

#[cfg(test)]
#[test]
fn silk_uses_the_tiles_aspect_and_stops_for_reduced_motion() {
    let style = Style {
        accent: rgb(0x3994bc).into(), line: rgba(0x3994bc88).into(), info: rgb(0x55aaff).into(), // theme-exempt: test fixture colour
        radius: 10., width: 200., height: 300., still: false,
    };
    let start = frame(style, 0.);
    let later = frame(style, 4.);
    assert_eq!(later.dimensions(), (107, 160));
    assert!(start != later);
    let still = Style { still: true, ..style };
    assert!(frame(still, 0.) == frame(still, 4.));
    assert_eq!(frame(Style { height: 200., ..style }, 4.).dimensions(), (160, 160));
}

fn ramp(value: f32, start: f32, end: f32) -> f32 {
    ((value - start) / (end - start)).clamp(0., 1.)
}

fn frame(s: Style, seconds: f32) -> RgbaImage {
    // silk-color.ts: only the hue follows the accent. Saturation and
    // lightness come from the reference #7298bb.
    let reference = Hsla::from(rgb(0x7298bb)); // theme-exempt: silk shader hue reference
    let base = Hsla { h: s.accent.h, ..reference }.to_rgb(); // theme-exempt: shader rgb conversion
    let (line, info) = (s.line.to_rgb(), s.info.to_rgb()); // theme-exempt: shader rgb conversion
    let scale = (160.0 / s.width.max(s.height)).min(1.0);
    let w = (s.width * scale).round().max(2.) as u32;
    let h = (s.height * scale).round().max(2.) as u32;
    let (sin, cos) = 2.33_f32.sin_cos();
    let time = if s.still { 0.0 } else { seconds };
    let offset = time * 1.9;
    let fade = if s.still { 1. } else { 1. - (1. - ramp(time, 0., 3.)).powi(3) };
    let r = s.radius.min(s.width.min(s.height) / 2.);
    RgbaImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32 + 0.5, h as f32 - y as f32 - 0.5);
        let (u, v) = (x / w as f32, y / h as f32);
        // GLSL mat2 is column-major; the source scales both before and after rotation.
        let a = (cos * u + sin * v) * 1.21;
        let b = (cos * v - sin * u) * 1.21 + 0.03 * (8. * a - offset).sin();
        let wave = 5. * (a + b + (3. * a + 5. * b).cos() + 0.02 * offset)
            + (20. * (a + b - 0.1 * offset)).sin();
        let pattern = 0.6 + 0.4 * wave.sin();
        let e = std::f32::consts::E;
        let grain = (e * (e*x).sin() * e * (e*y).sin() * (1.+x)).rem_euclid(1.) * 0.18;
        let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * std::f32::consts::SQRT_2;
        let radial = 0.4 * ramp(d, 0.2, 0.65) + 0.5 * ramp(d, 0.65, 1.);
        let vertical = 0.3 * ramp(v, 0.3, 0.) + 0.2 * ramp(v, 0.7, 1.);
        let shade = (1. - fade * (radial + vertical - radial * vertical))
            * (1. - 0.68 * ramp(v * s.height, 44., 0.));

        // Two opposing highlights travel inside the rounded edge every 3.2s.
        let (dx, dy) = ((u - 0.5) * s.width, (v - 0.5) * s.height);
        let qx = dx.abs() - s.width / 2. + r;
        let qy = dy.abs() - s.height / 2. + r;
        let inset = r - qx.max(qy).min(0.) - qx.max(0.).hypot(qy.max(0.));
        let mut alpha = 0.;
        let mut tip = 0.;
        if inset < 1.5 + 0.5 / scale {
            let angle = (dx.atan2(dy).to_degrees() - time * 360. / 3.2).rem_euclid(180.);
            tip = ramp(angle, 55., 80.);
            alpha = (line.a * ramp(angle, 0., 55.) * (1.-tip) + info.a * tip)
                * ramp(angle, 110., 80.) * ((1.5-inset)*scale + 0.5).clamp(0., 1.);
        }
        let channel = |c: f32, lo: f32, hi: f32| {
            let silk = (c * pattern - grain).max(0.) * shade;
            (255. * (silk * (1.-alpha) + (lo + (hi-lo)*tip) * alpha)) as u8
        };
        // GPUI's RenderImage consumes BGRA, just like gallery thumbnails.
        image::Rgba([channel(base.b, line.b, info.b), channel(base.g, line.g, info.g),
            channel(base.r, line.r, info.r), 255])
    })
}
