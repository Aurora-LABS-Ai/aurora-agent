//! After a click at the end of the chat the page moves by itself, once and
//! softly: a result that opened below the edge comes into view, and closing it
//! takes the page back down, so no empty room is left over the message box
//! (Alvan's recording, 2026-12-28). A click with its result in view moves
//! nothing. Only a step or thought does this: a card's own title stays under
//! the mouse, however often it is clicked.

use std::time::Instant;

use aurora_theme as theme;

/// What was clicked, until the rows have been laid out with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Clicked {
    /// The step, and the card it stands in.
    Opened(String, Option<String>),
    Closed,
}

/// One move of the page under way.
pub(crate) struct Glide {
    since: Instant,
    /// Downwards through the chat, or back up when negative.
    by: f32,
    gone: f32,
    /// It ends at the chat's end, which is followed again from there.
    pub to_end: bool,
}

impl Glide {
    pub fn new(by: f32, to_end: bool, now: Instant) -> Self {
        Self { since: now, by, gone: 0.0, to_end }
    }

    /// How much further to go in this frame, on whole device pixels, and whether
    /// that was the last of it. `still`: no motion, all at once.
    pub fn step(&mut self, now: Instant, scale: f32, still: bool) -> (f32, bool) {
        let t = if still {
            1.0
        } else {
            now.saturating_duration_since(self.since).as_secs_f32() / theme::motion::GLIDE.as_secs_f32()
        };
        let done = t >= 1.0;
        let whole = |by: f32| (by * scale).round() / scale;
        let there = whole(if done { self.by } else { self.by * theme::motion::STANDARD.at(t) });
        let step = there - self.gone;
        self.gone = there;
        (step, done)
    }
}

/// How far down the page goes to show a result that opened: until its bottom
/// clears the edge, or all the way when the chat ends right behind it. `row` is
/// the top of what was clicked, which never leaves the view. All of it in the
/// window's pixels.
pub(crate) fn to_show(row: f32, result: f32, end: Option<f32>, view: (f32, f32), near: f32) -> f32 {
    let hidden = result - view.1;
    if hidden <= 0.0 {
        return 0.0;
    }
    let wanted = match end.map(|end| end - view.1) {
        Some(rest) if rest >= hidden && rest - hidden <= near => rest,
        _ => hidden,
    };
    wanted.min(row - view.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::{to_show, Glide};
    use std::time::{Duration, Instant};

    #[test]
    fn the_page_goes_as_far_as_it_has_to_and_no_further() {
        let view = (100.0, 900.0);
        assert_eq!(to_show(700.0, 880.0, None, view, 80.0), 0.0, "in view already");
        assert_eq!(to_show(700.0, 1000.0, None, view, 80.0), 100.0);
        // The chat ends a row behind it: to the end, so the row is seen too.
        assert_eq!(to_show(700.0, 1000.0, Some(1050.0), view, 80.0), 150.0);
        assert_eq!(to_show(700.0, 1000.0, Some(3000.0), view, 80.0), 100.0);
        // The clicked row stops at the top.
        assert_eq!(to_show(300.0, 2000.0, None, view, 80.0), 200.0);
    }

    #[test]
    fn it_arrives_exactly_and_never_turns_round() {
        let start = Instant::now();
        let mut glide = Glide::new(-133.3, true, start);
        let mut gone = 0.0;
        for frame in 1..40 {
            let (step, done) = glide.step(start + Duration::from_millis(frame * 16), 1.5, false); // theme-exempt: a test's frames
            assert!(step <= 0.0);
            gone += step;
            if done {
                break;
            }
        }
        // On the nearest device pixel.
        assert!((gone + 133.3).abs() <= 0.34, "{gone}");
        assert_eq!(Glide::new(50.0, false, start).step(start, 1.0, true), (50.0, true));
    }
}
