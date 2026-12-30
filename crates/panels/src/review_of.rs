//! Review follows the chat in the middle. "Show in Review" pressed in a chat
//! open beside it turns Review to that chat, under its own project, and the
//! tab says whose it is; the chat in the middle changing, or its own "Show in
//! Review", turns it back.

use aurora_ui as ui;
use gpui_kit::{Context, Window};

use crate::{Dock, Kind, Mount, Tab};

impl Dock {
    /// Review for `chat`, at one changed file. `root` is that chat's project.
    pub fn review_file_of(
        &mut self,
        chat: String,
        root: String,
        title: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.turn_review(Some((chat, root)), window, cx);
        let opened = self.open_review_at(path, window, cx);
        self.retitle(Kind::Review, "", &format!("Review \u{00b7} {title}"), cx);
        opened
    }

    /// Whose changes Review is to show. `None`: the chat in the middle.
    pub(crate) fn turn_review(
        &mut self,
        of: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.registry.review_of == of {
            return;
        }
        self.registry.review_of = of;
        if self.registry.review_of.is_none() {
            self.retitle(Kind::Review, "", Kind::Review.label(), cx);
        }
        if self.review().is_some() {
            self.page = Mount::empty();
            self.sync(window, cx);
        }
    }

    pub(crate) fn open_review_at(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.open(Tab::panel(Kind::Review), window, cx) {
            ui::toast(window, cx, ui::Tone::Danger, "Review could not be opened.");
            return false;
        }
        if let Some(review) = self.review() {
            review.update(cx, |review, cx| review.focus(path, cx));
        }
        true
    }
}
