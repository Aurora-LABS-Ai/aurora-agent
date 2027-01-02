//! Home, End, PageUp and PageDown, while the chat has the keyboard. They are the
//! reader scrolling: up brings the pinned question back, End follows the reply
//! again. The message box keeps its own keys, since it holds the keyboard when
//! it is typed in.

use aurora_theme as theme;
use gpui_kit::*;

use super::TranscriptView;

impl TranscriptView {
    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A message being rewritten has keys of its own.
        if self.editing.is_some() && !self.focus.is_focused(window) {
            return;
        }
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        // A page keeps a little of the one before it in view.
        let page = (self.list.viewport_bounds().size.height - theme::EDGE_FADE * 2.0).max(theme::EDGE_FADE);
        if matches!(key.key.as_str(), "pageup" | "pagedown" | "home" | "end") {
            // A key takes the page from a turn of the wheel still under way.
            self.wheel = None;
        }
        match key.key.as_str() {
            "pageup" => self.list.scroll_by(-page),
            "pagedown" => {
                self.list.scroll_by(page);
                self.stop_at_the_end();
            }
            "home" => {
                self.list.pause_following_tail();
                self.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            }
            "end" => self.follow_end(),
            _ => return,
        }
        if key.key != "end" {
            self.release();
            let up = matches!(key.key.as_str(), "pageup" | "home");
            self.hand(f32::from(if up { -page } else { page }));
        }
        cx.stop_propagation();
        cx.notify();
    }
}
