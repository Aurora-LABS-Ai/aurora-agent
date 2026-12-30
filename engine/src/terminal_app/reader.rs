//! A window for reading something long: the whole of a thought or a command's
//! output ("show all" under a step), and the help page.
//!
//! An opened step shows only a few lines, so the chat never grows out of
//! reach; this is where the rest is read. The wheel, ↑ ↓, PgUp and PgDn
//! scroll it; Esc, Enter or a click beside it closes it.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::chat::{cut, ADD_BG, DEL_BG, OUTCOME_BAD, OUTCOME_GOOD};
use super::paint::{fill, panel, put, style};
use super::theme::Theme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reader {
    pub title: String,
    /// What is read. A line's first character says how it is drawn: '+' and
    /// '-' are a diff's lines, anything else is plain.
    pub lines: Vec<String>,
    /// The first drawn row on screen.
    top: usize,
    /// Start at the end: a thought still being written is read from its
    /// newest line.
    from_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderLayout {
    pub frame: Rect,
    pub close: Rect,
    /// Where the lines are: what a drag selects in.
    pub body: Rect,
    /// The lines cut to the window's width.
    rows: Vec<String>,
}

impl Reader {
    pub fn new(title: impl Into<String>, lines: Vec<String>, from_end: bool) -> Self {
        Self { title: title.into(), lines, top: 0, from_end }
    }

    /// Scroll by `by` rows, stopping at both ends.
    pub fn scroll(&mut self, by: isize, layout: &ReaderLayout) {
        let max = layout.rows.len().saturating_sub(layout.body.height as usize);
        self.top = self.top.saturating_add_signed(by).min(max);
        self.from_end = false;
    }

    /// One page, less a line of overlap.
    pub fn page(&mut self, down: bool, layout: &ReaderLayout) {
        let by = layout.body.height.saturating_sub(1).max(1) as isize;
        self.scroll(if down { by } else { -by }, layout);
    }

    pub fn to_end(&mut self, end: bool, layout: &ReaderLayout) {
        self.scroll(if end { isize::MAX / 2 } else { isize::MIN / 2 }, layout);
    }
}

/// Where the window goes: most of the screen, with a margin so the chat
/// behind it stays visible at the edges.
pub fn layout(area: Rect, reader: &mut Reader) -> ReaderLayout {
    let width = area.width.saturating_sub(8).clamp(20.min(area.width), 110);
    let height = area.height.saturating_sub(4).max(6.min(area.height));
    let frame = Rect::new(area.x + area.width.saturating_sub(width) / 2, area.y + area.height.saturating_sub(height) / 2, width, height);
    let body = Rect::new(frame.x + 1, frame.y + 2, width.saturating_sub(2), height.saturating_sub(4));
    let text_w = body.width.saturating_sub(2).max(1) as usize;
    let mut rows = Vec::new();
    for line in &reader.lines {
        let (mark, text) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
        // A long line continues on the next row, keeping its mark.
        for piece in cut(text, text_w) {
            rows.push(format!("{mark}{piece}"));
        }
    }
    let max = rows.len().saturating_sub(body.height as usize);
    reader.top = if reader.from_end { max } else { reader.top.min(max) };
    ReaderLayout { frame, close: Rect::new(frame.right().saturating_sub(5), frame.y, 4, 1), body, rows }
}

pub fn draw(buf: &mut Buffer, theme: &Theme, reader: &Reader, layout: &ReaderLayout) {
    let r = layout.frame;
    let back = Some(panel(theme));
    fill(buf, r, style(theme, theme.ink, back));
    put(buf, r.x + 1, r.y, &reader.title, r.width.saturating_sub(7), style(theme, theme.ink, back).add_modifier(Modifier::BOLD));
    put(buf, layout.close.x, layout.close.y, "esc", 3, style(theme, theme.faint, back));
    let body = layout.body;
    for (i, row) in layout.rows.iter().skip(reader.top).take(body.height as usize).enumerate() {
        let y = body.y + i as u16;
        let (mark, text) = row.split_at(row.chars().next().map_or(0, char::len_utf8));
        match mark {
            "+" => {
                fill(buf, Rect::new(body.x, y, body.width, 1), style(theme, OUTCOME_GOOD, Some(ADD_BG)));
                put(buf, body.x, y, &format!("+ {text}"), body.width, style(theme, OUTCOME_GOOD, Some(ADD_BG)));
            }
            "-" => {
                fill(buf, Rect::new(body.x, y, body.width, 1), style(theme, OUTCOME_BAD, Some(DEL_BG)));
                put(buf, body.x, y, &format!("- {text}"), body.width, style(theme, OUTCOME_BAD, Some(DEL_BG)));
            }
            _ => {
                put(buf, body.x, y, &format!("  {text}"), body.width, style(theme, theme.dim, back));
            }
        }
    }
    let shown_to = (reader.top + body.height as usize).min(layout.rows.len());
    let place = if layout.rows.len() > body.height as usize { format!("   {}–{} of {}", reader.top + 1, shown_to, layout.rows.len()) } else { String::new() };
    put(
        buf,
        r.x + 1,
        r.bottom().saturating_sub(1),
        &format!("Wheel, ↑ ↓, PgUp, PgDn scroll · Esc or a click outside closes{place}"),
        r.width.saturating_sub(2),
        style(theme, theme.faint, back),
    );
}

/// The help page's lines: every key and command, in the order they are
/// needed.
pub fn help() -> Reader {
    let picture = super::home::PICTURE_KEY;
    let mut lines: Vec<String> = vec![" Commands: type / in the message box".into(), String::new()];
    lines.extend(super::commands::ALL.iter().map(|(_, name, what)| format!("   /{name:<14}{what}")));
    lines.extend([String::new(), " Keys".to_string(), String::new()]);
    let keys: [(&str, &str); 14] = [
        ("Enter", "Send. While Aurora works: add the message to the running turn"),
        // Windows Terminal keeps Alt+Enter for its own full screen.
        ("Shift+Enter", if cfg!(windows) { "A new line in the message (also Ctrl+J)" } else { "A new line in the message (also Ctrl+J and Alt+Enter)" }),
        ("Esc", "Close a window or a list. With none open: stop the turn"),
        ("Ctrl+B", "Send the running command to the background; Aurora carries on"),
        ("Tab", "Switch between Agent and Plan"),
        ("↑ ↓", "Move through a list. With the box empty: through the steps"),
        ("PgUp PgDn", "Scroll the chat. End goes back to the newest line"),
        (picture, "Add a picture from the clipboard"),
        ("Ctrl+T", "Next theme"),
        ("Ctrl+W", "Delete the word before the cursor. Ctrl+U clears the box"),
        ("Ctrl+C", "Clear the box. With it empty: quit (asks once mid-turn)"),
        ("?", "This page, when the box is empty"),
        ("Click", "Anything that lights up under the mouse does something"),
        ("Drag", "Hold the button and drag over text: letting go copies it"),
    ];
    lines.extend(keys.iter().map(|(key, what)| format!("   {key:<15}{what}")));
    lines.extend([
        String::new(),
        " A drag copies what is on screen. For more than a screen, open the".to_string(),
        " step with \"show all\", or hold Shift while dragging to select the".to_string(),
        " terminal's own way.".to_string(),
    ]);
    Reader::new("Keys and commands", lines, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long() -> Reader {
        Reader::new("Thought", (1..=100).map(|n| format!(" line {n}")).collect(), true)
    }

    #[test]
    fn a_thought_opens_on_its_newest_line_and_scrolls_between_its_ends() {
        let mut r = long();
        let area = Rect::new(0, 0, 100, 30);
        let l = layout(area, &mut r);
        let rows = l.body.height as usize;
        assert_eq!(r.top, 100 - rows, "the newest lines are showing");
        r.scroll(-1000, &l);
        assert_eq!(r.top, 0);
        r.page(true, &l);
        assert_eq!(r.top, rows - 1, "a page keeps one line of what was read");
        r.to_end(true, &l);
        assert_eq!(r.top, 100 - rows);
        // New lines arriving after the reader moved do not pull them back.
        r.scroll(-5, &l);
        r.lines.push(" line 101".into());
        layout(area, &mut r);
        assert_eq!(r.top, 100 - rows - 5);
    }

    #[test]
    fn a_long_line_continues_on_the_next_row_with_its_mark() {
        let mut r = Reader::new("Edit", vec![format!("+{}", "x".repeat(150)), " short".into()], false);
        let l = layout(Rect::new(0, 0, 80, 20), &mut r);
        assert!(l.rows.len() >= 3);
        assert!(l.rows[0].starts_with('+') && l.rows[1].starts_with('+'), "both halves are drawn as added");
        assert_eq!(l.rows.last().map(String::as_str), Some(" short"));
        assert!(l.frame.right() <= 80 && l.frame.bottom() <= 20);
    }

    #[test]
    fn the_help_page_lists_every_command() {
        let page = help();
        for (_, name, _) in super::super::commands::ALL {
            assert!(page.lines.iter().any(|line| line.contains(&format!("/{name}"))), "/{name} is on the help page");
        }
    }
}
