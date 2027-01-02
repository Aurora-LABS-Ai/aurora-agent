//! A step or thought opening out of its row and folding back into it.
//!
//! The row that was clicked never moves. The result comes out from under it, and
//! while it does, the page goes along just far enough to keep it in view; when it
//! folds, no empty room is left over the message box. A second click half way
//! turns all of it round.

use std::cell::RefCell;
use std::collections::hash_map::Entry as Slot;
use std::rc::Rc;
use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::*;

use super::TranscriptView;
use crate::glide::{self, Clicked, Glide};
use crate::motion::{Room as _, Unfold};

impl TranscriptView {
    /// A click on a step or thought: it opens downward from where it is, and its
    /// card brings what opened into view.
    pub(super) fn toggle_step(&mut self, id: &str, card: Option<&str>, scale: f32, cx: &mut Context<Self>) {
        let opening = !self.open_steps.contains(id);
        let mut inside = false;
        if let Some(state) = card.and_then(|key| self.cards.get(key)) {
            let mut scroll = state.scroll.borrow_mut();
            scroll.set_following(false, scale);
            if opening {
                scroll.show_opened(id);
            }
            // A full running card takes the change inside itself: the chat
            // goes on following, as today.
            inside = state.is_running() && scroll.is_at_limit();
        }
        if !inside {
            self.freeze();
        }
        // A full card shows what opened by itself. Closing may leave it no longer
        // full, and the page with room to spare.
        if !opening {
            self.clicked = Some((Clicked::Closed, false));
        } else if !inside {
            self.clicked = Some((Clicked::Opened(id.to_string(), card.map(str::to_string)), false));
        }
        if !theme::get(cx).reduce_motion {
            match self.unfolds.entry(id.to_string()) {
                Slot::Occupied(half_way) => half_way.get().borrow_mut().turn(opening),
                Slot::Vacant(new) => {
                    new.insert(Rc::new(RefCell::new(Unfold::new(opening))));
                }
            }
        }
        if !self.open_steps.remove(id) {
            self.open_steps.insert(id.to_string());
        }
        self.chosen.insert(id.to_string());
        self.remeasure();
        cx.notify();
    }

    /// The result under this row is to be drawn: it is open, or still folding.
    pub(super) fn is_shown(&self, id: &str) -> bool {
        self.open_steps.contains(id) || self.unfolds.contains_key(id)
    }

    /// At the start of a frame: rows with something opening or folding are laid
    /// out again, and what has arrived is forgotten.
    pub(super) fn open_on(&mut self) {
        if self.unfolds.is_empty() {
            return;
        }
        self.remeasure();
        self.unfolds.retain(|_, unfold| unfold.borrow().is_moving());
    }

    /// How much taller the chat is still going to be, from what is opening now.
    fn to_come(&self) -> f32 {
        self.unfolds.values().map(|unfold| unfold.borrow().to_come()).sum()
    }

    /// How far the page has to go down for what opened to be in view, as far as
    /// it is open now.
    fn to_show(&self, id: &str, card: Option<&String>, end: Option<f32>, cx: &App) -> f32 {
        let Some(result) = self.results.get(id).map(|result| result.borrow()) else {
            return 0.0;
        };
        let t = theme::get(cx);
        let view = self.list.viewport_bounds();
        // The card brings the step into view inside itself at the same time: the
        // page only does what is left once the card is done, and never for what
        // the card's own edge cuts off.
        let (ahead, edge) = card
            .and_then(|key| self.cards.get(key))
            .map_or((0.0, f32::INFINITY), |card| {
                let scroll = card.scroll.borrow();
                (scroll.still_to_go(), scroll.bottom)
            });
        let to_come = self.unfolds.get(id).map_or(0.0, |unfold| unfold.borrow().to_come());
        glide::to_show(
            result.row - ahead - f32::from(t.space.s2),
            (result.bottom - to_come - ahead).min(edge) + f32::from(t.space.s3),
            end,
            (f32::from(view.top()), f32::from(view.bottom())),
            f32::from(t.control.md.height) * 3.0,
        )
    }

    /// A click left something out of view, or empty room at the end: the page
    /// goes there. Asked after the rows have their places in this frame.
    /// `folding`: a card is opening or closing.
    pub(super) fn after_click(&mut self, folding: bool, window: &mut Window, cx: &mut Context<Self>) {
        let t = theme::get(cx);
        let (air, still) = (f32::from(t.space.s3), t.reduce_motion);
        let now = Instant::now();
        let unfolding = self.unfolds.values().any(|unfold| unfold.borrow().is_moving());
        let bottom = f32::from(self.list.viewport_bounds().bottom());
        let end = self.chat_end(air);
        if unfolding && self.glide.is_none() {
            // Along with it, by what this frame opened or folded.
            let by = match &self.clicked {
                Some((Clicked::Opened(id, card), _)) => self.to_show(id, card.as_ref(), end, cx),
                Some((Clicked::Closed, _)) if self.pinned && self.to_come() < 0.0 => {
                    end.map_or(0.0, |end| (end - bottom).min(0.0))
                }
                _ => 0.0,
            };
            self.list.scroll_by(px((by * window.scale_factor()).round() / window.scale_factor()));
        }
        // Its card has brought it into view inside itself.
        let settled = match &self.clicked {
            Some((Clicked::Opened(_, Some(card)), _)) => {
                self.cards.get(card).is_none_or(|card| card.scroll.borrow().still_to_go().abs() < 0.5)
            }
            _ => true,
        };
        // What is left when everything has its height.
        let still_moving = folding || unfolding || !settled;
        if let Some((clicked, _)) = self.clicked.take_if(|(_, drawn)| *drawn && !still_moving) {
            self.glide = match clicked {
                Clicked::Opened(id, card) => {
                    let by = self.to_show(&id, card.as_ref(), end, cx);
                    (by > 0.0).then(|| Glide::new(by, false, now))
                }
                Clicked::Closed => end
                    .filter(|end| self.pinned && *end <= bottom + 0.5)
                    .map(|end| Glide::new((end - bottom).min(0.0), true, now)),
            };
        }
        if let Some((_, drawn)) = &mut self.clicked {
            *drawn = true;
        }
        // A move made here is seen in the next frame, the last one too.
        let more = self.glide.is_some() || self.clicked.is_some();
        if let Some(glide) = &mut self.glide {
            let (step, done) = glide.step(now, window.scale_factor(), still);
            let to_end = glide.to_end;
            self.list.scroll_by(px(step));
            if done {
                self.glide = None;
                if to_end {
                    self.follow_end();
                }
            }
        }
        if more {
            self.draw_again(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

    use super::TranscriptView;

    fn frames(cx: &mut VisualTestContext, count: usize) {
        for _ in 0..count {
            std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    }

    /// Once a step has folded the page is sent to its end. In the one frame
    /// before it was drawn there nothing held the row, and a click on the next
    /// step let it jump by as much as opened (found 2027-01-02).
    #[gpui_kit::test]
    fn a_step_clicked_as_the_page_goes_to_its_end_stays_put(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        });
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let transcript = cx.new(|cx| TranscriptView::new(window, cx));
            view = Some(transcript.clone());
            Root::new(transcript, window, cx)
        });
        cx.simulate_resize(size(px(820.), px(860.))); // theme-exempt: a test window
        let view = view.expect("a view");
        let step = |n: usize| Item::Tool {
            id: format!("s{n}"),
            name: "file_read".into(),
            summary: String::new(),
            status: ToolStatus::Done,
            call: Arc::new(ToolCall {
                tool: "file_read".into(),
                args: format!("{{\"path\": \"src/{n}.rs\"}}").into(),
                args_complete: true,
                result: Some("line 1\n".into()),
                ..ToolCall::default()
            }),
        };
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                // Enough of them for the chat to scroll.
                let items = (0..20)
                    .map(|n| Item::User {
                        id: format!("u{n}"),
                        text: "A question".into(),
                        started_at: Some(1),
                        ended_at: (n < 19).then_some(2),
                        pictures: Vec::new(),
                    })
                    .collect();
                view.show(Transcript { chat_id: "test".into(), title: "Test".into(), items }, cx);
                view.apply(&ChatEvent::TurnStarted { chat_id: "test".into(), turn_id: "t".into(), started_at: 1 }, cx);
                for n in 0..6 {
                    view.apply(&ChatEvent::ItemUpsert { chat_id: "test".into(), item: step(n) }, cx);
                }
            })
        });
        frames(cx, 60);
        let head = cx.debug_bounds("card-head-tools-s0").expect("the card's title").center();
        cx.simulate_click(head, Modifiers::default());
        frames(cx, 60);

        // Held by a click, as it is while a step folds; then sent to the end, and
        // clicked before the next frame.
        cx.update(|_, cx| view.update(cx, |view, _| view.freeze()));
        frames(cx, 5);
        let before = cx.debug_bounds("step-s3").expect("a step in view");
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.follow_end();
                view.toggle_step("s3", Some("tools-s0"), 1.0, cx);
            })
        });
        for frame in 0..10 {
            frames(cx, 1);
            assert_eq!(cx.debug_bounds("step-s3"), Some(before), "frame {frame}");
        }
    }
}
