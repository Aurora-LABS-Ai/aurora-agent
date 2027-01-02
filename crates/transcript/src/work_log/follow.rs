//! How a card's body moves: `pin.ts`, as one pure state machine. It is the only
//! owner of the rows' position. Lengths are logical pixels.

use std::time::Instant;

/// This close to the newest row counts as back on it.
pub const FOLLOW_AGAIN: f32 = 12.0;
/// Below this speed (px/s) the rows are drawn on whole device pixels.
const CRISP_BELOW: f32 = 8.0;
/// A growing box: how fast it closes on its full height, how quickly its pace
/// changes (so a new row does not start a new glide), and its most per frame.
const GROW_STIFFNESS: f32 = 6.0;
const GROW_BLEND: f32 = 8.0;
const GROW_SPEED: f32 = 480.0;
const GROW_STEP: f32 = 8.0;
/// Today's default glide length gives this stiffness.
pub const STIFFNESS: f32 = 11.5;
/// How quickly a turn of the wheel is taken up (1/s): direct, lightly smoothed.
/// The chat page moves by the same number (`view/wheel.rs`), so one wheel feels
/// one way in a card and beside it.
pub const WHEEL: f32 = 26.0;

/// `px` on the device pixel grid.
pub fn to_device_pixels(px: f32, scale: f32) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (px * scale).round() / scale
}

/// One frame of the follow: the new position and speed. Never overshoots.
pub fn follow_step(y: f32, velocity: f32, target: f32, dt: f32, stiffness: f32) -> (f32, f32) {
    let distance = target - y;
    // The speed blends toward the one that would close the distance, so a step
    // arriving raises it over a few frames instead of in one.
    let desired = distance * stiffness;
    let mut v = velocity + (desired - velocity) * (1.0 - (-18.0 * dt).exp());
    let mut travel = v * dt;
    if (distance > 0.0 && travel > distance) || (distance < 0.0 && travel < distance) {
        travel = distance;
        v = 0.0;
    }
    let mut next = y + travel;
    if (target - next).abs() < 0.25 {
        next = target;
        v = 0.0;
    }
    (next, v)
}

/// The scroll of one body.
#[derive(Debug, Default)]
pub struct Scroll {
    y: f32,
    target: f32,
    velocity: f32,
    /// The body's drawn height.
    box_h: f32,
    following: bool,
    last: Option<Instant>,
    content: f32,
    limit: f32,
    /// How fast the box is growing, px/s.
    growth: f32,
    /// The height and the rows' place last drawn: the next fold starts there.
    pub drawn: f32,
    pub drawn_offset: f32,
    /// The box's top in the window, as last drawn.
    pub top: f32,
    /// And its bottom.
    pub bottom: f32,
    /// Of an opened result: the top of the row that opened it, as last drawn.
    pub row: f32,
    /// Height of what is drawn under the card's own rows, inside this box.
    pub below: f32,
    started: bool,
    /// The steps jump instead of gliding (`transcriptWorkCardGlide` "off").
    jumps: bool,
    /// How long a glide takes, ms; 0 is today's default.
    glide_ms: u16,
    /// The thumb is held this far down from its top.
    pub grab: Option<f32>,
    /// A press that began inside, so a drag past an edge scrolls.
    pub selecting: bool,
    /// Pixels a frame while such a drag is past an edge.
    pub edge: f32,
    /// The step the reader just opened, kept in view while it lays itself out.
    reveal: Option<(String, Instant)>,
}

/// How long an opened step is kept in view, and the room left around it
/// (`lib/scroll/reveal.ts`).
const REVEAL: std::time::Duration = std::time::Duration::from_millis(600); // theme-exempt: today's REVEAL_MS
const REVEAL_MARGIN: f32 = 12.0;

/// What one frame draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub height: f32,
    /// How far the rows are moved up.
    pub offset: f32,
    /// Another frame is needed.
    pub moving: bool,
}

impl Scroll {
    /// A body that follows its newest row (a running card).
    pub fn following() -> Self {
        Self {
            following: true,
            ..Self::default()
        }
    }

    pub fn is_following(&self) -> bool {
        self.following
    }

    pub fn offset(&self) -> f32 {
        self.y
    }

    /// What is in view now and on the way to where the rows are going, from
    /// their top.
    pub fn sight(&self) -> std::ops::Range<f32> {
        self.y.min(self.target)..self.y.max(self.target) + self.limit
    }

    /// The saved glide: its length, or `None` for no glide at all.
    pub fn set_pace(&mut self, glide_ms: Option<u16>) {
        self.jumps = glide_ms.is_none();
        self.glide_ms = glide_ms.unwrap_or(0);
    }

    /// How fast the follow closes distance (`stiffnessFor`).
    fn stiffness(&self) -> f32 {
        match self.glide_ms {
            0 => STIFFNESS,
            ms => STIFFNESS * f32::from(crate::view::GLIDE_MS) / f32::from(ms.max(80)),
        }
    }

    fn max_y(&self) -> f32 {
        (self.content - self.box_h.max(self.content.min(self.limit))).max(0.0)
    }

    /// Stop where the rows are, or follow the newest again.
    pub fn set_following(&mut self, on: bool, scale: f32) {
        if on == self.following {
            return;
        }
        self.following = on;
        if on {
            self.target = self.max_y();
        } else {
            self.y = to_device_pixels(self.y, scale);
            self.target = self.y;
            self.velocity = 0.0;
        }
    }

    /// Put the rows here, as the reader dragging the thumb does.
    pub fn jump(&mut self, offset: f32, scale: f32) {
        self.reveal = None;
        let top = self.max_y();
        let offset = offset.clamp(0.0, top);
        self.set_following(false, scale);
        self.target = offset;
        self.y = offset;
        self.velocity = 0.0;
        if top - offset <= 0.5 {
            self.set_following(true, scale);
        }
    }

    /// The reader opened this step: bring what opened into view.
    pub fn show_opened(&mut self, id: &str) {
        self.reveal = Some((id.to_string(), Instant::now()));
    }

    /// The opened step still to be kept in view.
    pub fn revealing(&mut self, now: Instant) -> Option<&str> {
        if self
            .reveal
            .as_ref()
            .is_some_and(|(_, since)| now.saturating_duration_since(*since) > REVEAL)
        {
            self.reveal = None;
        }
        self.reveal.as_ref().map(|(id, _)| id.as_str())
    }

    /// Move down just enough to show the opened step's end, never past the row
    /// that was clicked. `top` and `bottom` are from the top of the rows.
    pub fn keep_in_view(&mut self, top: f32, bottom: f32, content: f32, limit: f32) {
        if self.following {
            return;
        }
        let view = content.min(limit);
        let hidden = bottom + REVEAL_MARGIN - (self.target + view);
        let room = top - REVEAL_MARGIN - self.target;
        let by = hidden.min(room);
        if by > 0.0 {
            self.target = (self.target + by).min((content - view).max(0.0));
        }
    }

    /// How much further up the rows still go by themselves, from where they
    /// were last drawn.
    pub fn still_to_go(&self) -> f32 {
        self.target - self.drawn_offset
    }

    /// Whether the box can grow no more: a step opening inside it cannot change
    /// the page around it.
    pub fn is_at_limit(&self) -> bool {
        self.box_h >= self.limit - 0.5
    }

    /// How much of the box shows the card's own rows.
    pub fn own_height(&self) -> f32 {
        (self.content - self.below - self.y).clamp(0.0, self.box_h)
    }

    /// Whether the box is as tall as it may be and still has more.
    pub fn is_full(&self) -> bool {
        self.content > self.box_h + 0.5
    }

    /// The wheel: positive `delta` goes toward the newest row. Returns whether
    /// this body used it; at either end it belongs to what is around it.
    pub fn wheel(&mut self, delta: f32, scale: f32) -> bool {
        // The reader scrolling takes over from keeping an opened step in view.
        self.reveal = None;
        let top = self.max_y();
        if top <= 0.0 {
            return false;
        }
        if delta < 0.0 {
            if self.target <= 0.5 && self.y <= 0.5 {
                return false;
            }
            self.set_following(false, scale);
            self.target = (self.target + delta).max(0.0);
            true
        } else if delta > 0.0 {
            if self.following || self.target >= top - 0.5 {
                return false;
            }
            self.target = (self.target + delta).min(top);
            if top - self.target <= FOLLOW_AGAIN {
                self.set_following(true, scale);
            }
            true
        } else {
            false
        }
    }

    /// One frame, after the rows are laid out. `content` is their height,
    /// `limit` the tallest the body may be, `glide` whether motion is allowed.
    pub fn frame(&mut self, content: f32, limit: f32, glide: bool, scale: f32, now: Instant) -> Frame {
        let dt = self
            .last
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32())
            .clamp(0.001, 0.05);
        // The room itself changed (the view was measured, or resized) under a box
        // that filled it: that is no step arriving, and nothing to watch grow.
        let refitted = self.started
            && self.following
            && (limit - self.limit).abs() > 0.5
            && self.box_h >= self.limit - 0.5;
        self.content = content;
        self.limit = limit;
        let glide = glide && !self.jumps;
        let wanted = content.min(limit);
        if refitted {
            self.box_h = wanted;
            self.y = (content - wanted).max(0.0);
            self.velocity = 0.0;
        }
        if !self.started {
            // The first draw is simply in its place.
            self.started = true;
            self.box_h = wanted;
            if self.following {
                self.y = (content - wanted).max(0.0);
            }
            self.target = self.y;
        }
        // The box grows to its full height first, smoothly, while following;
        // a reader's own click changes it at once.
        let grow = wanted - self.box_h;
        if glide && self.following && grow > 0.25 {
            let pace = (grow * GROW_STIFFNESS).min(GROW_SPEED);
            self.growth += (pace - self.growth) * (1.0 - (-GROW_BLEND * dt).exp());
            self.box_h += (self.growth * dt).min(GROW_STEP).min(grow);
        } else {
            self.box_h = wanted;
            self.growth = 0.0;
        }
        let top = (content - wanted).max(0.0);
        if self.following {
            self.target = top;
        } else {
            // Closing something near the end moves only as far as needed.
            self.target = self.target.min(top);
            self.y = self.y.min(top);
        }
        if self.edge != 0.0 && !self.following {
            self.target = (self.target + self.edge).clamp(0.0, top);
            self.y = self.target;
        }
        if !glide {
            self.y = self.target;
            self.velocity = 0.0;
        } else if self.following {
            (self.y, self.velocity) =
                follow_step(self.y, self.velocity, self.target, dt, self.stiffness());
        } else {
            // The reader's wheel: direct, lightly smoothed.
            self.y += (self.target - self.y) * (1.0 - (-WHEEL * dt).exp());
            self.velocity = 0.0;
            if (self.target - self.y).abs() < 0.25 {
                self.y = self.target;
            }
        }
        let moving = self.edge != 0.0
            || (self.target - self.y).abs() > 0.15
            || self.velocity.abs() > 0.5
            || (wanted - self.box_h).abs() > 0.25;
        self.last = moving.then_some(now);
        let slow = self.velocity.abs() < CRISP_BELOW;
        Frame {
            height: to_device_pixels(self.box_h, scale),
            offset: if slow {
                to_device_pixels(self.y, scale)
            } else {
                self.y
            },
            moving,
        }
    }
}

#[cfg(test)]
mod tests {
    //! `pin.test.ts`, on the state machine.
    use super::*;
    use std::time::Duration;

    fn run(target: f32, frames: usize) -> Vec<f32> {
        let (mut y, mut v) = (0.0, 0.0);
        (0..frames)
            .map(|_| {
                (y, v) = follow_step(y, v, target, 1.0 / 60.0, STIFFNESS);
                y
            })
            .collect()
    }

    #[test]
    fn a_resting_position_is_on_the_device_pixel_grid() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for px in [0.1, 0.4, 1.7, 12.33, 97.9] {
                let device = to_device_pixels(px, scale) * scale;
                assert!((device - device.round()).abs() < 1e-4);
            }
        }
        assert_eq!(to_device_pixels(2.6, 0.0), 3.0);
    }

    #[test]
    fn reaches_the_newest_row_without_overshooting_and_stops_there() {
        let ys = run(120.0, 240);
        assert!(ys.iter().all(|&y| y <= 120.0));
        assert_eq!(ys.last(), Some(&120.0));
        assert!(ys.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn eases_into_a_new_arrival_instead_of_jumping_to_speed() {
        let (mut y, mut v) = (0.0, 0.0);
        let mut speeds = Vec::new();
        for _ in 0..6 {
            (y, v) = follow_step(y, v, 30.0, 1.0 / 60.0, STIFFNESS);
            speeds.push(v);
        }
        assert!(speeds[0] < speeds[1] && speeds[1] < speeds[2]);
    }

    #[test]
    fn only_climbs_through_a_stream_of_steps() {
        let (mut y, mut v, mut target, mut before) = (0.0, 0.0, 0.0_f32, 0.0);
        for frame in 0..600 {
            if frame % 12 == 0 {
                target += 30.0;
            }
            (y, v) = follow_step(y, v, target, 1.0 / 60.0, STIFFNESS);
            assert!(y >= before && y <= target);
            before = y;
        }
    }

    /// Run frames until nothing moves, returning the last one.
    fn settle(scroll: &mut Scroll, content: f32, limit: f32, start: Instant) -> Frame {
        let mut now = start;
        for _ in 0..600 {
            now += Duration::from_millis(16); // theme-exempt: a test frame
            let frame = scroll.frame(content, limit, true, 1.0, now);
            if !frame.moving {
                return frame;
            }
        }
        panic!("never settled");
    }

    fn running(content: f32, limit: f32) -> (Scroll, Frame) {
        let mut scroll = Scroll::following();
        let frame = scroll.frame(content, limit, true, 1.0, Instant::now());
        (scroll, frame)
    }

    #[test]
    fn keeps_the_newest_row_on_the_bottom_edge_when_the_limit_shrinks() {
        let (mut scroll, frame) = running(1000.0, 500.0);
        assert_eq!((frame.height, frame.offset), (500.0, 500.0));
        let frame = settle(&mut scroll, 1000.0, 400.0, Instant::now());
        assert_eq!((frame.height, frame.offset), (400.0, 600.0));
    }

    #[test]
    fn the_box_reaches_its_full_height_before_anything_scrolls() {
        let (mut scroll, _) = running(100.0, 500.0);
        let mut now = Instant::now();
        let mut full = false;
        for _ in 0..300 {
            now += Duration::from_millis(16); // theme-exempt: a test frame
            let frame = scroll.frame(800.0, 500.0, true, 1.0, now);
            assert!(frame.height <= 500.0 && frame.offset <= 800.0 - frame.height + 0.01);
            full |= frame.height == 500.0;
        }
        assert!(full);
    }

    #[test]
    fn the_saved_glide_sets_the_pace_and_off_jumps() {
        let start = Instant::now();
        let after = |pace: Option<u16>| {
            let (mut scroll, _) = running(1000.0, 500.0);
            scroll.set_pace(pace);
            settle(&mut scroll, 1000.0, 500.0, start);
            scroll.frame(1200.0, 500.0, true, 1.0, start + Duration::from_millis(32)).offset // theme-exempt: a test frame
        };
        assert_eq!(after(None), 700.0, "off: the new row is there at once");
        let (quick, today, slow) = (after(Some(150)), after(Some(340)), after(Some(1000)));
        assert!(500.0 < slow && slow < today && today < quick && quick < 700.0, "{slow} {today} {quick}");
    }

    #[test]
    fn the_wheel_stops_following_and_the_end_follows_again() {
        let (mut scroll, _) = running(1000.0, 500.0);
        // Already on the newest row: the chat gets it.
        assert!(!scroll.wheel(40.0, 1.0));
        assert!(scroll.wheel(-100.0, 1.0));
        assert!(!scroll.is_following());
        let start = Instant::now();
        assert_eq!(settle(&mut scroll, 1000.0, 500.0, start).offset, 400.0);
        // New steps move nothing while the reader is away from the end.
        assert_eq!(settle(&mut scroll, 1200.0, 500.0, start).offset, 400.0);
        assert!(scroll.wheel(295.0, 1.0));
        assert!(scroll.is_following());
        // At the first row the chat gets the wheel.
        let (mut scroll, _) = running(1000.0, 500.0);
        scroll.wheel(-1000.0, 1.0);
        settle(&mut scroll, 1000.0, 500.0, start);
        assert!(!scroll.wheel(-10.0, 1.0));
        // A body with nothing to scroll never takes it.
        let (mut scroll, _) = running(100.0, 500.0);
        assert!(!scroll.wheel(-10.0, 1.0) && !scroll.wheel(10.0, 1.0));
    }

    /// `revealDelta`: an opened step's end comes into view, and the row that was
    /// clicked never leaves at the top.
    #[test]
    fn an_opened_step_is_brought_into_view_but_its_row_stays() {
        let (mut scroll, _) = running(1000.0, 500.0);
        scroll.set_following(false, 1.0);
        // Rows are at 500; the clicked one at 900 opens to 1100.
        scroll.keep_in_view(900.0, 1100.0, 1200.0, 500.0);
        assert_eq!(scroll.target, 612.0);
        // Taller than the box: up to the row, no further.
        scroll.keep_in_view(900.0, 2000.0, 2100.0, 500.0);
        assert_eq!(scroll.target, 888.0);
        // Already in view: nothing moves, and never upward.
        scroll.keep_in_view(900.0, 1000.0, 2100.0, 500.0);
        assert_eq!(scroll.target, 888.0);
    }

    #[test]
    fn closing_something_at_the_end_moves_only_as_far_as_needed() {
        let (mut scroll, _) = running(1000.0, 500.0);
        scroll.set_following(false, 1.0);
        let frame = scroll.frame(1000.0, 500.0, true, 1.0, Instant::now());
        assert_eq!(frame.offset, 500.0);
        let frame = scroll.frame(700.0, 500.0, true, 1.0, Instant::now());
        assert_eq!((frame.height, frame.offset), (500.0, 200.0));
    }

    /// A turn played at `hz`: a row of 40 px every eighth of a second into a box
    /// of 600. Returns the box's height and the rows' place every half second.
    fn played(hz: u32) -> Vec<(f32, f32)> {
        let start = Instant::now();
        let mut scroll = Scroll::following();
        scroll.frame(40.0, 600.0, true, 1.5, start);
        (1..=hz * 4)
            .filter_map(|n| {
                let at = f64::from(n) / f64::from(hz);
                let content = 40.0 * (1.0 + (at * 8.0).floor() as f32);
                let now = start + Duration::from_secs_f64(at); // theme-exempt: a test clock
                let frame = scroll.frame(content, 600.0, true, 1.5, now);
                (n % (hz / 2) == 0).then_some((frame.height, frame.offset))
            })
            .collect()
    }

    #[test]
    fn moves_alike_at_60_and_144_frames_a_second() {
        for (at, (slow, fast)) in played(60).into_iter().zip(played(144)).enumerate() {
            assert!(
                (slow.0 - fast.0).abs() < 12.0 && (slow.1 - fast.1).abs() < 12.0,
                "half second {at}: {slow:?} at 60, {fast:?} at 144"
            );
        }
    }
}
