//! Keys, composed text and pointer shapes between GPUI and the page.
use super::Surface;
use crate::engine::{input, Cursor};
use gpui_kit::*;
use std::ops::Range;

/// CEF's event flags for the keys and buttons held down.
pub fn flags(modifiers: gpui_kit::Modifiers, pressed: Option<MouseButton>) -> u32 {
    let held = input::Modifiers { shift: modifiers.shift, control: modifiers.control, alt: modifiers.alt }.flags();
    held | match pressed {
        Some(MouseButton::Left) => 1 << 4,
        Some(MouseButton::Middle) => 1 << 5,
        Some(MouseButton::Right) => 1 << 6,
        _ => 0,
    }
}

pub fn cursor(cursor: Cursor) -> CursorStyle {
    match cursor {
        Cursor::Arrow => CursorStyle::Arrow,
        Cursor::Hand => CursorStyle::PointingHand,
        Cursor::Text => CursorStyle::IBeam,
        Cursor::Crosshair => CursorStyle::Crosshair,
        Cursor::Grab => CursorStyle::OpenHand,
        Cursor::Grabbing => CursorStyle::ClosedHand,
        Cursor::NotAllowed => CursorStyle::OperationNotAllowed,
        Cursor::ResizeSides => CursorStyle::ResizeLeftRight,
        Cursor::ResizeUpDown => CursorStyle::ResizeUpDown,
        Cursor::ResizeCorner => CursorStyle::ResizeUpLeftDownRight,
        Cursor::ResizeOtherCorner => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn modifiers(keystroke: &Keystroke) -> input::Modifiers {
    input::Modifiers { shift: keystroke.modifiers.shift, control: keystroke.modifiers.control, alt: keystroke.modifiers.alt }
}

/// A key that types: its character arrives separately, as text, so whatever
/// the keyboard layout or input method made of it is what the page gets.
fn types(keystroke: &Keystroke) -> bool {
    let held = keystroke.modifiers;
    // Control with Alt is how AltGr arrives on Windows.
    let command = (held.control != held.alt) || held.platform;
    !command
        && !matches!(keystroke.key.as_str(), "enter" | "tab" | "backspace" | "escape" | "delete")
        && keystroke.key_char.as_ref().is_some_and(|c| !c.chars().all(char::is_control))
}

impl Surface {
    pub(super) fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        for event in input::down(&keystroke.key, modifiers(keystroke)) {
            self.page.key(event);
        }
        // A typing key is left to travel on, so GPUI hands its text to the
        // input handler below.
        if !types(keystroke) {
            cx.stop_propagation();
        }
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(up) = input::up(&event.keystroke.key, modifiers(&event.keystroke)) {
            self.page.key(up);
        }
    }
}

impl EntityInputHandler for Surface {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let at = self.composing.unwrap_or(0);
        Some(UTF16Selection { range: at..at, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.map(|length| 0..length)
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if self.composing.take().is_some() {
            self.page.finish_composition();
        }
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, _: &mut Context<Self>) {
        self.composing = None;
        if !text.is_empty() {
            self.page.commit_text(text);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let length = text.encode_utf16().count();
        self.composing = (length > 0).then_some(length);
        self.page.compose_text(text, selected.map_or(length, |range| range.end));
    }

    /// Where the input method puts its window: at the text being composed.
    fn bounds_for_range(&mut self, _: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let (x, y, height) = self.caret;
        let at = self.window_point(x, y);
        Some(Bounds::new(at, size(gpui_kit::px(1.), gpui_kit::px(height as f32)))) // theme-exempt: the text caret's rectangle, told to the input method, never drawn
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}
