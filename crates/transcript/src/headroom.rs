//! The question at the top of the chat, from the reader's side (Alvan,
//! 2027-01-02, after he had asked for it four times):
//!
//! - the reader scrolls up: it comes, to say what this answer is about;
//! - the reader scrolls down, or is at the end of the chat: it leaves;
//! - anything else does nothing: a message that waits, a question box that
//!   opens, a turn that ends, a card that folds, words that arrive, a window of
//!   another size.
//!
//! So only [`Headroom::hand`] can bring it, and it is told what the hand did,
//! never where the page is. That was the fault: how far the page stands was
//! read and compared, and a list that measures its rows again says "at the
//! top" for a moment. Pure; the view draws what this decides.

/// Down by the hand, added up, before it leaves.
pub const HIDE_AFTER: f32 = 24.0;
/// Up by the hand before it comes.
pub const SHOW_AFTER: f32 = 8.0;

/// Where the top edge stands against the question's own place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The question is wholly in view, or there is none above: nothing pins.
    InView,
    /// Its place is partly above the edge.
    Partly,
    /// Its place is wholly above the edge.
    Past,
}

/// What the pinned copy does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    /// Over the reply, at the top.
    Pinned,
    /// Not drawn: the question's own place is what shows, or it is away.
    Away,
}

/// A chat just opened, or a new question, starts with it away.
#[derive(Debug, Default)]
pub struct Headroom {
    wanted: bool,
    down: f32,
    up: f32,
    /// It was pinned on the last look.
    pinned: bool,
}

impl Headroom {
    /// Another chat, or a new question on its way up.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The reader is at the end of the chat: it leaves.
    pub fn at_the_end(&mut self) {
        (self.wanted, self.down, self.up) = (false, 0.0, 0.0);
    }

    /// The reader's own hand moved the page by `delta` (positive is down).
    pub fn hand(&mut self, delta: f32) {
        if delta > 0.0 {
            (self.down, self.up) = (self.down + delta, 0.0);
        } else {
            (self.up, self.down) = (self.up - delta, 0.0);
        }
        if self.up >= SHOW_AFTER {
            self.wanted = true;
        } else if self.down >= HIDE_AFTER {
            self.wanted = false;
        }
    }

    /// Look at where the question is and say what is drawn.
    pub fn look(&mut self, place: Place) -> Pin {
        self.pinned = match place {
            Place::InView => false,
            // Going down off it, it stays until its own place is past: leaving
            // sooner would show the room it left.
            Place::Partly => self.wanted || self.pinned,
            Place::Past => self.wanted,
        };
        if self.pinned { Pin::Pinned } else { Pin::Away }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hand_going_up_brings_it() {
        let mut head = Headroom::default();
        for place in [Place::Past, Place::InView, Place::Past, Place::Partly, Place::Past] {
            assert_eq!(head.look(place), Pin::Away, "the page moved by itself: {place:?}");
        }
        head.hand(-5.0);
        assert_eq!(head.look(Place::Past), Pin::Away, "a nudge");
        head.hand(-5.0);
        assert_eq!(head.look(Place::Past), Pin::Pinned);
    }

    #[test]
    fn down_by_the_hand_or_the_end_takes_it_away() {
        let mut head = Headroom::default();
        head.hand(-40.0);
        head.hand(10.0);
        assert_eq!(head.look(Place::Past), Pin::Pinned);
        head.hand(20.0);
        assert_eq!(head.look(Place::Partly), Pin::Pinned, "its own place is not past yet");
        assert_eq!(head.look(Place::Past), Pin::Away);
        head.hand(-40.0);
        head.at_the_end();
        assert_eq!(head.look(Place::Past), Pin::Away);
        // A little up from before the end does not count toward the next.
        head.hand(-5.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
    }
}
