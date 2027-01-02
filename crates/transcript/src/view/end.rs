//! Where the chat ends for the person's hand. Room is kept under a question
//! while its reply is written, so that nothing is pushed down when a card
//! folds. That room is no part of the chat: the wheel, the keys and the
//! scrollbar stop at the end of what is written. The page used to go out into
//! it, a whole empty view, and spring back by itself, again and again (Alvan's
//! recording, 2026-12-30).

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::*;

use super::TranscriptView;

/// The chat's list as the hand sees it.
#[derive(Clone)]
pub(super) struct ChatPlace {
    list: ListState,
    /// How far the chat can be scrolled, as last drawn; `None` when its end has
    /// not been laid out, and the list's own end counts.
    end: Rc<Cell<Option<Pixels>>>,
}

impl ChatPlace {
    pub(super) fn new(list: &ListState) -> Self {
        Self { list: list.clone(), end: Rc::default() }
    }

    pub(super) fn furthest(&self) -> Pixels {
        let list = self.list.max_offset_for_scrollbar().y;
        self.end.get().map_or(list, |end| end.min(list))
    }

    /// Where the list counts its place. While it follows its end that is past
    /// the furthest it can be scrolled.
    pub(super) fn at(&self) -> Pixels {
        -self.list.scroll_px_offset_for_scrollbar().y
    }
}

impl ScrollbarHandle for ChatPlace {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        point(px(0.0), -self.at().min(self.furthest()))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.list.set_offset_from_scrollbar(point(offset.x, offset.y.max(-self.furthest())));
    }

    fn content_size(&self) -> Size<Pixels> {
        let view = self.list.viewport_bounds().size;
        size(view.width, view.height + self.furthest())
    }

    fn start_drag(&self) {
        self.list.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.list.scrollbar_drag_ended();
    }
}

impl TranscriptView {
    /// After the rows have their places in this frame.
    pub(super) fn note_the_end(&self, air: f32) {
        // Under a held thumb the length stays what it was.
        if self.list.is_scrollbar_dragging() {
            return;
        }
        let below = f32::from(self.list.viewport_bounds().bottom());
        // A retry is told in the room itself.
        let end = self.chat_end(air).filter(|_| self.retrying.is_none());
        self.place.end.set(end.map(|end| (self.place.at() + px(end - below)).max(px(0.0))));
    }

    /// The hand has scrolled: not past the end. Asked in the same event, so no
    /// frame shows anything beyond it.
    pub(super) fn stop_at_the_end(&self) {
        let past = self.place.at() - self.place.furthest();
        // At the end already, to the pixel: the list goes on following.
        if past > px(1.0) { // theme-exempt: rounding, not a size
            self.list.scroll_by(-past);
        }
    }
}
