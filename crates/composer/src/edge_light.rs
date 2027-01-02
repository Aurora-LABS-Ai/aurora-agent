//! A light on the message box's own line while a prompt is refined (Alvan's
//! pick, 2027-01-02). It sets out from the corner with the button, goes round at
//! one pace with its tail behind it, and fades when the words are there.
//!
//! A view of its own, so the box is not drawn again for every step of it. The
//! line is the box's border drawn once more in small pieces, each as bright as
//! the light is there.

use std::time::Instant;

use aurora_theme::{self as theme, motion, stroke};
use gpui_kit::{
    canvas, point, px, quad, transparent_black, BorderStyle, Bounds, ContentMask, Context, Hsla, IntoElement, Pixels,
    Render, Styled as _, Window,
};

/// How much of the way round is lit behind the head, and how soon before it.
const TAIL: f32 = 0.34;
const FRONT: f32 = 0.012;
/// A piece of a straight side, and of a corner, in pixels.
const SIDE: f32 = 6.0;
const CORNER: f32 = 2.0;

#[derive(Default)]
pub(crate) struct EdgeLight {
    since: Option<Instant>,
    /// On its way out since then.
    leaving: Option<Instant>,
}

impl EdgeLight {
    pub fn run(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            (self.since, self.leaving) = (Some(Instant::now()), None);
        } else if self.since.is_some() && self.leaving.is_none() {
            self.leaving = Some(Instant::now());
        } else {
            return;
        }
        cx.notify();
    }
}

/// A size and corner, to find places on its edge.
#[derive(Clone, Copy)]
struct Edge {
    width: f32,
    height: f32,
    radius: f32,
}

impl Edge {
    /// How far round the edge the point nearest to `x`, `y` is: clockwise from
    /// the top left, where the top side begins; the whole way is 1.
    fn along(self, x: f32, y: f32) -> f32 {
        let Self { width, height, radius } = self;
        let (across, down) = (width - 2.0 * radius, height - 2.0 * radius);
        let bend = std::f32::consts::FRAC_PI_2 * radius;
        let whole = 2.0 * (across + down) + 4.0 * bend;
        // Part of a quarter turn, from the side before the corner.
        let turn = |from: f32, to: f32| from.max(0.0).atan2(to.max(0.0)) / std::f32::consts::FRAC_PI_2 * bend;
        let (left, right) = (x < radius, x > width - radius);
        let (top, bottom) = (y < radius, y > height - radius);
        let far = (x - (width - radius), y - (height - radius));
        let near = (radius - x, radius - y);
        let at = match (left, right, top, bottom) {
            (_, true, true, _) => across + turn(far.0, near.1),
            (_, true, _, true) => across + bend + down + turn(far.1, far.0),
            (true, _, _, true) => 2.0 * across + 2.0 * bend + down + turn(near.0, far.1),
            (true, _, true, _) => 2.0 * (across + down) + 3.0 * bend + turn(near.1, near.0),
            (_, true, _, _) => across + bend + (y - radius),
            (true, _, _, _) => 2.0 * across + 3.0 * bend + down + (height - radius - y),
            _ if y < height / 2.0 => x - radius,
            _ => across + 2.0 * bend + down + (width - radius - x),
        };
        at / whole
    }

    /// The pieces that cover the line, as left, top, right, bottom.
    fn pieces(self, line: f32) -> Vec<[f32; 4]> {
        let Self { width, height, radius } = self;
        let mut all = Vec::new();
        let mut side = |from: f32, to: f32, piece: &dyn Fn(f32, f32) -> [[f32; 4]; 2]| {
            let mut at = from;
            while at < to {
                let next = (at + SIDE).min(to);
                all.extend(piece(at, next));
                at = next;
            }
        };
        side(radius, width - radius, &|a, b| [[a, 0.0, b, line], [a, height - line, b, height]]);
        side(radius, height - radius, &|a, b| [[0.0, a, line, b], [width - line, a, width, b]]);
        let count = (radius / CORNER).ceil() as usize;
        for row in 0..count {
            for column in 0..count {
                let (x, y) = (column as f32 * CORNER, row as f32 * CORNER);
                let (to_x, to_y) = ((x + CORNER).min(radius), (y + CORNER).min(radius));
                let away = (radius - (x + to_x) / 2.0).hypot(radius - (y + to_y) / 2.0);
                // Only those the line goes through.
                if (away - radius).abs() > line + CORNER {
                    continue;
                }
                all.extend([
                    [x, y, to_x, to_y],
                    [width - to_x, y, width - x, to_y],
                    [x, height - to_y, to_x, height - y],
                    [width - to_x, height - to_y, width - x, height - y],
                ]);
            }
        }
        all
    }
}

/// How bright the line is `behind` the head, as a share of the way round.
fn bright(behind: f32) -> f32 {
    let behind = behind.rem_euclid(1.0);
    if behind > 1.0 - FRONT {
        return (behind - (1.0 - FRONT)) / FRONT;
    }
    (1.0 - behind / TAIL).max(0.0).powi(2)
}

fn paint(bounds: Bounds<Pixels>, radius: Pixels, head: f32, here: f32, colors: (Hsla, Hsla), window: &mut Window) {
    let scale = window.scale_factor();
    // Whole pixels of the screen, so no two pieces share one.
    let whole = |at: Pixels, by: f32| px(((f32::from(at) + by) * scale).round() / scale);
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let radius = f32::from(radius).min(width / 2.0).min(height / 2.0);
    let edge = Edge { width, height, radius };
    let (line, tip) = colors;
    for [left, top, right, bottom] in edge.pieces(f32::from(stroke::HAIRLINE) * 2.0) {
        let light = bright(head - edge.along((left + right) / 2.0, (top + bottom) / 2.0));
        if light * here < 0.004 {
            continue;
        }
        let mask = Bounds::from_corners(
            point(whole(bounds.left(), left), whole(bounds.top(), top)),
            point(whole(bounds.left(), right), whole(bounds.top(), bottom)),
        );
        // The colour of the line, and lighter toward the head.
        let color = line.blend(tip.opacity(light)).opacity(light * here);
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            window.paint_quad(border(bounds, px(radius), color));
        });
    }
}

fn border(bounds: Bounds<Pixels>, radius: Pixels, color: Hsla) -> gpui_kit::PaintQuad {
    quad(bounds, radius, transparent_black(), stroke::HAIRLINE, color, BorderStyle::default())
}

impl Render for EdgeLight {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (radius, still) = (t.radius.composer, t.reduce_motion);
        let colors = (t.color.accent, t.color.info);
        let (since, leaving) = (self.since, self.leaving);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let Some(since) = since else { return };
                let part = |from: Instant| (from.elapsed().as_secs_f32() / motion::SLOW.as_secs_f32()).min(1.0);
                if still {
                    // Without motion the whole line has the colour instead.
                    if leaving.is_none() {
                        window.paint_quad(border(bounds, radius, colors.0));
                    }
                    return;
                }
                let here = part(since) * (1.0 - leaving.map_or(0.0, part));
                if leaving.is_some() && here <= 0.0 {
                    return;
                }
                window.request_animation_frame();
                // Half way round from the top left is the corner with the button.
                let head = 0.5 + since.elapsed().as_secs_f32() / motion::ROUND.as_secs_f32();
                paint(bounds, radius, head, here, colors, window);
            },
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::{bright, Edge};

    #[test]
    fn the_way_round_has_no_gap_at_a_corner() {
        let edge = Edge { width: 400.0, height: 120.0, radius: 18.0 };
        // Clockwise, a little inside the line.
        let corner = |x: f32, y: f32, from: f32| {
            (0..=9).map(move |n| {
                let turn = (from + n as f32 * 10.0).to_radians();
                (x + 17.5 * turn.sin(), y - 17.5 * turn.cos())
            })
        };
        let mut way: Vec<(f32, f32)> = (18..=382).map(|x| (x as f32, 0.5)).collect();
        way.extend(corner(382.0, 18.0, 0.0));
        way.extend((18..=102).map(|y| (399.5, y as f32)));
        way.extend(corner(382.0, 102.0, 90.0));
        way.extend((18..=382).rev().map(|x| (x as f32, 119.5)));
        way.extend(corner(18.0, 102.0, 180.0));
        way.extend((18..=102).rev().map(|y| (0.5, y as f32)));
        way.extend(corner(18.0, 18.0, 270.0).take(9));
        let places: Vec<f32> = way.iter().map(|(x, y)| edge.along(*x, *y)).collect();
        assert!(places[0].abs() < 0.001 && *places.last().unwrap() > 0.99, "{places:?}");
        for (pair, at) in places.windows(2).zip(&way) {
            let step = pair[1] - pair[0];
            assert!((-0.0001..0.006).contains(&step), "{step} at {at:?}");
        }
    }

    #[test]
    fn the_head_is_brightest_and_the_way_before_it_dark() {
        assert!(bright(0.0) > 0.99 && bright(0.1) < bright(0.05));
        assert_eq!((bright(0.5), bright(-0.05)), (0.0, 0.0));
    }
}
