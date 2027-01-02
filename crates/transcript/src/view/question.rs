//! Where a message goes when the person sends it.
//!
//! It is in the chat the moment it is sent, and the page carries it from the
//! message box to the top in one move, the answer before it going out above.
//! Room is kept under it, so the reply is written into empty space and nothing
//! moves while it is read. Once the reply fills the view the page follows its
//! end. The reader's own scroll takes the page out of these hands at once.
//!
//! A question that has gone out above the view stays gone: when the turn ends
//! and its card folds, the page stops at the line under the question. Only the
//! reader scrolling up brings it back.
//!
//! Only the person's message moves the page. A turn that something else starts
//! (a background command ending, a helper's report) leaves a reader who has
//! scrolled up where they are.

use std::time::Instant;

use aurora_chat_model::Picture;
use aurora_theme as theme;
use gpui_kit::*;

use super::{now_ms, TranscriptView};
use crate::chat::{Opener, SENDING};
use crate::mentions::Chip;
use crate::motion::{Spring, PAGE};
use crate::work_log::card::CardState;
use crate::work_log::entries::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// On its way to the top, or standing there. The list is held at it.
    Held,
    /// The reply has filled the view: the list follows its end.
    Full,
    /// The reader has the page.
    Left,
}

/// The question the page is held at.
pub(super) struct Question {
    id: String,
    hold: Hold,
    /// How far below its place it stands (negative: above it).
    way: Spring,
    /// It has been drawn once with the room it needs, so it can travel.
    placed: bool,
    arrived: bool,
    last: Option<Instant>,
    /// The reader scrolled since the last frame.
    touched: bool,
    /// How far it was past the top when last seen, and how tall its row is.
    past: f32,
    tall: f32,
    /// From its top to the end of its reply.
    whole: f32,
    /// It went out above the view: the page is held at the line under it.
    gone: bool,
    /// Gone, and the page is at the end of the chat: not painted in this frame.
    away: bool,
}

impl Question {
    /// `standing`: it is at the top already.
    fn new(id: String, standing: bool) -> Self {
        Self {
            id,
            hold: Hold::Held,
            way: Spring::default(),
            placed: standing,
            arrived: standing,
            last: None,
            touched: false,
            past: 0.0,
            tall: 0.0,
            whole: 0.0,
            gone: false,
            away: false,
        }
    }

    /// The same one, standing where the page is held at it.
    fn standing(&self) -> Self {
        Self {
            tall: self.tall,
            whole: self.whole,
            gone: self.gone,
            ..Self::new(self.id.clone(), true)
        }
    }

    /// How far under its top the page is held.
    fn lead(&self) -> f32 {
        if self.gone { self.tall } else { 0.0 }
    }
}

impl TranscriptView {
    /// The person sent this message: show it now, before the engine has it.
    /// [`Self::unask`] takes it back if it is refused.
    pub fn ask(
        &mut self,
        chat: &str,
        text: String,
        pictures: Vec<Picture>,
        chips: Vec<Chip>,
        cx: &mut Context<Self>,
    ) {
        if self.chat.id != chat {
            return;
        }
        self.close_unfinished();
        if !self.chat.ask(text, pictures, now_ms()) {
            return;
        }
        // What waited for the last reply is this message now.
        self.forget_waiting(chat, cx);
        if !chips.is_empty() {
            self.chips.insert(SENDING.into(), chips);
        }
        self.hold_still();
        self.rebuild(cx);
        self.carry_up(SENDING.into());
        cx.notify();
    }

    /// Before a new turn: one that broke off is closed.
    fn close_unfinished(&mut self) {
        if self.chat.running || self.chat.is_asking() {
            return;
        }
        let newest = self.entries.iter().rev().find_map(|entry| match entry {
            Entry::User { id, ended_ms, .. } => Some((id, ended_ms)),
            _ => None,
        });
        if let Some((id, None)) = newest {
            self.chat.close_turn_of(id);
        }
    }

    /// The message was not sent.
    pub fn unask(&mut self, cx: &mut Context<Self>) {
        if !self.chat.unask() {
            return;
        }
        self.drop_question();
        self.rebuild(cx);
        self.follow_end();
        cx.notify();
    }

    /// The newest message is being answered again: it goes to the top as if it
    /// had just been sent.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        let newest = self.entries.iter().enumerate().rev().find_map(|(at, entry)| match entry {
            Entry::User { id, .. } => Some((at, id.clone())),
            _ => None,
        });
        let Some((at, id)) = newest else { return };
        self.hold_still();
        self.from_the_box(at);
        self.carry_up(id);
        cx.notify();
    }

    /// A message has opened a turn.
    pub(super) fn opened_by(&mut self, opener: &Opener) {
        if opener.was_shown {
            self.rename(SENDING, &opener.id);
        } else if self.is_at_end() {
            // Sent from elsewhere, to a reader who is at the end.
            self.hold_still();
            self.carry_up(opener.id.clone());
        }
    }

    /// The row of a message gets the engine's id: the same row, so nothing of it
    /// is laid out as new.
    fn rename(&mut self, from: &str, to: &str) {
        for entry in &mut self.entries {
            if let Entry::User { id, .. } = entry {
                if id == from {
                    *id = to.to_string();
                }
            }
        }
        if let Some(question) = self.question.as_mut().filter(|question| question.id == from) {
            question.id = to.to_string();
        }
        if let Some(chips) = self.chips.remove(from) {
            // The engine's own, when they are here already, say the same.
            self.chips.entry(to.to_string()).or_insert(chips);
        }
        for set in [&mut self.long, &mut self.unfolded] {
            if set.remove(from) {
                set.insert(to.to_string());
            }
        }
    }

    /// The page stops following and stays exactly here.
    fn hold_still(&mut self) {
        (self.glide, self.clicked, self.travel) = (None, None, None);
        self.wheel = None;
        let held = self.list.logical_scroll_top();
        self.list.set_follow_mode(FollowMode::Normal);
        if held.item_ix < self.list.item_count() {
            self.list.scroll_to(held);
        }
        self.pinned = false;
        // Room for the whole way, until the first frame has measured it.
        self.room = self.view.height;
        self.remeasure_room();
    }

    /// The row's top at the lower edge of the view, where the message box is.
    fn from_the_box(&self, row: usize) {
        self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.0) });
        self.list.scroll_by(-self.list.viewport_bounds().size.height);
    }

    fn carry_up(&mut self, id: String) {
        // On the way another question's turn is at the top: nothing pins.
        self.head.reset();
        self.question = Some(Question::new(id, false));
    }

    pub(super) fn drop_question(&mut self) {
        self.question = None;
        self.room = px(0.0);
        self.remeasure_room();
    }

    /// Leaving the chat with its newest question at the top, or gone above a
    /// reply that fills the view: which one, to find it so again.
    pub(super) fn note_question(&mut self) {
        let Some(question) = self.question.take().filter(|question| question.hold != Hold::Left) else {
            return;
        };
        self.asked.insert(self.chat.id.clone(), question);
    }

    /// Back in a chat that was left so.
    pub(super) fn find_question(&mut self) {
        let Some(question) = self.asked.remove(&self.chat.id) else { return };
        let newest = self.entries.iter().rev().find_map(|entry| match entry {
            Entry::User { id, .. } => Some(id),
            _ => None,
        });
        if newest == Some(&question.id) {
            // With the view full the page follows the end, as it did.
            self.question = Some(Question { hold: question.hold, ..question.standing() });
            self.stand_at_question();
        }
    }

    /// Put the page at the question it is held at. `false` when it is held at
    /// none.
    pub(super) fn stand_at_question(&mut self) -> bool {
        if !self.is_question_held() {
            return false;
        }
        let Some(row) = self.question_row() else { return false };
        let Some(question) = &mut self.question else { return false };
        *question = question.standing();
        let first = if question.gone { row + 1 } else { row };
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.scroll_to(ListOffset { item_ix: first, offset_in_item: px(0.0) });
        self.room = self.view.height;
        self.remeasure_room();
        true
    }

    /// Whether the reader is at the end of the chat: following it, or at the
    /// newest question with its reply under it.
    pub(super) fn is_at_end(&self) -> bool {
        self.list.is_following_tail() || self.is_question_held()
    }

    /// The question is on its way, or stands at the top with room under it.
    pub(super) fn is_question_held(&self) -> bool {
        self.question.as_ref().is_some_and(|question| question.hold == Hold::Held)
    }

    /// Before the list draws its rows: whether the question went out above the
    /// view and the reader has not scrolled since. It is not painted then: a
    /// card folding can bring the page past its line for the one frame before
    /// it is put back. Asked here, because the list answers nothing while it
    /// makes its rows.
    pub(super) fn note_away(&mut self) {
        let at_end = self.is_at_end() && !self.list.is_scrollbar_dragging();
        if let Some(question) = &mut self.question {
            question.away = at_end && question.gone && !question.touched && question.hold != Hold::Left;
        }
    }

    pub(super) fn is_question_away(&self, id: &str) -> bool {
        self.question.as_ref().is_some_and(|question| question.away && question.id == id)
    }

    /// It has been sent and has not reached the top yet.
    pub(super) fn is_on_its_way(&self) -> bool {
        self.question
            .as_ref()
            .is_some_and(|question| question.hold == Hold::Held && !question.arrived)
    }

    /// The reader clicked something: the page is theirs.
    pub(super) fn leave_question(&mut self) {
        if let Some(question) = &mut self.question {
            question.hold = Hold::Left;
        }
    }

    /// The reader scrolled.
    pub(super) fn touch_question(&mut self) {
        if let Some(question) = &mut self.question {
            question.touched = true;
        }
    }

    /// Where the chat ends, with the room kept under the question.
    pub(super) fn chat_end(&self, air: f32) -> Option<f32> {
        let last = self.entries.len().checked_sub(1)?;
        let end = f32::from(self.list.bounds_for_item(last)?.bottom()) + air;
        let lead = self.question.as_ref().map_or(0.0, Question::lead);
        let kept = self
            .question_top()
            .map(|top| top + lead + f32::from(self.list.viewport_bounds().size.height));
        Some(kept.map_or(end, |kept| kept.max(end)))
    }

    fn question_row(&self) -> Option<usize> {
        let id = &self.question.as_ref()?.id;
        self.entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::User { id: other, .. } if other == id))
    }

    /// The top of the question's row. The list knows no row above the view, so
    /// one just past it is found from the row under it, or from the room at the
    /// end of the chat.
    fn question_top(&self) -> Option<f32> {
        let row = self.question_row()?;
        if let Some(bounds) = self.list.bounds_for_item(row) {
            return Some(f32::from(bounds.top()));
        }
        let question = self.question.as_ref()?;
        let above = |at: usize, height: f32| {
            let bounds = self.list.bounds_for_item(at).filter(|_| height > 0.0)?;
            Some(f32::from(bounds.top()) - height)
        };
        above(row + 1, question.tall).or_else(|| above(self.entries.len(), question.whole))
    }

    /// After the rows have their places in this frame: decide the room under
    /// the question and where the page goes next.
    pub(super) fn hold_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.is_none() {
            return;
        }
        let t = theme::get(cx);
        let (air, still) = (f32::from(t.space.s3), t.reduce_motion);
        let scale = window.scale_factor();
        let whole = |by: f32| (by * scale).round() / scale;
        let now = Instant::now();
        let view = self.list.viewport_bounds();
        let (top, tall) = (f32::from(view.top()), f32::from(view.size.height));
        let row = self.question_row();
        let place = self.question_top();
        // Where the room under the chat begins. A reply that ends far below has
        // not been measured: it is long.
        let end = self
            .list
            .bounds_for_item(self.entries.len())
            .map_or(f32::INFINITY, |room| f32::from(room.top()) + air);
        let busy = self.chat.running
            || self.chat.is_asking()
            || self.cards.values().any(CardState::is_folding);
        let row_height = row.and_then(|row| self.list.bounds_for_item(row)).map(|row| f32::from(row.size.height));
        let dragging = self.list.is_scrollbar_dragging();

        let (Some(place), Some(row)) = (place, row) else {
            match row {
                // Sent while reading far above: it starts at the message box.
                Some(row) if self.question.as_ref().is_some_and(|q| q.hold == Hold::Held && !q.placed) => {
                    self.from_the_box(row);
                    self.draw_again(window, cx);
                }
                Some(_) => {}
                None => self.drop_question(),
            }
            return;
        };
        let Some(question) = &mut self.question else { return };
        if let Some(height) = row_height {
            question.tall = height;
        }
        if end.is_finite() {
            question.whole = end - air - place;
        }
        // All of it above the edge, to the pixel the card leaves it by.
        let out = top - place >= question.tall - f32::from(theme::stroke::HAIRLINE);
        if !question.gone && question.hold != Hold::Held && question.tall > 0.0 && out {
            question.gone = true;
            question.past -= question.tall;
        }
        // From here on, the line the page is held at.
        let place = place + question.lead();
        // How much of the view the question and its reply leave empty; negative
        // when they are taller than it.
        let spare = tall - (end - place);
        let below = place - top;
        if self.pinned {
            // The reader's click holds the page, with room of its own.
            self.room = px(whole(spare.max(0.0)) + air);
            return;
        }

        let mut again = false;
        if (std::mem::take(&mut question.touched) || dragging) && question.hold != Hold::Left {
            question.last = None;
            // Scrolled the way it goes, it goes on from there, no further than its
            // place (`end.rs`). Up is the reader going to look at something.
            let down = below <= whole(question.way.x) + 0.5 && (below >= 0.0 || spare > 0.0);
            if question.hold == Hold::Held && question.placed && down && !dragging {
                question.way = Spring { x: below, v: if below > 0.0 { question.way.v } else { 0.0 } };
            } else {
                question.hold = Hold::Left;
                // Once at the end again, it is taken up again.
                let here = self.list.logical_scroll_top();
                self.list.set_follow_mode(FollowMode::Tail);
                self.list.scroll_to(here);
            }
        }

        match question.hold {
            Hold::Held if !question.placed => {
                question.placed = true;
                question.last = Some(now);
                if below > tall {
                    self.from_the_box(row);
                }
                if let Some(question) = &mut self.question {
                    question.way = Spring::at(if still { 0.0 } else { below.min(tall) });
                }
                again = true;
            }
            Hold::Held => {
                let seconds = question
                    .last
                    .replace(now)
                    .map_or(1.0 / 60.0, |last| now.saturating_duration_since(last).as_secs_f32());
                if still {
                    question.way = Spring::default();
                } else {
                    question.way.step(seconds, PAGE);
                }
                let by = whole(below - whole(question.way.x));
                if by != 0.0 {
                    self.list.scroll_by(px(by));
                    again = true;
                }
                if question.way.is_resting() {
                    question.last = None;
                    question.arrived = true;
                    if spare <= 0.0 && by.abs() <= 1.0 {
                        // From here the end of the reply is what stays in view.
                        question.hold = Hold::Full;
                        self.list.set_follow_mode(FollowMode::Tail);
                        again = true;
                    }
                } else {
                    again = true;
                }
            }
            Hold::Full | Hold::Left => {
                let past = -below;
                // A card folding brings the page back down: it is caught as it
                // reaches the question's place, or the line under one that is
                // gone. Past that line it is put back at once, not carried.
                let coming = question.past - past;
                if self.list.is_following_tail() {
                    if spare > 0.0 || coming > 0.5 && past <= coming * 1.5 {
                        question.hold = Hold::Held;
                        question.placed = true;
                        question.arrived = true;
                        question.way = Spring::at(if question.gone { below.min(0.0) } else { below });
                        question.last = Some(now);
                        // One that is gone is out again with the very next frame:
                        // moved only then, it was seen for two.
                        let to = if question.gone && below > 0.0 {
                            ListOffset { item_ix: row + 1, offset_in_item: px(0.0) }
                        } else {
                            self.list.logical_scroll_top()
                        };
                        self.list.set_follow_mode(FollowMode::Normal);
                        self.list.scroll_to(to);
                        again = true;
                    } else {
                        question.hold = Hold::Full;
                    }
                }
            }
        }

        // The room that makes the question's place the end of the chat. While
        // something changes height, a whole view of it: a card can fold by any
        // amount in one frame, and with too little room the list would push
        // everything down for that frame.
        let held = self.is_question_held();
        if let Some(question) = &mut self.question {
            question.past = -below;
        }
        let room = if held && (busy || again) { tall } else { spare.max(0.0) };
        let room = px(whole(room) + air);
        if f32::from(self.room - room).abs() * scale > 0.5 {
            self.room = room;
            self.remeasure_room();
            again = true;
        }
        if again {
            self.draw_again(window, cx);
        }
    }

    /// What was changed after the rows were drawn is seen in the next frame.
    pub(super) fn draw_again(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            // Fails only once the chat is gone.
            view.update(cx, |_, cx| cx.notify()).ok();
        });
    }
}
