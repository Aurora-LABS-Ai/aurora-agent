//! The mouse wheel on the chat page. A notch lands softly, by the same rule as
//! inside a work card (`work_log/follow.rs`): the list took it at once, so one
//! wheel felt two ways, soft in a card and in jumps beside it (Alvan,
//! 2026-12-31). A touchpad sends its own small moves, and those stay direct.
//!
//! The list hears the wheel before it paints its rows, and what is heard later
//! is asked first. So the first row drawn in a frame listens for the page: after
//! every card and result in the rows, which take the wheel while they can still
//! move, and before the list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::*;

use super::TranscriptView;
use crate::work_log::follow::WHEEL;

/// A line of the wheel, as the list counts it.
const LINE: f32 = 20.0;

/// A turn of the wheel under way.
#[derive(Default)]
pub(super) struct Wheel {
    /// Still to go, down through the chat (up when negative).
    left: f32,
    /// The part of a pixel the way is ahead of the page, which moves by whole
    /// ones.
    owed: f32,
    last: Option<Instant>,
}

/// What the rows of one frame share, so that only the first drawn listens.
#[derive(Default)]
pub(super) struct Ear {
    first: Cell<Option<usize>>,
    hitbox: RefCell<Option<Hitbox>>,
}

impl Ear {
    pub(super) fn new_frame(&self) {
        self.first.set(None);
        self.hitbox.take();
    }
}

/// A row of the chat, laid out and drawn as it is. The first one of a frame
/// listens for the page as well.
struct Hearing {
    row: AnyElement,
    at: usize,
    ear: Rc<Ear>,
    view: WeakEntity<TranscriptView>,
}

impl Element for Hearing {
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
        (self.row.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // The first row of this pass. The list may place its rows again in one
        // frame, and then the first of them comes by once more.
        if self.ear.first.get().is_none_or(|first| self.at <= first) {
            self.ear.first.set(Some(self.at));
            // The list cuts its rows off at its own edges, and cannot be asked
            // for them while it places its rows.
            let page = window.content_mask().bounds;
            *self.ear.hitbox.borrow_mut() = Some(window.insert_hitbox(page, HitboxBehavior::Normal));
        }
        self.row.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.ear.first.get() == Some(self.at) {
            if let Some(hitbox) = self.ear.hitbox.borrow_mut().take() {
                let view = self.view.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    // Not under a menu or anything else that lies over the chat.
                    if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    // A chat that is gone hears nothing.
                    let taken = view.update(cx, |view, cx| view.wheel_turned(event, cx)).unwrap_or(false);
                    if taken {
                        cx.stop_propagation();
                    }
                });
            }
        }
        self.row.paint(window, cx);
    }
}

impl TranscriptView {
    pub(super) fn hearing(&self, at: usize, row: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        Hearing {
            row,
            at,
            ear: self.ear.clone(),
            view: cx.entity().downgrade(),
        }
        .into_any_element()
    }

    /// The wheel was turned over the page. `false`: it is left to the list, which
    /// takes it at once.
    fn wheel_turned(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let ScrollDelta::Lines(lines) = event.delta else {
            // A touchpad: its moves are small and its own.
            self.wheel = None;
            self.hand(-f32::from(event.delta.pixel_delta(px(LINE)).y));
            return false;
        };
        if theme::get(cx).reduce_motion || lines.y == 0.0 {
            self.wheel = None;
            self.hand(-lines.y * LINE);
            return false;
        }
        let by = -lines.y * LINE;
        // The reader's hand goes before the page's own.
        (self.glide, self.clicked, self.travel) = (None, None, None);
        self.release();
        // Turned the other way, what was left of the way before is dropped.
        let mut wheel = self.wheel.take().filter(|wheel| wheel.left * by > 0.0).unwrap_or_default();
        wheel.left += by;
        if wheel.last.is_none() {
            // The first of it now, so the page answers in the very next frame.
            wheel.last = Some(Instant::now());
            self.roll(&mut wheel, 1.0 / 60.0);
        }
        self.wheel = Some(wheel).filter(|wheel| wheel.left != 0.0);
        cx.notify();
        true
    }

    /// One frame of the way, after the rows have their places.
    pub(super) fn roll_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut wheel) = self.wheel.take() else { return };
        // A thumb in the hand is the newer wish.
        if self.list.is_scrollbar_dragging() {
            return;
        }
        let now = Instant::now();
        let seconds = wheel
            .last
            .replace(now)
            .map_or(1.0 / 60.0, |last| now.saturating_duration_since(last).as_secs_f32())
            .clamp(0.001, 0.05);
        self.roll(&mut wheel, seconds);
        if wheel.left != 0.0 {
            self.wheel = Some(wheel);
            self.draw_again(window, cx);
        }
    }

    /// Take up the part of the way that `seconds` are worth, on whole device
    /// pixels.
    fn roll(&mut self, wheel: &mut Wheel, seconds: f32) {
        let mut go = wheel.left * (1.0 - (-WHEEL * seconds).exp());
        if (wheel.left - go).abs() < 0.25 {
            go = wheel.left;
        }
        wheel.left -= go;
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let want = go + wheel.owed;
        let whole = (want * scale).round() / scale;
        wheel.owed = want - whole;
        if whole == 0.0 {
            return;
        }
        // At the end of the chat, or at its start, there is no further. Asked
        // before anything is moved: a list that follows its end is left to.
        let (at, end) = (self.place.at(), self.place.furthest());
        if (whole > 0.0 && at >= end - px(0.5)) || (whole < 0.0 && at <= px(0.0)) { // theme-exempt: rounding, not a size
            *wheel = Wheel::default();
            return;
        }
        self.stop_at_the_end();
        self.list.scroll_by(px(whole));
        self.stop_at_the_end();
        // The hold on a question hears the hand in every frame of it, as it does
        // a thumb that is dragged.
        self.touch_question();
        self.hand(whole);
    }
}
