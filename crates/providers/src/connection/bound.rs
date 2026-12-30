//! A text field that shows a stored value: typing saves it, and a change made
//! elsewhere (another field, the format picker) shows up in it.

use aurora_ui as ui;
use gpui_kit::*;

use super::ConnectionTab;

pub struct Bound {
    pub input: Entity<ui::InputState>,
    /// The stored value this field last saw.
    seen: String,
}

impl Bound {
    pub fn new(
        value: String,
        placeholder: &'static str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<ConnectionTab>,
    ) -> Self {
        let shown = value.clone();
        let input = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked)
                .default_value(shown)
        });
        Self { input, seen: value }
    }

    /// Put the stored value back at the next draw, whatever was typed.
    pub fn forget(&mut self) {
        self.seen = "\0".into();
    }

    /// Only with nothing left to save, or the letters still on their way to the
    /// store would be overwritten by what was there before them.
    pub fn follow(&mut self, stored: &str, pending: usize, window: &mut Window, cx: &mut App) {
        if pending > 0 || self.seen == stored {
            return;
        }
        self.seen = stored.to_string();
        if self.input.read(cx).value().as_ref() != stored {
            let value = stored.to_string();
            self.input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }
}
