//! Text selected with the mouse: hold the button, drag over the text, let go,
//! and it is on the clipboard.
//!
//! While the app has the mouse (so that clicks work), the terminal's own
//! drag-to-select never happens: the drag comes to the app instead. So the
//! app does the selecting itself, the way a terminal does it: from the cell
//! the button went down on to the cell the pointer is on, row after row,
//! over what is drawn on the screen. What is lit is what is copied.
//!
//! A selection stays inside the part of the screen it began in (the chat,
//! an open window, the message box), so a drag in a window never picks up
//! the dimmed chat beside it.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

/// How long the copied text stays lit after the button is let go, so it is
/// seen what was taken. Not longer: the chat may move under it.
const SHOWN_FOR: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The button is down and the pointer has not left its cell: still a
    /// click, if it is let go here.
    Pressed,
    Dragging,
    /// Let go: the next frame reads the text off the screen and copies it.
    Released,
    Copied(Instant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Where the button went down, and where the pointer is now.
    anchor: (u16, u16),
    head: (u16, u16),
    /// The part of the screen it began in and stays in. `None`: the press was
    /// on something with no text to take (a window's edge, beside a window),
    /// so it can only be a click.
    within: Option<Rect>,
    state: State,
}

impl Selection {
    /// The button went down at `at`.
    pub fn press(at: (u16, u16), within: Option<Rect>) -> Self {
        Self { anchor: at, head: at, within: within.filter(|r| !r.is_empty()), state: State::Pressed }
    }

    /// The pointer moved to `at` with the button held.
    pub fn drag(&mut self, at: (u16, u16)) {
        let Some(within) = self.within else { return };
        if !matches!(self.state, State::Pressed | State::Dragging) {
            return;
        }
        self.head = (at.0.clamp(within.x, within.right() - 1), at.1.clamp(within.y, within.bottom() - 1));
        if self.head != self.anchor {
            self.state = State::Dragging;
        }
    }

    /// The button was let go. `true`: it never left its cell, so this was a
    /// click. `false`: text was selected, and the next frame copies it.
    pub fn release(&mut self) -> bool {
        match self.state {
            State::Pressed => true,
            State::Dragging => {
                self.state = State::Released;
                false
            }
            State::Released | State::Copied(_) => false,
        }
    }

    /// Whether the button is still held.
    pub fn held(&self) -> bool {
        matches!(self.state, State::Pressed | State::Dragging)
    }

    /// Whether there is nothing more to show: copied, and shown long enough.
    pub fn over(&self) -> bool {
        matches!(self.state, State::Copied(at) if at.elapsed() >= SHOWN_FOR)
    }

    pub fn copied(&mut self) {
        self.state = State::Copied(Instant::now());
    }

    /// Each selected row: its `y`, and its first and last column.
    fn rows(&self) -> Vec<(u16, u16, u16)> {
        let Some(within) = self.within else { return Vec::new() };
        if self.state == State::Pressed {
            return Vec::new();
        }
        // In reading order, whichever way the drag went.
        let (from, to) = if (self.anchor.1, self.anchor.0) <= (self.head.1, self.head.0) { (self.anchor, self.head) } else { (self.head, self.anchor) };
        (from.1..=to.1)
            .map(|y| {
                let first = if y == from.1 { from.0 } else { within.x };
                let last = if y == to.1 { to.0 } else { within.right() - 1 };
                (y, first, last)
            })
            .collect()
    }

    /// Light the selected cells of the drawn frame.
    pub fn paint(&self, buf: &mut Buffer) {
        for (y, first, last) in self.rows() {
            for x in first..=last {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.modifier.toggle(Modifier::REVERSED);
                }
            }
        }
    }

    /// The text to copy, once the button was let go: read from the frame as
    /// drawn (before [`Self::paint`] or after, the letters are the same).
    pub fn take(&self, buf: &Buffer) -> Option<String> {
        (self.state == State::Released).then(|| self.text(buf))
    }

    /// The selected text as it should land in another program: each row
    /// without the chat's rail in front of it or the padding behind it, and
    /// without the margin every row shares.
    fn text(&self, buf: &Buffer) -> String {
        let left = self.within.map_or(0, |within| within.x);
        // (the row's text, whether it starts at the left edge)
        let mut rows: Vec<(String, bool)> = Vec::new();
        for (y, first, last) in self.rows() {
            let mut text = String::new();
            let mut skip = 0usize;
            for x in first..=last {
                // A wide character fills two cells; the second holds nothing
                // of its own.
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let symbol = buf.cell((x, y)).map_or(" ", |cell| cell.symbol());
                skip = symbol.width().saturating_sub(1);
                text.push_str(if symbol.is_empty() { " " } else { symbol });
            }
            let whole = first == left;
            let text = if whole { without_rail(&text) } else { text };
            rows.push((text.trim_end().to_string(), whole));
        }
        let margin = rows
            .iter()
            .filter(|(text, whole)| *whole && !text.is_empty())
            .map(|(text, _)| text.len() - text.trim_start_matches(' ').len())
            .min()
            .unwrap_or(0);
        let mut lines: Vec<&str> = rows.iter().map(|(text, whole)| if *whole && text.len() >= margin { &text[margin..] } else { text.as_str() }).collect();
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        let first = lines.iter().position(|line| !line.is_empty()).unwrap_or(0);
        lines[first..].join("\n")
    }
}

/// A row without the rail the chat draws down its left side (`  │  `, and
/// `│ ` again before an opened step's lines): that is the screen's own
/// drawing, never part of the text.
fn without_rail(row: &str) -> String {
    let lead = row.len() - row.trim_start_matches([' ', '│']).len();
    match row[..lead].rfind('│') {
        Some(at) => {
            let rest = &row[at + '│'.len_utf8()..];
            rest.strip_prefix(' ').unwrap_or(rest).to_string()
        }
        None => row.to_string(),
    }
}

/// What the footer says after a copy.
pub fn said(text: &str) -> String {
    match text.lines().count() {
        0 | 1 => match text.chars().count() {
            1 => "Copied 1 character.".to_string(),
            n => format!("Copied {n} characters."),
        },
        n => format!("Copied {n} lines."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(rows: &[&str]) -> Buffer {
        Buffer::with_lines(rows.iter().copied())
    }

    fn dragged(from: (u16, u16), to: (u16, u16), within: Rect) -> Selection {
        let mut s = Selection::press(from, Some(within));
        s.drag(to);
        s
    }

    #[test]
    fn a_press_let_go_in_place_is_a_click_and_a_drag_is_not() {
        let within = Rect::new(0, 0, 20, 4);
        let mut s = Selection::press((3, 1), Some(within));
        assert!(s.held());
        assert!(s.release(), "the pointer never left the cell");

        let mut s = dragged((3, 1), (9, 1), within);
        assert!(!s.release(), "text was selected: nothing is clicked");
        assert!(!s.held());
    }

    #[test]
    fn a_drag_takes_the_text_from_the_first_cell_to_the_last_across_rows() {
        let buf = screen(&["the first row here  ", "the second row      ", "and the third one   "]);
        let within = Rect::new(0, 0, 20, 3);
        let mut s = dragged((4, 0), (6, 2), within);
        assert_eq!(s.take(&buf), None, "nothing is copied while the button is held");
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("first row here\nthe second row\nand the"));
        // Dragged upwards, it is the same text.
        let mut s = dragged((6, 2), (4, 0), within);
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("first row here\nthe second row\nand the"));
    }

    #[test]
    fn the_chats_rail_and_shared_margin_are_not_part_of_the_text() {
        let buf = screen(&[
            "  │  › Run  cargo test       ",
            "  │  │ running 3 tests        ",
            "  │  │   test a ... ok        ",
            "  │                           ",
            "     The answer starts here.  ",
        ]);
        let within = Rect::new(0, 0, 30, 5);
        let mut s = dragged((0, 1), (29, 2), within);
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("running 3 tests\n  test a ... ok"), "the indentation inside the output is kept");

        let mut s = dragged((0, 3), (29, 4), within);
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("The answer starts here."));
    }

    #[test]
    fn a_selection_stays_inside_the_part_of_the_screen_it_began_in() {
        // A window over the chat: columns 6..16 of rows 1..3.
        let buf = screen(&["chat chat chat chat chat", "chat  first line  chat  ", "chat  second one  chat  ", "chat chat chat chat chat"]);
        let within = Rect::new(6, 1, 10, 2);
        let mut s = dragged((6, 1), (23, 3), within);
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("first line\nsecond one"));
    }

    #[test]
    fn a_wide_character_is_copied_once() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 12, 1));
        buf.set_string(0, 0, "日本語 ok", ratatui::style::Style::default());
        let mut s = dragged((0, 0), (11, 0), Rect::new(0, 0, 12, 1));
        s.release();
        assert_eq!(s.take(&buf).as_deref(), Some("日本語 ok"));
    }

    #[test]
    fn a_press_where_there_is_no_text_can_only_be_a_click() {
        let mut s = Selection::press((3, 1), None);
        s.drag((9, 2));
        assert!(s.release(), "still a click");
    }

    #[test]
    fn the_footer_says_how_much_was_copied() {
        assert_eq!(said("cargo test"), "Copied 10 characters.");
        assert_eq!(said("a\nb\nc"), "Copied 3 lines.");
    }
}
