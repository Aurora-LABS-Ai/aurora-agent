//! The chat's own motion: one spring, used for everything that travels, grows
//! or opens.
//!
//! A spring and not a timed curve, because everything here can be interrupted:
//! a target that changes half way (a new line, a second click) bends the motion
//! from the speed it has. It is critically damped, so nothing overshoots, and it
//! is solved exactly for the time that passed, so it looks the same at 60 and at
//! 240 frames a second.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::*;

/// How quickly a spring answers (1/s). Two thirds of the way in 2.4 / this.
/// A line of text coming in.
pub(crate) const LINE: f32 = 22.0;
/// A result opening out of its row.
pub(crate) const OPEN: f32 = 24.0;
/// The page carrying a new question to the top.
pub(crate) const PAGE: f32 = 13.0;
/// This close and this slow, it has arrived.
const REST: f32 = 0.3;
const REST_SPEED: f32 = 4.0;
/// A longer hole between two frames is not made up at once.
const MAX_STEP: f32 = 0.05;

/// The distance left to the target (0) and its speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    pub fn is_resting(&self) -> bool {
        self.x == 0.0 && self.v == 0.0
    }

    /// `seconds` later.
    pub fn step(&mut self, seconds: f32, quickness: f32) {
        let t = seconds.clamp(0.0, MAX_STEP);
        let b = self.v + quickness * self.x;
        let decay = (-quickness * t).exp();
        let x = (self.x + b * t) * decay;
        self.v = (b - quickness * (self.x + b * t)) * decay;
        self.x = x;
        if self.x.abs() < REST && self.v.abs() < REST_SPEED {
            *self = Self::default();
        }
    }
}

/// The time since the last frame, in seconds.
fn since(last: &mut Option<Instant>, now: Instant) -> f32 {
    last.replace(now)
        .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32())
}

/// A height of its own for something `full` high.
pub(crate) trait Room {
    /// The height to draw now. `still`: no motion is wanted.
    fn height(&mut self, across: f32, full: f32, still: bool, now: Instant) -> f32;
    /// Another frame is needed.
    fn is_moving(&self) -> bool;
    /// Something of it has no room.
    fn cuts(&self) -> bool;
}

/// A height that follows its content instead of jumping to it.
#[derive(Debug, Default)]
pub(crate) struct Grow {
    /// More than this is never kept back: a page that lands at once is not
    /// watched unrolling.
    pub most: f32,
    /// The content's width and height, and what of it is still missing.
    across: f32,
    full: Option<f32>,
    missing: Spring,
    last: Option<Instant>,
}

impl Room for Grow {
    fn height(&mut self, across: f32, full: f32, still: bool, now: Instant) -> f32 {
        // The same lines broken elsewhere are no new lines.
        let still = still || std::mem::replace(&mut self.across, across) != across;
        let was = self.full.replace(full);
        let seconds = since(&mut self.last, now);
        // Drawn for the first time, it is simply there.
        let Some(was) = was.filter(|_| !still) else {
            self.missing = Spring::default();
            return full;
        };
        self.missing.step(seconds, LINE);
        // More content: that much more is missing, and the speed is kept. Less
        // is taken at once, or empty room would stand under the last line.
        self.missing.x = (self.missing.x + full - was).clamp(0.0, self.most.max(0.0));
        if self.missing.x == 0.0 {
            self.missing = Spring::default();
        }
        (full - self.missing.x).max(0.0)
    }

    fn is_moving(&self) -> bool {
        !self.missing.is_resting()
    }

    fn cuts(&self) -> bool {
        self.is_moving()
    }
}

/// What opens under a row and folds back into it. A second click half way turns
/// it round from where it is.
#[derive(Debug)]
pub(crate) struct Unfold {
    open: bool,
    /// Its whole height, once it has been laid out.
    full: Option<f32>,
    /// What is still to come (negative: still to go).
    way: Spring,
    last: Option<Instant>,
}

impl Unfold {
    /// Closed, about to open; or open, about to close.
    pub fn new(open: bool) -> Self {
        Self { open, full: None, way: Spring::default(), last: None }
    }

    pub fn turn(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        if let Some(full) = self.full {
            self.way.x += if open { full } else { -full };
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// How much taller it is going to be than it was last drawn.
    pub fn to_come(&self) -> f32 {
        self.way.x
    }
}

impl Room for Unfold {
    fn height(&mut self, _: f32, full: f32, still: bool, now: Instant) -> f32 {
        let seconds = since(&mut self.last, now);
        let target = if self.open { full } else { 0.0 };
        match self.full.replace(full) {
            // Its first frame: it starts from the other end.
            None => self.way = Spring::at(if self.open { full } else { -full }),
            Some(was) => {
                self.way.step(seconds, OPEN);
                // Output that goes on arriving opens with the rest of it; once
                // it stands open its own box sees to that.
                if self.open && !self.way.is_resting() {
                    self.way.x += full - was;
                }
            }
        }
        if still {
            self.way = Spring::default();
        }
        let drawn = (target - self.way.x).clamp(0.0, full);
        self.way.x = target - drawn;
        drawn
    }

    fn is_moving(&self) -> bool {
        self.full.is_none() || !self.way.is_resting()
    }

    fn cuts(&self) -> bool {
        !self.open || self.is_moving()
    }
}

/// The room of what stands whole.
///
/// What once opened or grew is drawn in it afterwards. Laid out with the rest of
/// the page instead, its place would be rounded to the screen's pixels once and
/// not twice, and its words would step a pixel aside as it came to rest.
pub(crate) struct Whole;

impl Room for Whole {
    fn height(&mut self, _: f32, full: f32, _: bool, _: Instant) -> f32 {
        full
    }

    fn is_moving(&self) -> bool {
        false
    }

    fn cuts(&self) -> bool {
        false
    }
}

/// An element drawn with a [`Room`]'s height. What has no room is cut off at the
/// bottom; it is laid out whole, so no line moves or wraps.
pub(crate) struct InRoom<R> {
    pub child: AnyElement,
    pub room: Rc<RefCell<R>>,
    pub width: Pixels,
    pub still: bool,
}

impl<R: Room + 'static> Element for InRoom<R> {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let space = size(AvailableSpace::Definite(self.width), AvailableSpace::MinContent);
        let full = f32::from(self.child.layout_as_root(space, window, cx).height);
        let mut room = self.room.borrow_mut();
        let was_moving = room.is_moving();
        let height = room.height(f32::from(self.width), full, self.still, Instant::now());
        // One more after the last, for what waits until it has arrived.
        if was_moving || room.is_moving() {
            window.request_animation_frame();
        }
        // Whole device pixels, or the text under it would shimmer.
        let scale = window.scale_factor();
        let height = if room.is_moving() { (height * scale).round() / scale } else { height };
        let mut style = Style::default();
        style.size.width = self.width.into();
        style.size.height = px(height).into();
        style.flex_shrink = 0.0;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.cut(bounds, window, |child, window| {
            child.prepaint_at(bounds.origin, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.cut(bounds, window, |child, window| child.paint(window, cx));
    }
}

impl<R: Room> InRoom<R> {
    /// Cut at the bottom edge only: the spine stands in the margin beside it.
    fn cut(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        draw: impl FnOnce(&mut AnyElement, &mut Window),
    ) {
        if !self.room.borrow().cuts() {
            return draw(&mut self.child, window);
        }
        let mut mask = window.content_mask().bounds;
        mask.size.height = (bounds.bottom() - mask.top()).max(px(0.0)).min(mask.size.height);
        let child = &mut self.child;
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| draw(child, window));
    }
}

#[cfg(test)]
mod tests {
    use super::{Grow, Room, Spring, Unfold, PAGE};
    use std::time::{Duration, Instant};

    fn travel(frame: f32) -> Vec<f32> {
        let mut spring = Spring::at(600.0);
        let mut at = Vec::new();
        for _ in 0..(1.5 / frame) as usize {
            spring.step(frame, PAGE);
            at.push(spring.x);
        }
        assert!(spring.is_resting(), "still on its way after 1.5 s: {spring:?}");
        at
    }

    fn frame(start: Instant, number: u64) -> Instant {
        start + Duration::from_millis(number * 8) // theme-exempt: a test's frames
    }

    #[test]
    fn it_arrives_without_passing_its_place_and_starts_softly() {
        let at = travel(1.0 / 120.0);
        assert!(at.iter().all(|&x| x >= 0.0));
        assert!(at.windows(2).all(|two| two[1] <= two[0]));
        // The first frame moves less than the second.
        assert!(600.0 - at[0] < at[0] - at[1]);
    }

    #[test]
    fn it_is_the_same_motion_at_any_frame_rate() {
        let (slow, fast) = (travel(1.0 / 60.0), travel(1.0 / 240.0));
        for (n, x) in slow.iter().enumerate() {
            assert!((x - fast[n * 4 + 3]).abs() < 1.0, "frame {n}: {x} and {}", fast[n * 4 + 3]);
        }
    }

    #[test]
    fn a_height_follows_new_lines_and_never_goes_back() {
        let start = Instant::now();
        let mut grow = Grow { most: 400.0, ..Grow::default() };
        assert_eq!(grow.height(700.0, 100.0, false, start), 100.0, "there at once");
        let (mut last, mut full) = (100.0, 100.0);
        for number in 1..200 {
            if number % 15 == 0 && full < 300.0 {
                full += 24.0;
            }
            let drawn = grow.height(700.0, full, false, frame(start, number));
            assert!(drawn >= last && drawn <= full, "frame {number}: {last} -> {drawn} of {full}");
            assert!(drawn - last < 8.0, "frame {number} jumped by {}", drawn - last);
            last = drawn;
        }
        assert_eq!(last, full);
        assert!(!grow.is_moving());
    }

    #[test]
    fn it_gets_shorter_at_once_and_a_flood_is_not_unrolled() {
        let now = Instant::now();
        let mut grow = Grow { most: 200.0, ..Grow::default() };
        grow.height(700.0, 100.0, false, now);
        assert_eq!(grow.height(700.0, 60.0, false, now), 60.0);
        assert_eq!(grow.height(700.0, 5000.0, false, now), 4800.0);
        assert_eq!(grow.height(500.0, 5900.0, false, now), 5900.0, "a new width is no new text");
        assert_eq!(grow.height(500.0, 6000.0, true, now), 6000.0, "no motion asked for");
    }

    #[test]
    fn a_second_click_turns_it_round_from_where_it_is() {
        let start = Instant::now();
        let mut box_ = Unfold::new(true);
        assert_eq!(box_.height(700.0, 280.0, false, start), 0.0, "it opens from its row");
        let mut last = 0.0;
        for number in 1..=8 {
            let drawn = box_.height(700.0, 280.0, false, frame(start, number));
            assert!(drawn > last);
            last = drawn;
        }
        assert!(last < 200.0, "not half way yet: {last}");
        box_.turn(false);
        let next = box_.height(700.0, 280.0, false, frame(start, 9));
        assert!((next - last).abs() < 30.0, "it jumped from {last} to {next}");
        for number in 10..100 {
            last = box_.height(700.0, 280.0, false, frame(start, number));
        }
        assert_eq!(last, 0.0);
        assert!(!box_.is_moving() && box_.cuts(), "folded away, none of it is drawn");
    }

    #[test]
    fn it_closes_from_its_full_height_and_says_what_is_to_come() {
        let start = Instant::now();
        let mut box_ = Unfold::new(false);
        assert_eq!(box_.height(700.0, 280.0, false, start), 280.0);
        assert_eq!(box_.to_come(), -280.0);
        assert_eq!(box_.height(700.0, 280.0, true, frame(start, 1)), 0.0, "no motion asked for");
    }
}
