//! How streamed reply text comes on screen (Preferences → Transcript → Text
//! streaming). Today's `useSmoothReveal.ts` and `steady-reveal.ts`: the model's
//! words arrive in bursts, and showing each burst as it lands makes the reply
//! lurch.
//!
//! - `Eased` (the default) closes a share of what is left every frame.
//! - `Steady` plays the stream back a fifth of a second late, at the rate it
//!   came in.
//! - `Instant` shows every word the moment it lands.

use std::time::Duration;

/// The saved choice (`transcriptTextPace`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextPace {
    #[default]
    Eased,
    Steady,
    Instant,
}

/// Share of the gap closed in one 60 fps frame.
const CATCH_UP: f64 = 0.2;
const FRAME_MS: f64 = 1000.0 / 60.0;
/// A longer hole between frames is not made up at once.
const MAX_FRAME_MS: f64 = 100.0;
/// How far behind the stream `Steady` runs.
const STEADY_DELAY_MS: f64 = 200.0;

/// Characters to add this frame: by the time that passed, never by the frame
/// count, so a slow machine reads at the same speed.
fn advance(remaining: usize, elapsed_ms: f64) -> usize {
    if remaining == 0 {
        return 0;
    }
    let frames = elapsed_ms.clamp(0.0, MAX_FRAME_MS) / FRAME_MS;
    let fraction = 1.0 - (1.0 - CATCH_UP).powf(frames);
    // Two letters a frame at least, so the tail ends; by time too, or frames
    // drawn close together would race through it.
    let least = ((frames * 2.0).round() as usize).min(remaining);
    ((remaining as f64 * fraction).round() as usize).clamp(least, remaining)
}

/// One reply's text being written, measured in bytes and cut between letters.
#[derive(Debug)]
pub struct Reveal {
    pub id: String,
    pace: TextPace,
    shown: usize,
    target: usize,
    /// (when this length is due, length), oldest first. `Steady` only.
    samples: Vec<(f64, usize)>,
    last_frame: Option<Duration>,
}

impl Reveal {
    /// `seen` is what is already on screen: a chat joined part way through does
    /// not write its reply out again.
    pub fn new(id: impl Into<String>, pace: TextPace, seen: usize, now: Duration) -> Self {
        Self {
            id: id.into(),
            pace,
            shown: seen,
            target: seen,
            samples: vec![(ms(now) - STEADY_DELAY_MS, seen)],
            last_frame: None,
        }
    }

    /// The reply is now `len` bytes long.
    pub fn arrived(&mut self, len: usize, now: Duration) {
        // A shorter reply was written again (a dropped connection).
        if len < self.shown {
            self.shown = 0;
            self.samples = vec![(ms(now) - STEADY_DELAY_MS, 0)];
        }
        self.target = len;
        if self.pace == TextPace::Instant {
            self.shown = len;
        }
        if self.pace != TextPace::Steady {
            return;
        }
        let now = ms(now);
        let Some(&(at, last)) = self.samples.last() else {
            return;
        };
        if len <= last {
            return;
        }
        // After a pause the burst starts from now, not from before it.
        if at < now - STEADY_DELAY_MS {
            self.samples.push((now - STEADY_DELAY_MS, last));
        }
        self.samples.push((now, len));
    }

    pub fn done(&self) -> bool {
        self.shown >= self.target
    }

    /// The bytes of `text` to draw, ending between two letters.
    pub fn cut<'a>(&self, text: &'a str) -> &'a str {
        let mut end = self.shown.min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        &text[..end]
    }

    /// One frame. `true` when more of the reply is now shown.
    pub fn frame(&mut self, now: Duration) -> bool {
        let before = self.shown;
        match self.pace {
            TextPace::Instant => self.shown = self.target,
            TextPace::Eased => {
                let elapsed = self
                    .last_frame
                    .map_or(FRAME_MS, |last| ms(now.saturating_sub(last)));
                let more = advance(self.target.saturating_sub(self.shown), elapsed);
                if more == 0 {
                    // Too soon for a letter: the time is kept for the next.
                    return false;
                }
                self.shown += more;
            }
            TextPace::Steady => {
                let at = ms(now) - STEADY_DELAY_MS;
                // Samples wholly in the past are dropped.
                let past = self.samples.iter().skip(1).take_while(|s| s.0 <= at).count();
                self.samples.drain(..past);
                let from = self.samples[0];
                let due = match self.samples.get(1) {
                    Some(&to) if at > from.0 => {
                        let part = (at - from.0) / (to.0 - from.0);
                        from.1 + ((to.1 - from.1) as f64 * part) as usize
                    }
                    _ => from.1,
                };
                // Never backwards, and never past what has come.
                self.shown = due.max(self.shown).min(self.target);
            }
        }
        self.last_frame = (!self.done()).then_some(now);
        self.shown != before
    }
}

fn ms(at: Duration) -> f64 {
    at.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn after(reveal: &mut Reveal, frames: u64, every: u64) -> usize {
        for n in 1..=frames {
            reveal.frame(at(n * every));
        }
        reveal.shown
    }

    #[test]
    fn eased_reads_at_one_speed_whatever_the_frame_rate() {
        let mut fast = Reveal::new("a", TextPace::Eased, 0, at(0));
        let mut slow = Reveal::new("a", TextPace::Eased, 0, at(0));
        fast.arrived(1000, at(0));
        slow.arrived(1000, at(0));
        // A quarter second: 15 frames at 60, 7 at 30 (and one first frame).
        let (fast, slow) = (after(&mut fast, 16, 16), after(&mut slow, 8, 33));
        assert!(fast.abs_diff(slow) < 40, "{fast} {slow}");
        assert!(fast > 900 && fast < 1000, "{fast}");
    }

    #[test]
    fn eased_finishes_and_never_passes_the_end() {
        let mut reveal = Reveal::new("a", TextPace::Eased, 0, at(0));
        reveal.arrived(37, at(0));
        assert_eq!(after(&mut reveal, 60, 16), 37);
        assert!(reveal.done());
    }

    #[test]
    fn steady_spreads_a_burst_over_the_pause_before_it() {
        let mut reveal = Reveal::new("a", TextPace::Steady, 0, at(0));
        reveal.arrived(100, at(100));
        reveal.frame(at(100));
        let early = reveal.shown;
        reveal.frame(at(250));
        let middle = reveal.shown;
        reveal.frame(at(300));
        assert!(early < middle && middle < 100, "{early} {middle}");
        assert_eq!(reveal.shown, 100);
    }

    #[test]
    fn instant_and_a_chat_joined_late_show_what_is_there() {
        let mut reveal = Reveal::new("a", TextPace::Instant, 0, at(0));
        reveal.arrived(50, at(0));
        assert!(reveal.done());
        let joined = Reveal::new("a", TextPace::Eased, 80, at(0));
        assert!(joined.done());
    }

    #[test]
    fn a_letter_is_never_cut_in_half() {
        let mut reveal = Reveal::new("a", TextPace::Eased, 0, at(0));
        let text = "héllo wörld";
        reveal.arrived(text.len(), at(0));
        for n in 1..20 {
            reveal.frame(at(n * 16));
            assert!(text.starts_with(reveal.cut(text)));
        }
        assert_eq!(reveal.cut(text), text);
    }

    #[test]
    fn a_reply_written_again_starts_over() {
        let mut reveal = Reveal::new("a", TextPace::Eased, 40, at(0));
        reveal.arrived(10, at(0));
        assert_eq!(reveal.shown, 0);
    }
}
