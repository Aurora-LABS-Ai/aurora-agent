//! The face of the suggestion drum: words on a wheel, seen through a slot. The
//! row in front is flat; the ones above and below lean back over the edge and
//! fade, and a turn rolls them past, as today's does with CSS.
//!
//! GPUI has no way to tilt text. So each strip of the slot, one device pixel
//! tall, asks which part of the wheel it sees and draws that part of the words
//! there: near the middle one to one, towards the edges more and more of the
//! wheel in the same height, which is what leaning back looks like.

use std::rc::Rc;
use std::time::{Duration, Instant};

use aurora_theme as theme;
use gpui_kit::{
    canvas, div, linear_color_stop, linear_gradient, point, px, size, App, Bounds, ContentMask,
    Hsla, IntoElement, ParentElement as _, Pixels, ShapedLine, SharedString, Styled as _,
    TextAlign, TextRun, Window,
};

/// How much of the slot fades at its top and at its bottom, as today.
const FADE: f32 = 0.34;
/// How strong a row beside the one in front is.
const BESIDE: f32 = 0.45;

/// A wheel that rests on a row or rolls to it. Rows are counted on, not round:
/// turning past the last goes on to the first in the same direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wheel {
    from: f32,
    to: i32,
    since: Option<Instant>,
}

/// One turn of a row.
const ROLL: Duration = theme::motion::SLOW;

impl Wheel {
    /// Where it stands, in rows.
    pub fn at(&self, now: Instant) -> f32 {
        let Some(since) = self.since else { return self.to as f32 };
        let t = now.saturating_duration_since(since).as_secs_f32() / ROLL.as_secs_f32();
        self.from + (self.to as f32 - self.from) * theme::motion::OUT.at(t)
    }

    pub fn rolling(&self, now: Instant) -> bool {
        self.since.is_some_and(|since| now.saturating_duration_since(since) < ROLL)
    }

    /// A row on (`1`) or back (`-1`), from wherever it is now.
    pub fn turn(&mut self, by: i32, still: bool, now: Instant) {
        self.from = self.at(now);
        self.to += by;
        self.since = (!still).then_some(now);
    }

    pub fn front(&self, count: usize) -> usize {
        self.to.rem_euclid(count.max(1) as i32) as usize
    }
}

/// A piece of the slot that shows one row, shifted as a whole. In device pixels
/// from the slot's top; `shift` from where the row would stand in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Strip {
    row: i32,
    top: i32,
    bottom: i32,
    shift: i32,
}

/// What each strip of a slot `tall` device pixels high sees of a wheel with
/// rows `pitch` apart that stands at `at`.
fn strips(tall: i32, pitch: f32, at: f32) -> Vec<Strip> {
    let half = tall as f32 / 2.0;
    // Just larger than the slot: its edges are nearly at the wheel's rim.
    let radius = half * 1.12;
    let mut out: Vec<Strip> = Vec::new();
    for line in 0..tall {
        let y = line as f32 + 0.5 - half;
        let around = radius * (y / radius).asin();
        let on_wheel = at * pitch + around;
        let row = (on_wheel / pitch).round();
        let shift = (y - (on_wheel - row * pitch)).round() as i32;
        let row = row as i32;
        match out.last_mut() {
            Some(last) if last.row == row && last.shift == shift => last.bottom = line + 1,
            _ => out.push(Strip { row, top: line, bottom: line + 1, shift }),
        }
    }
    out
}

/// Which reply stands on a row; `None` where the wheel has a gap. Two replies
/// have one neighbour each, below, and one has none.
fn reply_on(row: i32, at: f32, count: usize) -> Option<usize> {
    let away = row as f32 - at;
    let shown = match count {
        0 => false,
        1 => away.abs() < 0.5,
        2 => away > -0.99,
        _ => true,
    };
    shown.then(|| row.rem_euclid(count as i32) as usize)
}

/// `words` shaped, cut with an ellipsis where they pass `most`.
fn shaped(words: &SharedString, color: Hsla, most: Pixels, window: &mut Window) -> ShapedLine {
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let shape = |text: SharedString| {
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text, font_size, &[run], None)
    };
    let whole = shape(words.clone());
    if whole.width() <= most {
        return whole;
    }
    let ends: Vec<usize> = words.char_indices().map(|(at, _)| at).collect();
    let (mut fits, mut over) = (0, ends.len());
    while over - fits > 1 {
        let middle = (fits + over) / 2;
        let cut = format!("{}\u{2026}", words[..ends[middle]].trim_end());
        if shape(cut.into()).width() <= most {
            fits = middle;
        } else {
            over = middle;
        }
    }
    shape(format!("{}\u{2026}", words[..ends[fits]].trim_end()).into())
}

/// The wheel in its slot. `ink` is the front row's colour, `ground` what the
/// slot stands on, `room` what is kept free at the left and the right.
pub(crate) fn face(
    replies: Rc<Vec<SharedString>>,
    wheel: Wheel,
    pitch: Pixels,
    ink: Hsla,
    ground: Hsla,
    room: (Pixels, Pixels),
) -> impl IntoElement {
    let words = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
            let now = Instant::now();
            let (scale, at) = (window.scale_factor(), wheel.at(now));
            let most = bounds.size.width - room.0 - room.1;
            let line = pitch;
            let top = (f32::from(bounds.top()) * scale).round();
            let tall = (f32::from(bounds.size.height) * scale).round() as i32;
            // Where a row stands in the middle of the slot, on whole pixels.
            let middle = (top + (tall as f32 - f32::from(line) * scale) / 2.0).round();
            let mut lines: Vec<(i32, Option<ShapedLine>)> = Vec::new();
            for strip in strips(tall, f32::from(pitch) * scale, at) {
                if !lines.iter().any(|(row, _)| *row == strip.row) {
                    let away = (strip.row as f32 - at).abs().min(1.0);
                    let color = ink.opacity(1.0 - (1.0 - BESIDE) * away);
                    let line = reply_on(strip.row, at, replies.len())
                        .map(|reply| shaped(&replies[reply], color, most, window));
                    lines.push((strip.row, line));
                }
                let Some((_, Some(words))) = lines.iter().find(|(row, _)| *row == strip.row) else {
                    continue;
                };
                let edge = |line: i32| px((top + line as f32) / scale);
                let mask = Bounds::new(
                    point(bounds.left(), edge(strip.top)),
                    size(bounds.size.width - room.1, edge(strip.bottom) - edge(strip.top)),
                );
                let origin = point(bounds.left() + room.0, px((middle + strip.shift as f32) / scale));
                window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                    if let Err(error) = words.paint(origin, line, TextAlign::Left, None, window, cx) {
                        eprintln!("composer: the suggestions were not drawn: {error}");
                    }
                });
            }
            if wheel.rolling(now) {
                window.request_animation_frame();
            }
        },
    )
    .absolute()
    .size_full();
    let fade = |angle: f32| {
        div().absolute().left_0().right_0().h(gpui_kit::relative(FADE)).bg(linear_gradient(
            angle,
            linear_color_stop(ground, 0.0),
            linear_color_stop(ground.opacity(0.0), 1.0),
        ))
    };
    div().absolute().inset_0().child(words).child(fade(180.0).top_0()).child(fade(0.0).bottom_0())
}

#[cfg(test)]
mod tests {
    use super::{reply_on, strips, Wheel, ROLL};
    use std::time::Instant;

    /// How many pixels of the slot a row gets.
    fn seen(strips: &[super::Strip], row: i32) -> i32 {
        strips.iter().filter(|s| s.row == row).map(|s| s.bottom - s.top).sum()
    }

    #[test]
    fn the_front_row_is_flat_and_the_others_lean_back() {
        let at_rest = strips(95, 42.0, 5.0);
        // The words of the front row stand in one piece, where they belong.
        let front = at_rest.iter().find(|s| s.top <= 47 && s.bottom > 47).unwrap();
        assert_eq!((front.row, front.shift), (5, 0));
        assert!(front.bottom - front.top >= 22, "{front:?}");
        // The same above and below, and squashed.
        assert_eq!(seen(&at_rest, 4), seen(&at_rest, 6));
        assert!((20..34).contains(&seen(&at_rest, 6)), "{}", seen(&at_rest, 6));
        // Nothing of the slot is left out or drawn twice.
        assert_eq!(at_rest.iter().map(|s| s.bottom - s.top).sum::<i32>(), 95);
        assert!(at_rest.windows(2).all(|pair| pair[0].bottom == pair[1].top));
        // Half way through a turn two rows share the middle.
        let turning = strips(95, 42.0, 5.5);
        assert!((seen(&turning, 5) - seen(&turning, 6)).abs() <= 1);
    }

    #[test]
    fn it_rolls_on_from_where_it_is_and_round_past_the_last() {
        let now = Instant::now();
        let mut wheel = Wheel::default();
        wheel.turn(1, false, now);
        let half = wheel.at(now + ROLL / 2);
        assert!(half > 0.0 && half < 1.0 && wheel.rolling(now + ROLL / 2));
        wheel.turn(1, false, now + ROLL / 2);
        assert_eq!(wheel.at(now + ROLL / 2), half);
        assert_eq!(wheel.at(now + ROLL * 2), 2.0);
        wheel.turn(1, true, now + ROLL * 2);
        assert_eq!((wheel.front(3), wheel.at(now + ROLL * 2)), (0, 3.0));
        let mut back = Wheel::default();
        back.turn(-1, true, now);
        assert_eq!(back.front(4), 3);
    }

    #[test]
    fn two_replies_have_one_neighbour_and_one_has_none() {
        assert_eq!([-1, 0, 1].map(|row| reply_on(row, 0.0, 1)), [None, Some(0), None]);
        assert_eq!([-1, 0, 1].map(|row| reply_on(row, 0.0, 2)), [None, Some(0), Some(1)]);
        assert_eq!([-1, 0, 1].map(|row| reply_on(row, 0.0, 4)), [Some(3), Some(0), Some(1)]);
    }
}
