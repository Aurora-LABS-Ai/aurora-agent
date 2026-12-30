//! The question pinned at the top of the chat (`useQuestionHeadroom.ts`): it
//! slides away as the view moves down and comes back only when the reader
//! scrolls up. Pure; the view draws what this decides.
//!
//! The rules, as decided for today's window:
//! - a new question is shown, a chat just opened starts with it away;
//! - down counts for the reader and for a running reply being followed, up
//!   only for the reader: a fold or a resize is not travel;
//! - turn end changes nothing;
//! - it leaves only once its own place is fully past the edge, so sliding it
//!   away shows the reply under it and never the room it left;
//! - partly past, having been away, it is drawn in its own place: the page
//!   moving under the view must not pin it over the reply.

/// Downward travel, accumulated, before the question leaves.
pub const HIDE_AFTER: f32 = 24.0;
/// Upward travel before it comes back.
pub const SHOW_AFTER: f32 = 8.0;

/// Where the top edge stands against the pinned question's own place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The question is wholly in view, or there is none above: nothing pins.
    InView,
    /// Its place is partly above the edge.
    Partly,
    /// Its place is wholly above the edge.
    Past,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Shown,
    Hidden,
}

/// What the pinned copy does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    /// Over the reply, at the top.
    Pinned,
    /// Not drawn: the question's own place is what shows, or it is away.
    Away,
}

#[derive(Debug)]
pub struct Headroom {
    state: State,
    down: f32,
    up: f32,
    /// It was away on the last look, so the page moving does not pin it.
    was_away: bool,
}

impl Default for Headroom {
    fn default() -> Self {
        // A chat being opened is not the reader scrolling up.
        Self {
            state: State::Hidden,
            down: 0.0,
            up: 0.0,
            was_away: true,
        }
    }
}

impl Headroom {
    /// A new question (`Shown`) or a chat just opened (`Hidden`).
    pub fn reset(&mut self, state: State) {
        self.state = state;
        self.down = 0.0;
        self.up = 0.0;
        self.was_away = state == State::Hidden;
    }

    /// The view moved by `delta` (positive is down). `reader`: they moved it;
    /// `streaming`: a reply is being written and followed; `top`: how far the
    /// chat is scrolled now.
    pub fn travel(&mut self, delta: f32, reader: bool, streaming: bool, top: f32) {
        if delta != 0.0 && (reader || (delta > 0.0 && streaming)) {
            if delta > 0.0 {
                self.down += delta;
                self.up = 0.0;
            } else {
                self.up -= delta;
                self.down = 0.0;
            }
        }
        let next = if top <= 0.0 || self.up >= SHOW_AFTER {
            State::Shown
        } else if self.down >= HIDE_AFTER {
            State::Hidden
        } else {
            self.state
        };
        if next != self.state {
            self.state = next;
            self.down = 0.0;
            self.up = 0.0;
        }
    }

    /// Look at where the question is and say what is drawn.
    pub fn look(&mut self, place: Place) -> Pin {
        let pin = match place {
            Place::InView => Pin::Away,
            Place::Past if self.state == State::Shown => Pin::Pinned,
            Place::Past => Pin::Away,
            // Pinned as the reader scrolls down off it; in place if it had
            // already gone and the page brought part of it back.
            Place::Partly if self.state == State::Hidden && self.was_away => Pin::Away,
            Place::Partly => Pin::Pinned,
        };
        self.was_away = match place {
            Place::InView => false,
            _ => self.state == State::Hidden && pin == Pin::Away,
        };
        pin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown() -> Headroom {
        let mut head = Headroom::default();
        head.reset(State::Shown);
        head
    }

    #[test]
    fn it_leaves_going_down_and_returns_only_on_the_readers_scroll_up() {
        let mut head = shown();
        assert_eq!(head.look(Place::Past), Pin::Pinned);
        head.travel(10.0, true, false, 500.0);
        assert_eq!(head.look(Place::Past), Pin::Pinned, "a nudge is not enough");
        head.travel(20.0, true, false, 520.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
        // The page moving up under the view (a fold) is not travel.
        head.travel(-200.0, false, true, 300.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
        head.travel(-10.0, true, false, 290.0);
        assert_eq!(head.look(Place::Past), Pin::Pinned);
    }

    #[test]
    fn the_follow_counts_down_only_while_a_reply_is_written() {
        let mut head = shown();
        head.travel(60.0, false, false, 100.0);
        assert_eq!(head.look(Place::Past), Pin::Pinned);
        head.travel(60.0, false, true, 160.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
        // Turn end changes nothing.
        head.travel(0.0, false, false, 160.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
    }

    #[test]
    fn it_is_hidden_only_past_its_own_place() {
        let mut head = shown();
        // Scrolling down off it: kept pinned until its place is past.
        head.travel(30.0, true, false, 30.0);
        assert_eq!(head.look(Place::Partly), Pin::Pinned);
        assert_eq!(head.look(Place::Past), Pin::Away);
        // Away, then part of its place comes back: drawn there, not pinned.
        head.travel(-30.0, false, true, 20.0);
        assert_eq!(head.look(Place::Partly), Pin::Away);
    }

    #[test]
    fn an_opened_chat_starts_with_it_away_and_the_top_shows_it() {
        let mut head = Headroom::default();
        assert_eq!(head.look(Place::Past), Pin::Away);
        head.travel(0.0, false, false, 0.0);
        assert_eq!(head.look(Place::InView), Pin::Away);
        head.travel(100.0, true, false, 100.0);
        assert_eq!(head.look(Place::Past), Pin::Away);
    }
}
