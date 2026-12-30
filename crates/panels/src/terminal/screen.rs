//! A single VT grid. No raw tape, transcript, or cache of painted lines.
//!
//! The grid is `alacritty_terminal`'s, which rewraps long lines when the panel
//! is made wider or narrower, as today's terminal does. Full-screen programs
//! have their own screen, which is never rewrapped: they redraw themselves.

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell as Glyph, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor, Processor, StdSyncHandler};
use std::sync::{Arc, Mutex};

pub const HISTORY: usize = 10_000;
pub type Cell = (u16, u16); // row, then column

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

/// What the grid asks to have typed back (a program asked where the cursor is).
#[derive(Clone, Default)]
struct Replies(Arc<Mutex<String>>);
impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(answer) = event {
            if let Ok(mut reply) = self.0.lock() {
                reply.push_str(&answer);
            }
        }
    }
}

struct Size {
    rows: usize,
    cols: usize,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}
fn size_of(rows: u16, cols: u16) -> Size {
    // The grid cannot be narrower than one wide character.
    Size {
        rows: usize::from(rows.max(1)),
        cols: usize::from(cols.max(2)),
    }
}

pub struct Screen {
    term: Term<Replies>,
    parser: Processor<StdSyncHandler>,
    replies: Replies,
    missed: usize,
    /// The bytes so far end in a line break made while waiting to wrap.
    carried: bool,
    selection: Option<(Cell, Cell)>,
}

/// The grid as it is shown now, scrolled or not.
#[derive(Clone, Copy)]
pub struct View<'a> {
    term: &'a Term<Replies>,
}

/// One cell of the view.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    glyph: &'a Glyph,
}

/// The row, counted from 1, of a "go to the start of this row" sequence.
fn row_start(data: &[u8]) -> Option<i32> {
    let body = data.strip_prefix(b"\x1b[")?;
    let end = body.iter().take(12).position(|b| *b == b'H')?;
    let body = std::str::from_utf8(&body[..end]).ok()?;
    let (row, col) = body.split_once(';').unwrap_or((body, "1"));
    (col == "1").then(|| row.parse().ok()).flatten()
}

fn color(color: Ansi) -> Color {
    match color {
        Ansi::Indexed(i) => Color::Idx(i),
        Ansi::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        Ansi::Named(named) => match named {
            NamedColor::Foreground | NamedColor::Background => Color::Default,
            // The sixteen are numbered from 0; the dim eight use their plain colour.
            n if (n as usize) < 16 => Color::Idx(n as u8),
            NamedColor::DimBlack => Color::Idx(0),
            NamedColor::DimRed => Color::Idx(1),
            NamedColor::DimGreen => Color::Idx(2),
            NamedColor::DimYellow => Color::Idx(3),
            NamedColor::DimBlue => Color::Idx(4),
            NamedColor::DimMagenta => Color::Idx(5),
            NamedColor::DimCyan => Color::Idx(6),
            NamedColor::DimWhite => Color::Idx(7),
            _ => Color::Default,
        },
    }
}

impl<'a> Shown<'a> {
    /// The characters in the cell; empty where nothing is drawn.
    pub fn contents(&self) -> String {
        let marks = self.glyph.zerowidth().unwrap_or_default();
        let blank = self.glyph.c == ' ' || self.glyph.c == '\t';
        if self.glyph.flags.contains(Flags::HIDDEN) || (blank && marks.is_empty() && !self.underline()) {
            return String::new();
        }
        let first = if blank { ' ' } else { self.glyph.c };
        std::iter::once(first).chain(marks.iter().copied()).collect()
    }
    pub fn fgcolor(&self) -> Color {
        color(self.glyph.fg)
    }
    pub fn bgcolor(&self) -> Color {
        color(self.glyph.bg)
    }
    pub fn bold(&self) -> bool {
        self.glyph.flags.contains(Flags::BOLD)
    }
    pub fn italic(&self) -> bool {
        self.glyph.flags.contains(Flags::ITALIC)
    }
    pub fn underline(&self) -> bool {
        self.glyph.flags.intersects(Flags::ALL_UNDERLINES)
    }
    pub fn inverse(&self) -> bool {
        self.glyph.flags.contains(Flags::INVERSE)
    }
    /// The second half of a wide character, or the gap left before one.
    pub fn is_wide_continuation(&self) -> bool {
        self.glyph
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
    }
}

impl<'a> View<'a> {
    pub fn size(&self) -> Cell {
        (
            self.term.screen_lines() as u16,
            self.term.columns() as u16,
        )
    }
    fn line(&self, row: u16) -> Line {
        Line(i32::from(row) - self.term.grid().display_offset() as i32)
    }
    pub fn cell(&self, row: u16, col: u16) -> Option<Shown<'a>> {
        let (rows, cols) = self.size();
        (row < rows && col < cols).then(|| Shown {
            glyph: &self.term.grid()[self.line(row)][Column(usize::from(col))],
        })
    }
    /// Whether this row runs on into the next without a line break.
    pub fn row_wrapped(&self, row: u16) -> bool {
        let cols = self.size().1;
        self.cell(row, cols - 1)
            .is_some_and(|c| c.glyph.flags.contains(Flags::WRAPLINE))
    }
    fn row(&self, row: u16, from: u16, to: u16) -> String {
        let mut text = String::new();
        for col in from..=to {
            let Some(cell) = self.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let ch = cell.contents();
            if ch.is_empty() {
                text.push(' ');
            } else {
                text.push_str(&ch);
            }
        }
        text
    }
    /// The visible text, soft-wrapped rows joined.
    pub fn contents(&self) -> String {
        let (rows, cols) = self.size();
        let mut all = String::new();
        for y in 0..rows {
            if self.row_wrapped(y) {
                all.push_str(&self.row(y, 0, cols - 1));
            } else {
                all.push_str(self.row(y, 0, cols - 1).trim_end());
                all.push('\n');
            }
        }
        all.trim_end().to_owned()
    }
    /// Lines scrolled up from the end.
    pub fn scrollback(&self) -> usize {
        self.term.grid().display_offset()
    }
    /// Lines kept above the screen.
    pub fn scrollback_len(&self) -> usize {
        self.term.grid().history_size()
    }
    pub fn cursor_position(&self) -> Cell {
        let at = self.term.grid().cursor.point;
        (at.line.0.max(0) as u16, at.column.0 as u16)
    }
    pub fn hide_cursor(&self) -> bool {
        !self.term.mode().contains(TermMode::SHOW_CURSOR)
    }
    pub fn application_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }
    pub fn alternate_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    /// The program asked to hear the mouse itself (an editor, a menu).
    pub fn mouse_reporting(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }
    pub fn sgr_mouse(&self) -> bool {
        self.term.mode().contains(TermMode::SGR_MOUSE)
    }
    /// How far the row is written: columns up to its last word.
    pub fn used(&self, row: u16) -> u16 {
        let cols = self.size().1;
        (0..cols)
            .rev()
            .find(|col| {
                self.cell(row, *col).is_some_and(|c| {
                    !c.contents().trim().is_empty() || c.bgcolor() != Color::Default || c.inverse()
                })
            })
            .map_or(0, |col| col + 1)
    }
}

impl Screen {
    pub fn new(rows: u16, cols: u16) -> Self {
        let replies = Replies::default();
        let config = Config {
            scrolling_history: HISTORY,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size_of(rows, cols), replies.clone()),
            parser: Processor::new(),
            replies,
            missed: 0,
            carried: false,
            selection: None,
        }
    }
    pub fn vt(&self) -> View<'_> {
        View { term: &self.term }
    }
    pub fn size(&self) -> Cell {
        self.vt().size()
    }
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let size = size_of(rows, cols);
        if (self.term.screen_lines(), self.term.columns()) == (size.rows, size.cols) {
            return;
        }
        self.selection = None;
        self.term.resize(size);
        if self.vt().scrollback() == 0 {
            self.missed = 0;
        }
    }
    pub fn feed(&mut self, data: &[u8]) -> String {
        let held = self.vt().scrollback();
        // A selection stays only while the words under it do.
        let selected = self.text();
        let alt = self.vt().alternate_screen();
        self.advance(data);
        let now = self.vt().scrollback();
        if held > 0 {
            // The grid moves a scrolled view along as lines arrive under it.
            self.missed = self.missed.saturating_add(now.saturating_sub(held));
        }
        if now == 0 {
            self.missed = 0;
        }
        if self.vt().alternate_screen() != alt || self.text() != selected {
            self.selection = None;
        }
        self.replies
            .0
            .lock()
            .map(|mut reply| std::mem::take(&mut *reply))
            .unwrap_or_default()
    }
    pub fn missed(&self) -> usize {
        self.missed
    }
    /// The Windows console often carries a long line on by writing the last
    /// column and then naming the next row itself. The grid takes that for a
    /// new line and never rewraps the two together, so they are joined here,
    /// only while the cursor is still waiting to wrap: the move goes to the
    /// start of the very next row, or, at the bottom edge, a line break is
    /// followed at once by the start of the bottom row.
    fn advance(&mut self, data: &[u8]) {
        let mut fed = 0;
        let mut at = 0;
        while at < data.len() {
            let row = row_start(&data[at..]);
            let broke = data[at..].starts_with(b"\r\n");
            if row.is_none() && !broke {
                self.carried = false;
                at += 1;
                continue;
            }
            self.parser.advance(&mut self.term, &data[fed..at]);
            fed = at;
            let cursor = &self.term.grid().cursor;
            let (line, waiting) = (cursor.point.line, cursor.input_needs_wrap);
            if let Some(row) = row {
                if waiting && row == line.0 + 2 {
                    self.join(line);
                } else if self.carried && row == self.term.screen_lines() as i32 {
                    self.join(line - 1);
                }
                self.carried = false;
                at += 1;
            } else {
                self.carried = waiting && line.0 + 1 == self.term.screen_lines() as i32;
                at += 2;
            }
        }
        self.parser.advance(&mut self.term, &data[fed..]);
    }
    fn join(&mut self, line: Line) {
        let last = Column(self.term.columns() - 1);
        self.term.grid_mut()[line][last]
            .flags
            .insert(Flags::WRAPLINE);
    }
    /// Positive is up, into the history.
    pub fn scroll(&mut self, delta: isize) -> bool {
        if self.vt().alternate_screen() {
            return false;
        }
        let old = self.vt().scrollback();
        let new = old
            .saturating_add_signed(delta)
            .min(self.vt().scrollback_len());
        if old == new {
            return false;
        }
        self.term
            .scroll_display(Scroll::Delta(new as i32 - old as i32));
        if new == 0 {
            self.missed = 0;
        }
        self.selection = None;
        true
    }
    pub fn end(&mut self) {
        self.scroll(isize::MIN);
    }
    pub fn select(&mut self, a: Cell, b: Cell) {
        self.selection = Some((a.min(b), a.max(b)));
    }
    pub fn deselect(&mut self) {
        self.selection = None;
    }
    pub fn selected(&self, p: Cell) -> bool {
        self.selection
            .is_some_and(|(a, b)| (a..=b).contains(&p))
    }
    /// The first and last selected cells, when something is selected.
    pub fn selection(&self) -> Option<(Cell, Cell)> {
        self.selection
    }
    pub fn all(&mut self) {
        self.select((0, 0), (self.size().0 - 1, self.size().1 - 1));
    }
    pub fn text(&self) -> Option<String> {
        let ((r1, c1), (r2, c2)) = self.selection?;
        let view = self.vt();
        let mut result = String::new();
        for y in r1..=r2 {
            let left = if y == r1 { c1 } else { 0 };
            let right = if y == r2 { c2 } else { self.size().1 - 1 };
            let row = view.row(y, left, right);
            let wrapped = view.row_wrapped(y);
            result.push_str(if wrapped && y != r2 {
                &row
            } else {
                row.trim_end()
            });
            if y != r2 && !wrapped {
                result.push('\n');
            }
        }
        Some(result)
    }
    /// The newest `count` lines of history and screen together, however far
    /// the view is scrolled. Wrapped rows are one line.
    pub fn last_lines(&self, count: usize) -> String {
        let grid = self.term.grid();
        let top = -(grid.history_size() as i32);
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        // Newest first, so only what is asked for is read.
        for y in (top..self.term.screen_lines() as i32).rev() {
            let row = &grid[Line(y)];
            let cells = (0..self.term.columns()).map(|x| Shown {
                glyph: &row[Column(x)],
            });
            let mut text = String::new();
            let mut wrapped = false;
            for cell in cells {
                wrapped = cell.glyph.flags.contains(Flags::WRAPLINE);
                if !cell.is_wide_continuation() {
                    let ch = cell.contents();
                    text.push_str(if ch.is_empty() { " " } else { &ch });
                }
            }
            if wrapped {
                current = text + &current;
            } else {
                if y != self.term.screen_lines() as i32 - 1 {
                    let line = std::mem::take(&mut current);
                    if !lines.is_empty() || !line.is_empty() {
                        lines.push(line);
                    }
                }
                current = text.trim_end().to_owned();
            }
            if lines.len() >= count {
                break;
            }
        }
        if lines.len() < count && !current.is_empty() {
            lines.push(current);
        }
        lines.reverse();
        lines.join("\n")
    }
    pub fn link(&self, (y, x): Cell) -> Option<String> {
        let mut word = String::new();
        let mut start = 0;
        for col in 0..self.size().1 {
            let c = self.vt().cell(y, col)?;
            if c.is_wide_continuation() {
                continue;
            }
            let ch = c.contents();
            if ch.trim().is_empty() {
                if col >= x {
                    break;
                }
                word.clear();
                start = col + 1;
            } else {
                word.push_str(&ch);
            }
        }
        let url = word.trim_matches(['(', ')', '<', '>', '"', '\'', ',', ';']);
        (start <= x && (url.starts_with("https://") || url.starts_with("http://")))
            .then(|| url.to_owned())
    }
    pub fn paste(&self, text: &str) -> String {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
        } else {
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rewrites_colour_unicode_cursor_and_alternate() {
        let mut s = Screen::new(10, 60);
        s.feed(b"progress 1%\r\x1b[2K\x1b[32mDone\x1b[0m\r\n");
        for b in "界e\u{301}".as_bytes() {
            s.feed(&[*b]);
        }
        assert_eq!(s.vt().cell(0, 0).unwrap().fgcolor(), Color::Idx(2));
        assert_eq!(s.feed(b"\x1b[6n"), "\x1b[2;4R");
        s.select((1, 2), (0, 0));
        assert_eq!(s.text().unwrap(), "Done\n界e\u{301}");
        s.feed(b"\x1b[?1049h\x1b[2J\x1b[Htop\x1b[?25l");
        assert!(s.vt().alternate_screen() && s.vt().hide_cursor());
        assert_eq!(s.vt().contents(), "top");
        s.feed(b"\x1b[?1049l\x1b[?25h");
        assert!(s.vt().contents().starts_with("Done"));
        s.resize(20, 70);
        assert_eq!(s.size(), (20, 70));
    }
    #[test]
    fn bounded_and_unread() {
        let mut s = Screen::new(4, 20);
        s.feed(&b"row\r\n".repeat(HISTORY + 50));
        assert_eq!(s.vt().scrollback_len(), HISTORY);
        assert!(s.scroll(3));
        s.feed(b"more\r\nlines\r\n");
        assert_eq!(s.missed(), 2);
        s.end();
        assert_eq!(s.missed(), 0);
        assert!(!s.scroll(-1));
    }
    #[test]
    fn links_paste_and_soft_wrap() {
        let mut s = Screen::new(4, 24);
        s.feed(b"see https://example.test\r\n\x1b[?2004h");
        assert_eq!(s.link((0, 9)).as_deref(), Some("https://example.test"));
        assert_eq!(s.link((0, 1)), None);
        assert_eq!(s.paste("a\nb"), "\x1b[200~a\rb\x1b[201~");
        s.feed(b"12345678901234567890123456");
        s.select((1, 0), (2, 1));
        assert_eq!(s.text().unwrap(), "12345678901234567890123456");
    }
    /// A panel made wider or narrower rewraps what is there, colours and wide
    /// characters included, above the screen too.
    #[test]
    fn a_resize_rewraps_long_lines() {
        let mut s = Screen::new(4, 10);
        let long = "abcdefgh界世ijklmnopqrstuvwxyz";
        s.feed(b"\x1b[31m");
        s.feed(long.as_bytes());
        s.feed(b"\x1b[0m\r\nshort\r\n");
        for _ in 0..6 {
            s.feed(b"0123456789ABCDEF\r\n");
        }
        s.resize(20, 60);
        let all = s.vt().contents();
        assert!(all.contains(long), "{all}");
        assert!(all.contains("\nshort\n"), "{all}");
        assert_eq!(all.matches("0123456789ABCDEF").count(), 6, "{all}");
        assert_eq!(s.vt().cell(0, 0).unwrap().fgcolor(), Color::Idx(1));
        s.resize(20, 9);
        s.scroll(isize::MAX);
        assert_eq!(s.vt().cell(0, 0).unwrap().contents(), "a");
        assert!(s.vt().row_wrapped(0));
        s.end();
        s.resize(30, 60);
        assert!(s.vt().contents().contains(long));
    }
    /// What the Windows console sends for a typed line longer than the panel.
    #[test]
    fn a_line_the_console_carried_on_itself_rewraps_as_one() {
        let mut s = Screen::new(5, 10);
        s.feed(b"012345678\x1b[1;10H9\x1b[?25h\x1b[2;1Habc");
        assert!(s.vt().row_wrapped(0));
        s.resize(5, 20);
        assert_eq!(s.vt().contents(), "0123456789abc");
    }
    /// At the bottom edge it scrolls with a line break first, and the bytes
    /// may arrive in pieces.
    #[test]
    fn a_line_carried_on_at_the_bottom_edge_rewraps_as_one() {
        let mut s = Screen::new(2, 10);
        s.feed(b"top\r\n012345678\x1b[2;10H9");
        s.feed(b"\r\n");
        s.feed(b"\x1b[2;1Habc");
        assert!(s.vt().row_wrapped(0));
        s.resize(3, 20);
        assert!(s.vt().contents().ends_with("0123456789abc"), "{}", s.vt().contents());
    }
    /// A short line, a jump further down and an ordinary line break stay apart.
    #[test]
    fn other_moves_to_a_row_start_join_nothing() {
        for bytes in [
            &b"01234\x1b[2;1Habc"[..],
            b"0123456789\x1b[3;1Habc",
            b"0123456789\r\nabc",
            b"\r\n\r\n\r\n\r\n0123456789\r\nabc\x1b[5;1H",
        ] {
            let mut s = Screen::new(5, 10);
            s.feed(bytes);
            assert!(!s.vt().row_wrapped(0), "{bytes:?}");
        }
    }
    /// A full-screen program keeps its own picture through a resize, and the
    /// lines behind it come back rewrapped.
    #[test]
    fn a_full_screen_program_is_not_rewrapped() {
        let mut s = Screen::new(5, 10);
        s.feed(b"a line longer than ten\r\n");
        s.feed(b"\x1b[?1049h\x1b[2J\x1b[Hmenu\r\n> one\x1b[?1h");
        assert!(s.vt().application_cursor() && !s.scroll(3));
        s.resize(5, 40);
        assert_eq!(s.vt().contents(), "menu\n> one");
        s.feed(b"\x1b[?1049l");
        assert_eq!(s.vt().contents(), "a line longer than ten");
    }
    #[test]
    fn the_last_lines_reach_into_history_and_join_wraps() {
        let mut s = Screen::new(3, 10);
        s.feed(b"first\r\nsecond\r\na line longer than ten\r\nlast\r\n");
        assert_eq!(s.last_lines(2), "a line longer than ten\nlast");
        assert_eq!(s.last_lines(10), "first\nsecond\na line longer than ten\nlast");
        s.scroll(5);
        assert_eq!(s.last_lines(1), "last");
    }
    /// New output leaves a selection alone only while its words stay put.
    #[test]
    fn a_selection_follows_its_words() {
        let mut s = Screen::new(3, 20);
        s.feed(b"keep\r\n");
        s.select((0, 0), (0, 3));
        s.feed(b"more");
        assert_eq!(s.text().as_deref(), Some("keep"));
        s.feed(b"\r\n\r\n\r\n");
        assert_eq!(s.text(), None);
    }
}
