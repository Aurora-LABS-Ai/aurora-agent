//! "Add to message": the selected lines go to the message box, from the
//! right-click menu, Ctrl+Shift+L, or a small button beside the selection that
//! lies only where nothing is written. Offered only when the window takes them,
//! never in Aurora Chat.

use super::*;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;

/// Takes a terminal's tab name and the selected words into the message box.
pub type AddText = dyn Fn(&str, &str, &mut Window, &mut App);

/// Cells the button takes: room for its words in the text size.
pub const BUTTON_CELLS: u16 = 17;

/// Where the button goes: the row nearest the selection's end with room after
/// its words, a space clear of them. `used` is how far each row is written.
fn spot(used: &[u16], (first, last): (u16, u16), cols: u16) -> Option<Cell> {
    let rows = used.len() as u16;
    let near = (0..rows).flat_map(|step| {
        [last.checked_add(step), first.checked_sub(step)].into_iter().flatten()
    });
    near.filter(|row| *row < rows).find_map(|row| {
        let used = used[usize::from(row)];
        let col = if used == 0 { 0 } else { used + 1 };
        (col.saturating_add(BUTTON_CELLS) <= cols).then_some((row, col))
    })
}

impl Terminal {
    /// What "Add to message" does, and whether the panel is Aurora Chat's.
    pub(crate) fn offer(&mut self, add: Option<std::rc::Rc<AddText>>, chat_side: bool) {
        self.add = add;
        self.chat_side = chat_side;
    }

    pub(super) fn offers_add(&self) -> bool {
        self.add.is_some() && !self.chat_side
    }

    /// Hand the selection over. `false` when there is nothing to hand over, so
    /// that the key stays the shell's.
    pub(super) fn add_to_message(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.offers_add() {
            return false;
        }
        let Some(add) = self.add.clone() else { return false };
        let text = self.with_screen(|s| s.text()).flatten().unwrap_or_default();
        if text.trim().is_empty() {
            return false;
        }
        let title = self.current().map(|s| s.spec.title.clone()).unwrap_or_default();
        if let Some(grid) = self.grid() {
            grid.lock().deselect();
        }
        cx.notify();
        // After a closing menu has given the keyboard back, so the message box
        // keeps it.
        window.defer(cx, move |window, cx| add(&title, &text, window, cx));
        true
    }

    /// The small button beside the selection, once the drag has ended.
    pub(super) fn add_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.offers_add() || self.drag.is_some() {
            return None;
        }
        let (row, col) = self.with_screen(|s| {
            s.text().filter(|words| !words.trim().is_empty())?;
            let ((first, _), (last, _)) = s.selection()?;
            let used: Vec<u16> = (0..s.size().0).map(|row| s.vt().used(row)).collect();
            spot(&used, (first, last), s.size().1)
        })??;
        let t = theme::get(cx);
        let c = t.color;
        Some(
            div()
                .id("term-add")
                .debug_selector(|| "term-add".into())
                .absolute()
                .left(self.cell.width * f32::from(col))
                .top(self.cell.height * f32::from(row))
                .w(self.cell.width * f32::from(BUTTON_CELLS))
                .h(self.cell.height)
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded(t.radius.sm)
                // Edged, so that it reads as a button and not as terminal words.
                .border(theme::stroke::HAIRLINE)
                .border_color(c.border_strong)
                .bg(c.field)
                .text_role(Role::Quiet, cx)
                .line_height(relative(theme::LINE_TIGHT))
                .text_color(c.text)
                .cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .tooltip(ui::tooltip("Add the selected lines to the message (Ctrl+Shift+L)"))
                // The press is the button's, not the start of a new selection.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|t, _, window, cx| {
                    t.add_to_message(window, cx);
                }))
                .child("Add to message")
                .into_any_element(),
        )
    }

    /// A right click or release handed to a program that uses the mouse.
    pub(super) fn right_button(&mut self, at: Point<Pixels>, down: bool, cx: &mut Context<Self>) {
        let (row, col) = self.at(at);
        let Some(sgr) = self.with_screen(|s| s.vt().sgr_mouse()) else { return };
        let report = if sgr {
            format!("\x1b[<2;{};{}{}", col + 1, row + 1, if down { 'M' } else { 'm' })
        } else {
            // The old form counts from a space and cannot say beyond column 94.
            let cell = |n: u16| char::from(33 + n.min(94) as u8);
            let button = if down { 2 } else { 3 };
            format!("\x1b[M{}{}{}", char::from(32 + button), cell(col), cell(row))
        };
        if let Some(shell) = self.current_mut() {
            shell.send(Request::Write(report));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `*`: GPUI's own `test` attribute would take the plain one's place.
    use super::{spot, BUTTON_CELLS};

    #[test]
    fn the_button_takes_the_nearest_row_with_room_and_covers_nothing() {
        // Beside the last selected row.
        assert_eq!(spot(&[10, 20, 30], (0, 1), 80), Some((1, 21)));
        // A full row is passed over for its neighbour, and an empty one starts
        // at the left.
        assert_eq!(spot(&[80, 80, 0], (1, 1), 80), Some((2, 0)));
        assert_eq!(spot(&[0, 70, 80], (1, 2), 80), Some((0, 0)));
        // No room anywhere: no button.
        assert_eq!(spot(&[80, 70], (0, 1), 80), None);
        assert_eq!(spot(&[5], (0, 0), BUTTON_CELLS), None);
    }
}
