//! What you type into the message box.
//!
//! Several lines: Shift+Enter or Ctrl+J starts a new one, and a pasted block
//! keeps its line breaks (the app hands a paste over as text, never as Enter
//! keys: `App::on_events`). Positions are in characters, never bytes, and
//! columns are measured as the terminal draws them, so Bengali, CJK and
//! emoji keep the cursor where the letter ends. The cursor still steps
//! through an emoji made of several characters one character at a time.

use std::ops::Range;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Composer {
    chars: Vec<char>,
    /// Between characters: 0 is before the first.
    cursor: usize,
    /// The column ↑ and ↓ aim for, kept while moving through short rows.
    want_col: Option<usize>,
    /// Pictures pasted from the clipboard, shown as "image 1", "image 2" pills.
    images: Vec<PastedImage>,
}

/// One pasted picture, as PNG bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The part of the text the box shows, and where the cursor is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub lines: Vec<String>,
    /// Column and row inside `lines`.
    pub cursor: (usize, usize),
}

fn columns(c: char) -> usize {
    c.width().unwrap_or(0)
}

impl Composer {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// Nothing to send: no words and no pictures.
    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.chars.iter().all(|c| c.is_whitespace())
    }

    pub fn images(&self) -> &[PastedImage] {
        &self.images
    }

    pub fn add_image(&mut self, image: PastedImage) {
        self.images.push(image);
    }

    /// The message as the engine reads it: the words, then one
    /// `<aurora_image>` marker per picture (`appendImageMarkers` in the
    /// window's `image-markers.ts`), which the engine saves into the chat.
    pub fn message(&self) -> String {
        use base64::Engine as _;
        let text = self.text().trim().to_string();
        let markers: Vec<String> = self
            .images
            .iter()
            .map(|image| {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&image.png);
                format!("<aurora_image media_type=\"image/png\">{b64}</aurora_image>")
            })
            .collect();
        match (text.is_empty(), markers.is_empty()) {
            (_, true) => text,
            (true, false) => markers.join("\n"),
            (false, false) => format!("{text}\n\n{}", markers.join("\n")),
        }
    }

    pub fn set(&mut self, text: &str) {
        self.chars = clean(text).chars().collect();
        self.cursor = self.chars.len();
        self.want_col = None;
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
        self.want_col = None;
        self.images.clear();
    }

    pub fn insert(&mut self, text: &str) {
        let added: Vec<char> = clean(text).chars().collect();
        let count = added.len();
        self.chars.splice(self.cursor..self.cursor, added);
        self.cursor += count;
        self.want_col = None;
    }

    pub fn newline(&mut self) {
        self.insert("\n");
    }

    /// Put a message that could not be sent back into the box: by itself
    /// when the box is empty, else in front of what was typed since, on its
    /// own line, with its pictures first. The cursor stays on the letter it
    /// was on.
    pub fn put_back(&mut self, earlier: Composer) {
        if self.is_empty() {
            *self = earlier;
            self.cursor = self.chars.len();
            self.want_col = None;
            return;
        }
        let mut chars = earlier.chars;
        chars.push('\n');
        self.cursor += chars.len();
        chars.append(&mut self.chars);
        self.chars = chars;
        let mut images = earlier.images;
        images.append(&mut self.images);
        self.images = images;
        self.want_col = None;
    }

    /// At the start of the text, Backspace takes the last picture away.
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        } else {
            self.images.pop();
        }
        self.want_col = None;
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
        self.want_col = None;
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
        self.want_col = None;
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
        self.want_col = None;
    }

    /// Home and End work on the row the cursor is on, as drawn at `width`.
    pub fn home(&mut self, width: usize) {
        let rows = self.rows(width);
        self.cursor = rows[self.row_of(&rows)].start;
        self.want_col = None;
    }

    pub fn end(&mut self, width: usize) {
        let rows = self.rows(width);
        self.cursor = self.last_place(&rows, self.row_of(&rows));
        self.want_col = None;
    }

    /// ↑: to the row above, keeping the column. `false` on the first row, so
    /// the screen can use the key for something else.
    pub fn up(&mut self, width: usize) -> bool {
        self.vertical(width, false)
    }

    /// ↓: to the row below. `false` on the last row.
    pub fn down(&mut self, width: usize) -> bool {
        self.vertical(width, true)
    }

    fn vertical(&mut self, width: usize, down: bool) -> bool {
        let rows = self.rows(width);
        let row = self.row_of(&rows);
        let target = match (down, row) {
            (true, r) if r + 1 < rows.len() => r + 1,
            (false, r) if r > 0 => r - 1,
            _ => return false,
        };
        let col = self.want_col.unwrap_or_else(|| self.width_of(rows[row].start..self.cursor));
        self.want_col = Some(col);
        self.cursor = self.at_column(&rows, target, col);
        true
    }

    /// The furthest the cursor can sit on row `row` and still be on it. A
    /// row that ends where the text was wrapped (no line break there) ends
    /// at the very character the next row starts with, and a cursor there
    /// belongs to the next row; so on such a row the last place is one
    /// character earlier.
    fn last_place(&self, rows: &[Range<usize>], row: usize) -> usize {
        let wrapped = rows.get(row + 1).is_some_and(|next| next.start == rows[row].end);
        if wrapped {
            rows[row].end.saturating_sub(1).max(rows[row].start)
        } else {
            rows[row].end
        }
    }

    /// The place on row `row` at column `col`, or the row's last place when
    /// it is shorter.
    fn at_column(&self, rows: &[Range<usize>], row: usize, col: usize) -> usize {
        let last = self.last_place(rows, row);
        let mut at = rows[row].start;
        while at < last && self.width_of(rows[row].start..at + 1) <= col {
            at += 1;
        }
        at
    }

    /// Put the cursor where a click landed: `col` and `row` count inside the
    /// rows [`Self::view`] shows at this `width` and `max_rows`.
    pub fn place(&mut self, col: usize, row: usize, width: usize, max_rows: usize) {
        let rows = self.rows(width);
        let top = (self.row_of(&rows) + 1).saturating_sub(max_rows.max(1));
        self.cursor = self.at_column(&rows, (top + row).min(rows.len() - 1), col);
        self.want_col = None;
    }

    /// Ctrl+W: the word before the cursor, and the spaces after it.
    pub fn delete_word(&mut self) {
        let mut start = self.cursor;
        while start > 0 && self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        self.chars.drain(start..self.cursor);
        self.cursor = start;
        self.want_col = None;
    }

    /// Columns a run of the text takes on screen. Measured as the terminal
    /// draws it: an emoji made of several characters (a heart with its
    /// colour mark, a family) is one picture two columns wide, not the sum
    /// of its parts, so anything beyond plain letters is measured as a whole.
    fn width_of(&self, range: Range<usize>) -> usize {
        let run = &self.chars[range];
        if run.iter().all(char::is_ascii) {
            return run.iter().map(|c| columns(*c)).sum();
        }
        run.iter().collect::<String>().width()
    }

    /// The text as drawn rows, `width` columns wide: character ranges, the
    /// line break itself in none of them. A long line breaks after its last
    /// space, or mid-word when it has none. Always at least one row.
    pub fn rows(&self, width: usize) -> Vec<Range<usize>> {
        let width = width.max(1);
        let mut rows = Vec::new();
        let (mut start, mut last_space) = (0, None);
        for (i, c) in self.chars.iter().enumerate() {
            if *c == '\n' {
                rows.push(start..i);
                (start, last_space) = (i + 1, None);
                continue;
            }
            if i > start && self.width_of(start..i + 1) > width {
                // Break after the last space when the row has one, so words
                // stay whole; the characters after it start the next row.
                let cut = last_space.map_or(i, |space: usize| space + 1);
                rows.push(start..cut);
                start = cut;
                last_space = None;
            }
            if *c == ' ' {
                last_space = Some(i);
            }
        }
        rows.push(start..self.chars.len());
        rows
    }

    /// The row the cursor is on: the last one that starts at or before it (a
    /// cursor at a soft break belongs to the row it will type into).
    fn row_of(&self, rows: &[Range<usize>]) -> usize {
        rows.iter().rposition(|row| row.start <= self.cursor).unwrap_or(0)
    }

    /// How many rows the text takes at `width`.
    pub fn row_count(&self, width: usize) -> usize {
        self.rows(width).len()
    }

    /// At most `max_rows` rows of the text with the cursor in view.
    pub fn view(&self, width: usize, max_rows: usize) -> View {
        let rows = self.rows(width);
        let row = self.row_of(&rows);
        let max_rows = max_rows.max(1);
        // The cursor's row is the last one shown once the text is taller
        // than the box.
        let top = (row + 1).saturating_sub(max_rows);
        let lines = rows
            .iter()
            .skip(top)
            .take(max_rows)
            .map(|r| self.chars[r.clone()].iter().collect())
            .collect();
        View { lines, cursor: (self.width_of(rows[row].start..self.cursor), row - top) }
    }
}

/// Typed or pasted text as the box keeps it: one kind of line break, tabs as
/// spaces (a tab's width depends on where it lands, which the cursor could
/// not follow), and no other control characters.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(text: &str) -> Composer {
        let mut c = Composer::default();
        c.insert(text);
        c
    }

    #[test]
    fn typing_editing_and_moving_by_letter() {
        let mut c = with("helo");
        c.left();
        c.insert("l");
        assert_eq!(c.text(), "hello");
        c.home(40);
        c.delete();
        c.end(40);
        c.backspace();
        assert_eq!(c.text(), "ell");
    }

    #[test]
    fn a_pasted_block_keeps_its_lines() {
        let c = with("line one\r\nline two\rthree\tx\u{7}");
        assert_eq!(c.text(), "line one\nline two\nthree    x");
        assert_eq!(c.row_count(40), 3);
    }

    #[test]
    fn letters_not_bytes() {
        let mut c = with("আলো");
        c.left();
        c.backspace();
        assert_eq!(c.text(), "আো");
    }

    #[test]
    fn ctrl_w_takes_the_last_word() {
        let mut c = with("fix the parser  ");
        c.delete_word();
        assert_eq!(c.text(), "fix the ");
    }

    #[test]
    fn pictures_ride_after_the_words_as_markers_and_backspace_removes_them() {
        let mut c = Composer::default();
        c.add_image(PastedImage { png: vec![1, 2, 3], width: 1, height: 1 });
        assert!(!c.is_empty(), "a picture alone can be sent");
        assert_eq!(c.message(), "<aurora_image media_type=\"image/png\">AQID</aurora_image>");
        c.insert("what is this ");
        assert_eq!(c.message(), "what is this\n\n<aurora_image media_type=\"image/png\">AQID</aurora_image>");
        c.home(40);
        c.backspace();
        assert!(c.images().is_empty());
        assert_eq!(c.text(), "what is this ");
    }

    #[test]
    fn long_lines_wrap_at_a_space_and_long_words_are_cut() {
        let c = with("one two three");
        let rows: Vec<String> = c.rows(8).iter().map(|r| c.chars[r.clone()].iter().collect()).collect();
        assert_eq!(rows, ["one two ", "three"]);
        let c = with("abcdefghij");
        assert_eq!(c.rows(4), [0..4, 4..8, 8..10]);
        assert_eq!(with("").rows(10), [0..0], "an empty box is one empty row");
        assert_eq!(with("a\n").rows(10), [0..1, 2..2], "a new line is a row to type on");
    }

    #[test]
    fn up_and_down_keep_the_column_and_say_when_there_is_no_row() {
        let mut c = with("first line\nab\nthird line");
        assert!(!c.down(40), "already on the last row");
        assert!(c.up(40));
        assert_eq!(c.view(40, 8).cursor, (2, 1), "the short row holds it at its end");
        assert!(c.up(40));
        assert_eq!(c.view(40, 8).cursor, (10, 0), "and the column comes back on a longer row");
        assert!(!c.up(40), "already on the first row");
    }

    #[test]
    fn the_cursor_column_counts_what_the_terminal_draws() {
        let mut c = with("日本");
        assert_eq!(c.view(40, 8).cursor, (4, 0), "two wide letters are four columns");
        c.set("e\u{301}x");
        assert_eq!(c.view(40, 8).cursor, (2, 0), "a joining accent takes no column");
    }

    /// A line wrapped at a space: the row above ends at the very character
    /// the row below starts with. ↑ used to land there, which is still the
    /// lower row, and every further ↑ did the same.
    #[test]
    fn up_reaches_the_row_above_across_a_wrap() {
        let mut c = with("one twoooo");
        assert_eq!(c.rows(6), [0..4, 4..10]);
        assert_eq!(c.view(6, 8).cursor, (6, 1));
        assert!(c.up(6));
        assert_eq!(c.view(6, 8).cursor.1, 0, "the cursor is on the first row now");
        assert!(!c.up(6), "and that is the top");
        // End on a wrapped row stays on that row too.
        c.end(6);
        assert_eq!(c.view(6, 8).cursor.1, 0);
        c.place(40, 0, 6, 8);
        assert_eq!(c.view(6, 8).cursor.1, 0, "a click past its end as well");
    }

    #[test]
    fn an_emoji_of_several_characters_is_measured_as_the_one_picture_it_is() {
        let mut c = with("a\u{2764}\u{fe0f}b");
        assert_eq!(c.view(40, 8).cursor, (4, 0), "a, a two-column heart, b");
        c.set("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}x");
        assert_eq!(c.view(40, 8).cursor, (3, 0), "a family is one two-column picture, then x");
    }

    #[test]
    fn a_message_put_back_goes_in_front_of_what_was_typed_since() {
        let mut sent = with("first message");
        sent.add_image(PastedImage { png: vec![1], width: 1, height: 1 });
        let mut c = Composer::default();
        c.put_back(sent.clone());
        assert_eq!((c.text().as_str(), c.images().len()), ("first message", 1), "an empty box simply gets it back");

        let mut c = with("typed since");
        c.left();
        c.put_back(sent);
        assert_eq!(c.text(), "first message\ntyped since");
        assert_eq!(c.images().len(), 1);
        c.insert("|");
        assert_eq!(c.text(), "first message\ntyped sinc|e", "the cursor is still where it was");
    }

    #[test]
    fn a_click_puts_the_cursor_on_the_letter_under_it() {
        let mut c = with("first line\nab\nthird line");
        c.place(3, 0, 40, 8);
        c.insert("|");
        assert_eq!(c.text(), "fir|st line\nab\nthird line");
        c.place(30, 1, 40, 8);
        c.insert("|");
        assert_eq!(c.text(), "fir|st line\nab|\nthird line", "past the end of a row: its end");
        c.place(0, 9, 40, 8);
        c.insert("|");
        assert!(c.text().ends_with("\n|third line"), "below the last row: the last row");
    }

    #[test]
    fn a_tall_message_shows_the_rows_around_the_cursor() {
        let mut c = with("1\n2\n3\n4\n5");
        let v = c.view(40, 3);
        assert_eq!((v.lines, v.cursor), (vec!["3".to_string(), "4".into(), "5".into()], (1, 2)));
        c.up(40);
        c.up(40);
        c.up(40);
        let v = c.view(40, 3);
        assert_eq!((v.lines, v.cursor), (vec!["1".to_string(), "2".into(), "3".into()], (1, 1)));
    }
}
