//! "Jump to latest": the page travels to the end of the chat, so it is seen
//! where it goes. From far away it first comes within one view of the end: the
//! rest of the way would only be a wait. A reply being written meanwhile moves
//! the end, and the page goes on to it. The reader's own scroll stops it.

use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::*;

use super::TranscriptView;
use crate::motion::{Spring, PAGE};

pub(super) struct Travel {
    way: Spring,
    last: Option<Instant>,
}

impl TranscriptView {
    pub(super) fn go_to_end(&mut self, cx: &App) {
        if theme::get(cx).reduce_motion {
            return self.follow_end();
        }
        (self.glide, self.clicked) = (None, None);
        let here = self.list.logical_scroll_top();
        self.pinned = false;
        self.remeasure_room();
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.scroll_to(here);
        self.travel = Some(Travel { way: Spring::default(), last: None });
    }

    /// One frame of the way, after the rows have their places.
    pub(super) fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut travel) = self.travel.take() else { return };
        let view = self.list.viewport_bounds();
        let tall = f32::from(view.size.height);
        let air = f32::from(theme::get(cx).space.s3);
        let scale = window.scale_factor();
        match self.chat_end(air).map(|end| end - f32::from(view.bottom())) {
            // The end has not been laid out yet.
            None => {
                self.list.scroll_to_end();
                self.list.scroll_by(-view.size.height * 2.0);
            }
            Some(left) if left <= 0.5 => {
                self.follow_end();
                return self.draw_again(window, cx);
            }
            Some(left) => {
                let left = if left > tall * 1.05 {
                    self.list.scroll_by(px(left - tall));
                    tall
                } else {
                    left
                };
                let now = Instant::now();
                let seconds = travel
                    .last
                    .replace(now)
                    .map_or(1.0 / 60.0, |last| now.saturating_duration_since(last).as_secs_f32());
                travel.way.x = left;
                travel.way.step(seconds, PAGE);
                self.list.scroll_by(px(((left - travel.way.x) * scale).round() / scale));
            }
        }
        self.travel = Some(travel);
        self.draw_again(window, cx);
    }
}
