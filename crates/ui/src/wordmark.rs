//! The big word on the home screen and on Settings → About, with a light that
//! glides through it.
//!
//! One soft band crosses the letters from left to right as the screen opens, and
//! again after a long rest. The band is drawn in strips two device pixels wide,
//! each a little brighter or darker than the next, so there is no edge in it and
//! no letter lights up as a whole. While it rests nothing is drawn again.

use std::time::{Duration, Instant};

use aurora_theme as theme;
use gpui_kit::*;

/// Half of the band, as a share of the word's width.
const HALF: f32 = 0.3;

pub struct Wordmark {
    /// When this pass of the light began.
    since: Instant,
    _passes: Task<()>,
}

impl Wordmark {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let passes = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(theme::motion::LIGHT_EVERY).await;
            let again = this.update(cx, |mark, cx| {
                mark.since = Instant::now();
                cx.notify();
            });
            if again.is_err() {
                break;
            }
        });
        Self { since: Instant::now(), _passes: passes }
    }
}

/// Where the band's middle is `since` its pass began, as a share of the word's
/// width. It comes from outside the word and leaves it whole; `None` at rest.
fn middle(since: Duration) -> Option<f32> {
    let along = since.as_secs_f32() / theme::motion::LIGHT.as_secs_f32();
    (along < 1.0).then(|| {
        // A sine: no start and no stop to be seen.
        let eased = 0.5 - 0.5 * (std::f32::consts::PI * along).cos();
        -HALF + (1.0 + 2.0 * HALF) * eased
    })
}

/// How bright the light is `away` from the band's middle: 1 there, 0 at its ends.
fn bright(away: f32) -> f32 {
    let part = (away / HALF).abs().min(1.0);
    0.5 + 0.5 * (std::f32::consts::PI * part).cos()
}

const WORD: &str = "aurora";

impl Render for Wordmark {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (since, still, ink) = (self.since, t.reduce_motion, t.color.text);
        let light = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let Some(middle) = middle(since.elapsed()).filter(|_| !still) else {
                    return;
                };
                window.request_animation_frame();
                paint(bounds, middle, ink, window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div().relative().child(WORD).child(light)
    }
}

fn paint(bounds: Bounds<Pixels>, middle: f32, ink: Hsla, window: &mut Window, _: &mut App) {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let run = style.to_run(WORD.len());
    let line = window.text_system().shape_line(WORD.into(), size, &[run], None);
    // As the word under it stands: centred in its line.
    let baseline = bounds.top() + (bounds.size.height - line.ascent - line.descent) / 2.0 + line.ascent;
    let width = f32::from(bounds.size.width);
    let strip = 2.0 / window.scale_factor();
    let first = (((middle - HALF) * width / strip).floor()).max(0.0) as usize;
    let last = (((middle + HALF) * width).min(width) / strip).ceil().max(0.0) as usize;
    for n in first..last {
        let left = n as f32 * strip;
        let strength = bright((left + strip / 2.0) / width - middle);
        if strength < 0.004 {
            continue;
        }
        let mask = Bounds::new(
            point(bounds.left() + px(left), bounds.top()),
            Size { width: px(strip), height: bounds.size.height },
        );
        let color = ink.opacity(strength * theme::opacity::LIGHT);
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            for run in &line.runs {
                let glyphs = run.glyphs.iter().collect::<Vec<_>>();
                for (at, glyph) in glyphs.iter().enumerate() {
                    let from = f32::from(glyph.position.x);
                    let to = glyphs.get(at + 1).map_or(width, |next| f32::from(next.position.x));
                    // A letter may reach a little past its own room.
                    let past = f32::from(size) * 0.05;
                    if left + strip < from - past || left > to + past {
                        continue;
                    }
                    let origin = point(bounds.left() + glyph.position.x, baseline + glyph.position.y);
                    if let Err(error) = window.paint_glyph(origin, run.font_id, glyph.id, size, color) {
                        eprintln!("the light on the big word was not drawn: {error}");
                        return;
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{bright, middle, HALF};
    use aurora_theme as theme;

    #[test]
    fn the_light_crosses_the_whole_word_once_and_then_rests() {
        let at = |part: f32| middle(theme::motion::LIGHT.mul_f32(part));
        assert_eq!(at(0.0), Some(-HALF), "it starts outside the word");
        let passed: Vec<f32> = (0..=99).map(|n| at(n as f32 / 100.0).unwrap()).collect();
        assert!(passed.windows(2).all(|two| two[1] > two[0]));
        assert!(*passed.last().unwrap() > 1.0 + HALF - 0.01, "and leaves it");
        assert_eq!(at(1.0), None);
        assert!(theme::motion::LIGHT_EVERY > theme::motion::LIGHT * 2, "it rests longer than it moves");
    }

    #[test]
    fn the_band_has_no_edge() {
        let seen: Vec<f32> = (-40..=40).map(|n| bright(n as f32 / 100.0)).collect();
        assert_eq!((seen[0], seen[40], seen[80]), (0.0, 1.0, 0.0));
        assert!(seen.windows(2).all(|two| (two[1] - two[0]).abs() < 0.06));
    }
}
