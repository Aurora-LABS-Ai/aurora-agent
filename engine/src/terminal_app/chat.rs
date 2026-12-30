//! The chat screen: a title line with the checklist in its corner, the turns,
//! the message box at the bottom, a status line under it. Layout 01 of
//! `Documents/aurora-terminal-chat-designs.html`; how it is operated: card 01
//! of `Documents/aurora-terminal-interactive-designs.html`.
//!
//! The transcript is turned into lines ([`lines`]), each knowing what a click
//! on it does ([`Target`]); the newest line sits on the bottom edge unless the
//! reader scrolled up. Painting, the mouse and ↑ ↓ read the same placed
//! targets.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use super::app::App;
use super::checklist;
use super::commands::{self, Command};
use super::message_box::{self, BoxLayout};
use super::paint::{fill, fit, put, style};
use super::target::Target;
use super::theme::{Rgb, Theme};
use super::card::{Window, FEWEST_LINES};
use super::transcript::TurnState;

/// Spinner frames (the window's braille spinner; nothing pulses).
const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
pub const OUTCOME_GOOD: Rgb = [0x5e, 0xea, 0x9b];
pub const OUTCOME_BAD: Rgb = [0xf8, 0x71, 0x71];
pub const ADD_BG: Rgb = [0x0f, 0x2a, 0x1c];
pub const DEL_BG: Rgb = [0x33, 0x16, 0x1a];
/// The reading column is at most this wide.
const COLUMN: u16 = 110;
/// An opened step shows at most this many lines, however much it holds: the
/// chat must never grow out of reach under one long thought. "show all"
/// opens the rest in a reader (Alvan's pick, 2026-12-10).
pub const OPEN_LINES: usize = 8;

pub struct ChatLayout {
    /// The top line: the chat's name, and the checklist in its corner.
    pub title: Rect,
    pub body: Rect,
    /// The line above the box that shows a message waiting for the running
    /// turn, when there is one.
    pub waiting: Option<Rect>,
    pub input: BoxLayout,
    pub status: Rect,
    /// The whole transcript as lines, and the first one on screen.
    lines: Vec<Line>,
    start: usize,
    /// How far up the reader can scroll.
    pub max_scroll: usize,
    /// The running card's area on screen while it holds more steps than it
    /// shows, and how far it can be scrolled inside: the wheel over it
    /// scrolls the card first.
    pub card_area: Option<Rect>,
    pub card_max_scroll: usize,
    /// The checklist's line and, while open, its list.
    checklist: Option<(Rect, Option<Rect>)>,
    /// The command list's rows, the commands that match, and which of them
    /// is on the first row.
    command_rows: Vec<Rect>,
    command_first: usize,
    commands: Vec<(Command, &'static str, &'static str)>,
    /// Everything clickable, topmost first (what lies over the chat comes
    /// before the chat's own lines).
    pub hits: Vec<(Rect, Target)>,
    /// What ↑ ↓ walk with the box empty: the checklist, then each card title
    /// and step on screen, top to bottom.
    pub walk: Vec<Target>,
}

/// One drawn line: pieces of text with their colours, and its click.
pub struct Line {
    pub parts: Vec<(String, Rgb, Option<Rgb>, bool)>,
    pub hit: Option<Target>,
    /// Part of the running turn's work card: the wheel over it scrolls the
    /// card's own area before it scrolls the chat.
    pub card: bool,
}

impl Line {
    pub(super) fn new() -> Self {
        Self { parts: Vec::new(), hit: None, card: false }
    }
    pub(super) fn in_card(mut self) -> Self {
        self.card = true;
        self
    }
    pub(super) fn push(mut self, text: impl Into<String>, fg: Rgb) -> Self {
        self.parts.push((text.into(), fg, None, false));
        self
    }
    pub(super) fn bold(mut self, text: impl Into<String>, fg: Rgb) -> Self {
        self.parts.push((text.into(), fg, None, true));
        self
    }
    pub(super) fn on(mut self, text: impl Into<String>, fg: Rgb, bg: Rgb) -> Self {
        self.parts.push((text.into(), fg, Some(bg), false));
        self
    }
    pub(super) fn hit(mut self, hit: Target) -> Self {
        self.hit = Some(hit);
        self
    }
}

/// The spinner's frame at `ms`; with motion off (`None`) it stands still.
pub fn spinner(ms: Option<u128>) -> &'static str {
    SPIN[ms.map_or(0, |ms| (ms / 80) as usize % SPIN.len())]
}

pub(super) fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s}s")
    } else {
        format!("{}m {:02}s", s / 60, s % 60)
    }
}

/// Words wrapped to `width` columns.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let width = width.max(1);
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            // A single word longer than the line is cut into pieces, each
            // after the first starting a line of its own.
            for (k, piece) in cut(word, width).into_iter().enumerate() {
                if !line.is_empty() && (k > 0 || line.width() + 1 + piece.width() > width) {
                    out.push(std::mem::take(&mut line));
                } else if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&piece);
            }
        }
        out.push(line);
    }
    out
}

/// How a piece of the answer is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Plain,
    Bold,
    Code,
}

/// One line of Markdown's inline marks: `**bold**` and `` `code` ``. The
/// markers themselves are not shown.
fn marks(text: &str) -> Vec<(String, Mark)> {
    let mut out: Vec<(String, Mark)> = Vec::new();
    let (mut bold, mut code) = (false, false);
    let mut current = String::new();
    let mut rest = text;
    let flush = |out: &mut Vec<(String, Mark)>, current: &mut String, bold: bool, code: bool| {
        if !current.is_empty() {
            let mark = if code { Mark::Code } else if bold { Mark::Bold } else { Mark::Plain };
            out.push((std::mem::take(current), mark));
        }
    };
    while let Some(c) = rest.chars().next() {
        if !code && rest.starts_with("**") {
            flush(&mut out, &mut current, bold, code);
            bold = !bold;
            rest = &rest[2..];
        } else if c == '`' {
            flush(&mut out, &mut current, bold, code);
            code = !code;
            rest = &rest[1..];
        } else {
            current.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut out, &mut current, bold, code);
    out
}

/// The answer as lines: inline marks, `- ` items as bullets, headings bold,
/// fenced code without its fences, all wrapped to `width` with a two-column
/// margin.
fn answer_lines(answer: &str, width: usize, t: &Theme) -> Vec<Line> {
    let mut out = Vec::new();
    // Inside a code fence: `Some(shown)`. A fence the terminal cannot draw
    // (the window's layout blocks, a diagram) is one line saying where to
    // see it, never its source.
    let mut fence: Option<bool> = None;
    for raw in answer.split('\n') {
        let raw = raw.trim_end_matches('\r').replace('\t', "    ");
        let trimmed = raw.trim_start();
        if let Some(info) = trimmed.strip_prefix("```") {
            fence = match fence {
                Some(_) => None,
                None => {
                    let shown = !(info.starts_with("aurora-") || info.trim() == "mermaid");
                    if !shown {
                        out.push(Line::new().push("  ▦ A layout block. Open this chat in the Aurora desktop app to see it.", t.faint));
                    }
                    Some(shown)
                }
            };
            continue;
        }
        if let Some(shown) = fence {
            if shown {
                // Code keeps its own line breaks; a line too long for the
                // screen continues on the next row, never cut.
                for piece in cut(&raw, width.saturating_sub(4).max(10)) {
                    out.push(Line::new().push(format!("    {piece}"), t.dim));
                }
            }
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-') {
            out.push(Line::new().push(format!("  {}", "─".repeat(width.saturating_sub(4).min(40))), t.lines));
            continue;
        }
        // A list item keeps its depth (two spaces a level), and its later
        // rows line up under its text.
        let depth = "  ".repeat(((raw.len() - trimmed.len()) / 2).min(4));
        // "# Title" to "###### Title": hashes, then a space ("#include" and
        // "#42" are not headings).
        let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
        let (lead, body, heading) = if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            (String::new(), trimmed[hashes..].trim_start(), true)
        } else if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            (format!("{depth}• "), item, false)
        } else if let Some((number, item)) = numbered(trimmed) {
            (format!("{depth}{number} "), item, false)
        } else if let Some(quote) = trimmed.strip_prefix('>') {
            ("│ ".to_string(), quote.trim_start(), false)
        } else {
            (String::new(), trimmed, false)
        };
        let indent = 2 + lead.width();
        let room = width.saturating_sub(indent).max(10);
        // Words with their marks, a word longer than the row in pieces.
        let mut words: Vec<(String, Mark)> = Vec::new();
        for (text, mark) in marks(body) {
            let mark = if heading { Mark::Bold } else { mark };
            for (i, word) in text.split(' ').enumerate() {
                if i > 0 {
                    words.push((" ".into(), mark));
                }
                if !word.is_empty() {
                    words.extend(cut(word, room).into_iter().map(|piece| (piece, mark)));
                }
            }
        }
        let mut line = Line::new().push(format!("  {lead}"), t.dim);
        let mut used = 0;
        for (word, mark) in words {
            let w = word.width();
            if word == " " && used == 0 {
                continue;
            }
            if word != " " && used + w > room && used > 0 {
                out.push(line);
                line = Line::new().push(" ".repeat(indent), t.ink);
                used = 0;
            }
            line = match mark {
                Mark::Plain => line.push(word, t.ink),
                Mark::Bold => line.bold(word, t.ink),
                Mark::Code => line.push(word, t.dim),
            };
            used += w;
        }
        out.push(line);
    }
    out
}

/// "1." or "12)" at the start of a line, and the item after it.
fn numbered(line: &str) -> Option<(&str, &str)> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = &line[digits..];
    if digits == 0 || digits > 3 || !(rest.starts_with(". ") || rest.starts_with(") ")) {
        return None;
    }
    Some((&line[..digits + 1], &rest[2..]))
}

/// `text` in pieces at most `width` columns wide, cut between characters.
///
/// Each piece is measured as a whole, the way the terminal draws it: an
/// emoji made of several characters is one picture two columns wide, and it
/// is never counted as the sum of its parts or split down the middle.
pub fn cut(text: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in text.chars() {
        let piece = out.len() - 1;
        out[piece].push(c);
        if out[piece].width() > width && out[piece].chars().count() > 1 {
            out[piece].pop();
            out.push(c.to_string());
        }
    }
    out
}

/// The whole transcript as lines, `width` columns wide.
/// The whole chat as lines, and how far the running card's own area can be
/// scrolled. `room`: how many lines the chat's part of the screen has, which
/// is what the running turn has to fit in.
pub fn lines(app: &App, width: usize, ms: Option<u128>, room: usize) -> (Vec<Line>, usize) {
    let t = app.themes.theme();
    let mut out = Vec::new();
    let mut card_scroll_max = 0;
    for (n, turn) in app.turns.iter().enumerate() {
        let turn_starts = out.len();
        out.push(Line::new());
        for (i, text) in wrap(&turn.user, width.saturating_sub(4)).into_iter().enumerate() {
            let lead = if i == 0 { " › " } else { "   " };
            out.push(Line::new().bold(lead, t.accent).bold(text, t.ink));
        }
        if turn.pictures > 0 {
            let mut line = Line::new().push("   ", t.ink);
            for p in 0..turn.pictures {
                line = line.on(format!(" image {} ", p + 1), t.ink, t.highlight).push(" ", t.ink);
            }
            out.push(line);
        }
        out.push(Line::new());
        let answer = turn.answer.trim();
        let answer = if answer.is_empty() { Vec::new() } else { answer_lines(answer, width.saturating_sub(4), t) };
        // The running turn stays on screen as a whole: the message, the
        // card's title, and under it as many lines of steps as the screen
        // has left once the answer written so far has its room. The card's
        // steps scroll inside that area (`card::Window`), so its title and
        // spinner never leave by the top.
        let window = (turn.state == TurnState::Running).then(|| {
            let taken = (out.len() - turn_starts) + 1 + if answer.is_empty() { 0 } else { answer.len() + 1 };
            Window { lines: room.saturating_sub(taken).max(FEWEST_LINES), scroll: app.card_scroll() }
        });
        let scrollable = super::card::card(&mut out, t, turn, n, width, ms, window);
        if window.is_some() {
            card_scroll_max = scrollable;
        }
        if !answer.is_empty() {
            out.push(Line::new());
            out.extend(answer);
        }
        match &turn.state {
            TurnState::Failed(error) => {
                out.push(Line::new());
                for text in wrap(error, width.saturating_sub(4)) {
                    out.push(Line::new().push(format!("  {text}"), OUTCOME_BAD));
                }
            }
            TurnState::Stopped => out.push(Line::new().push("  Stopped.", t.faint)),
            _ => {}
        }
    }
    (out, card_scroll_max)
}

/// A step's kept lines as the rows an opened step draws, `width` columns
/// wide, and whether any line was cut to fit.
///
/// What is read as prose (a thought, a command's output) wraps, keeping its
/// indentation, so nothing of it ends in "…"; its empty lines are left out,
/// since only a few rows show and an empty one tells nothing. A diff's lines
/// stay one row each, so added and removed lines keep their place; one too
/// long for the row is cut, and the reader has all of it.
pub(super) fn detail_rows(detail: &[String], width: usize) -> (Vec<(char, String)>, bool) {
    let mut rows = Vec::new();
    let mut cut_short = false;
    for line in detail {
        let mark = line.chars().next().unwrap_or(' ');
        let body = &line[mark.len_utf8().min(line.len())..];
        if mark == '+' || mark == '-' {
            cut_short |= body.width() > width.saturating_sub(2);
            rows.push((mark, fit(body, width.saturating_sub(2))));
            continue;
        }
        let text = body.trim_end();
        if text.trim().is_empty() {
            continue;
        }
        let indent = text.len() - text.trim_start().len();
        let indent = indent.min(width / 2);
        for piece in wrap(text.trim_start(), width.saturating_sub(indent).max(1)) {
            rows.push((' ', format!("{}{piece}", " ".repeat(indent))));
        }
    }
    (rows, cut_short)
}

/// Where everything goes this frame. Also settles the scroll: a reader who
/// scrolled up keeps the same lines in view while the turn adds more below,
/// a row just opened stays on screen, and the scroll never passes the top.
pub fn layout(area: Rect, app: &mut App, ms: Option<u128>) -> ChatLayout {
    let width = COLUMN.min(area.width.saturating_sub(2)).max(20.min(area.width));
    let left = area.x + area.width.saturating_sub(width) / 2;
    let title = Rect::new(left, area.y, width, 1.min(area.height));
    let status = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    // The box takes the rows its text needs, leaving the chat at least a few.
    let room = area.height.saturating_sub(2 + message_box::height(0) + 4);
    let rows = message_box::rows(&app.composer, width, message_box::MAX_ROWS.min(room));
    let input = message_box::place(left, status.y.saturating_sub(message_box::height(rows)), width, rows);
    let waiting = app.waiting().is_some().then(|| Rect::new(left, input.frame.y.saturating_sub(1), width, 1));
    let above = waiting.map_or(input.frame.y, |line| line.y);
    // Under the title line, with one empty line above the box.
    let body = Rect::new(left, area.y + 1, width, above.saturating_sub(area.y + 2));

    let height = body.height as usize;
    let (lines, card_max_scroll) = lines(app, width as usize, ms, height);
    app.settle_card_scroll(card_max_scroll);
    let max_scroll = lines.len().saturating_sub(height);
    let toggled = app.settle_scroll(lines.len(), max_scroll);
    let mut start = max_scroll - app.scroll;
    // A row the reader just opened or closed must not leave by the top.
    if let Some(row) = toggled.and_then(|hit| lines.iter().position(|line| line.hit == Some(hit))) {
        if row < start {
            start = row;
            app.scroll = max_scroll - start;
        }
    }
    // What lies over the chat first, so a click on it is not a click on the
    // line underneath: the command list, the open checklist, its line.
    let mut hits = Vec::new();
    let mut walk = Vec::new();
    let commands = app.command_list().unwrap_or_default();
    let command_rows = if app.command_list().is_some() { commands::layout(commands.len(), input.frame, true, area) } else { Vec::new() };
    // On a short screen fewer rows fit than there are commands: the rows
    // show the ones around the lit one.
    let command_first = commands::first_shown(app.command_lit(), command_rows.len(), commands.len());
    hits.extend(command_rows.iter().enumerate().filter(|(i, _)| command_first + i < commands.len()).map(|(i, row)| (*row, Target::Command(command_first + i))));
    // The open list stays inside the chat's own area: it never covers the
    // message box.
    let checklist = checklist::layout(&app.checklist, title, body);
    let covered = checklist.and_then(|(_, open)| open);
    if let Some((line, open)) = checklist {
        hits.extend(open.map(|open| (open, Target::Checklist)));
        hits.push((line, Target::Checklist));
        walk.push(Target::Checklist);
    }
    for (row, line) in lines.iter().skip(start).take(height).enumerate() {
        if let Some(hit) = line.hit {
            let place = Rect::new(body.x, body.y + row as u16, body.width, 1);
            hits.push((place, hit));
            // ↑ ↓ visit each target once (an opened step is several lines
            // with one target), and never one hidden under the open list.
            if !walk.contains(&hit) && !covered.is_some_and(|open| open.intersects(place)) {
                walk.push(hit);
            }
        }
    }
    hits.push((input.mode, Target::Mode));
    hits.push((message_box::model_rect(app, &input), Target::Model));
    let (slash, help) = status_targets(status);
    hits.push((slash, Target::Slash));
    hits.push((help, Target::Help));
    // Where the running card is on screen, for the wheel.
    let on_screen = |line: &Line| line.card;
    let card_rows: Vec<usize> = lines.iter().skip(start).take(height).enumerate().filter(|(_, line)| on_screen(line)).map(|(row, _)| row).collect();
    let card_area = (card_max_scroll > 0)
        .then(|| card_rows.first().zip(card_rows.last()))
        .flatten()
        .map(|(first, last)| Rect::new(body.x, body.y + *first as u16, body.width, (last - first + 1) as u16));
    ChatLayout { title, body, waiting, input, status, lines, start, max_scroll, card_area, card_max_scroll, checklist, command_rows, command_first, commands, hits, walk }
}

/// Where "/ commands" and "? help" sit on the bottom line.
pub fn status_targets(status: Rect) -> (Rect, Rect) {
    let help = Rect::new(status.right().saturating_sub(7), status.y, 6.min(status.width), 1);
    let slash = Rect::new(help.x.saturating_sub(13), status.y, 10.min(status.width), 1);
    (slash, help)
}

/// Paint the two ways in on the bottom line, each lit under the pointer.
pub fn draw_status_targets(buf: &mut Buffer, theme: &Theme, status: Rect, lit: Option<Target>) {
    let (slash, help) = status_targets(status);
    for (rect, target, key, what) in [(slash, Target::Slash, "/", " commands"), (help, Target::Help, "?", " help")] {
        let bg = (lit == Some(target)).then_some(theme.highlight);
        let used = put(buf, rect.x, rect.y, key, rect.width, style(theme, theme.ink, bg));
        put(buf, rect.x + used, rect.y, what, rect.width.saturating_sub(used), style(theme, if bg.is_some() { theme.highlight_ink } else { theme.faint }, bg));
    }
}

pub fn draw(frame: &mut Frame, app: &App, layout: &ChatLayout) {
    let theme = app.themes.theme();
    let area = frame.area();
    let buf = frame.buffer_mut();
    fill(buf, area, style(theme, theme.ink, None));

    // The chat's name, quietly: which chat this is, not a heading.
    if let Some(name) = app.title() {
        let room = layout.title.width.saturating_sub(layout.checklist.map_or(0, |(line, _)| line.width + 3) + 2);
        put(buf, layout.title.x + 1, layout.title.y, name, room, style(theme, theme.faint, None));
    }

    let body = layout.body;
    for (row, line) in layout.lines.iter().skip(layout.start).take(body.height as usize).enumerate() {
        let y = body.y + row as u16;
        let lit = line.hit.is_some() && app.hover() == line.hit;
        if lit {
            buf.set_style(Rect::new(body.x, y, body.width, 1), style(theme, theme.highlight_ink, Some(theme.highlight)));
        }
        let mut x = body.x;
        for (text, fg, bg, bold) in &line.parts {
            let bg = bg.or(lit.then_some(theme.highlight));
            let mut s = style(theme, *fg, bg);
            if *bold {
                s = s.add_modifier(Modifier::BOLD);
            }
            let max = body.right().saturating_sub(x) as usize;
            let (end, _) = buf.set_stringn(x, y, text, max, s);
            x = end;
        }
    }

    // A message waiting for the running turn, right above the box it came from.
    if let (Some(line), Some(text)) = (layout.waiting, app.waiting()) {
        let lead = " ↳ Aurora reads this after its current step: ";
        let used = put(buf, line.x, line.y, lead, line.width, style(theme, theme.faint, None));
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        put(buf, line.x + used, line.y, &one_line, line.width.saturating_sub(used), style(theme, theme.dim, None));
    }

    message_box::draw(buf, app, theme, &layout.input);
    draw_status(buf, app, theme, layout);
    // Over the chat, last: the checklist in its corner, and the command list.
    if let Some((line, open)) = layout.checklist {
        checklist::draw(buf, theme, &app.checklist, line, open, app.hover() == Some(Target::Checklist));
    }
    if !layout.command_rows.is_empty() {
        commands::draw(buf, theme, &layout.commands, &layout.command_rows, layout.command_first, app.command_lit());
    }
    frame.set_cursor_position(message_box::cursor(app, &layout.input));
}

/// "99k of 262k", or "1.2M" for the big windows.
fn tokens(n: u32) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{}k", n / 1_000),
        _ => format!("{:.1}M", f64::from(n) / 1_000_000.0),
    }
}

/// How full the chat is, as the window's ring says it: "Context 38% · 99k of
/// 262k". Only the count when the model's size is not known.
fn context_words(used: u32, window: Option<u32>) -> String {
    match window.filter(|w| *w > 0) {
        Some(window) => {
            let pct = (u64::from(used) * 100 / u64::from(window)).min(100);
            format!("Context {pct}% · {} of {}", tokens(used), tokens(window))
        }
        None => format!("Context {}", tokens(used)),
    }
}

/// The bottom line. On the left what there is to know right now: a passing
/// notice, else how to get back when scrolled up, else how full the chat is.
/// On the right the two ways in: `/` for every option, `?` for the keys.
/// What is running and for how long is the work card's title, and Esc /
/// Enter is in the box, so neither is said twice (Alvan, 2026-12-09: "many
/// duplicated things").
fn draw_status(buf: &mut Buffer, app: &App, theme: &Theme, layout: &ChatLayout) {
    let r = layout.status;
    let room = r.width.saturating_sub(24);
    if let Some(notice) = app.notice() {
        put(buf, r.x + 1, r.y, notice, room, style(theme, theme.ink, None));
    } else if app.scroll > 0 {
        put(buf, r.x + 1, r.y, &format!("↑ {} lines up · PgDn newer · End newest", app.scroll), room, style(theme, theme.dim, None));
    } else if let Some(used) = app.context_tokens() {
        put(buf, r.x + 1, r.y, &context_words(used, app.context_window()), room, style(theme, theme.faint, None));
    }
    draw_status_targets(buf, theme, r, app.hover());
}

/// What is under (x, y): the topmost target there.
pub fn hit_at(layout: &ChatLayout, x: u16, y: u16) -> Option<Target> {
    layout.hits.iter().find(|(r, _)| r.contains((x, y).into())).map(|(_, h)| *h)
}

/// The part of the screen whose text a drag that starts at (`x`, `y`)
/// selects, topmost first: the open checklist, else the chat, the message's
/// own text, the top line or the bottom one. `None` on the box's frame and
/// the gaps between: nothing to take there.
pub fn text_region(layout: &ChatLayout, x: u16, y: u16) -> Option<Rect> {
    let open = layout.checklist.and_then(|(_, open)| open);
    open.into_iter().chain([layout.body, layout.input.text, layout.title, layout.status]).find(|part| part.contains((x, y).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_wrap_at_the_column_and_long_words_are_cut() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
    }

    /// Seen in Alvan's build (2026-12-10): an opened thought showed each
    /// line cut with "…" and an empty row between every two.
    #[test]
    fn an_opened_steps_prose_wraps_and_its_empty_lines_are_left_out() {
        let detail = [" a thought that is longer than the row it is shown in", " ", "   indented"].map(String::from);
        let (rows, cut_short) = detail_rows(&detail, 20);
        let text: Vec<&str> = rows.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(text, ["a thought that is", "longer than the row", "it is shown in", "  indented"]);
        assert!(!cut_short && text.iter().all(|row| !row.contains('…')));
        // A diff keeps one row per line, so a long one is cut, and says so.
        let (rows, cut_short) = detail_rows(&["+let answer = compute_the_answer_from(all, of, these);".to_string(), "-x".to_string()], 20);
        assert_eq!(rows.iter().map(|(mark, _)| *mark).collect::<String>(), "+-");
        assert!(cut_short && rows[0].1.width() <= 18);
    }

    /// An emoji made of several characters is one picture two columns wide.
    /// Counted as the sum of its parts it wrapped rows early, and a cut
    /// could fall in the middle of it.
    #[test]
    fn a_joined_emoji_is_measured_and_cut_as_one_picture() {
        let family = "👨\u{200d}👩\u{200d}👧";
        assert_eq!(wrap(&format!("ab {family} cd"), 8), [format!("ab {family} cd")], "8 columns: it fits on one row");
        assert!(cut(&format!("abc{family}"), 4).iter().all(|piece| piece == "abc" || piece == family));
    }

    #[test]
    fn how_full_the_chat_is_reads_like_the_ring() {
        assert_eq!(context_words(99_400, Some(262_000)), "Context 37% · 99k of 262k");
        assert_eq!(context_words(1_250_000, Some(1_000_000)), "Context 100% · 1.2M of 1.0M", "never over 100%");
        assert_eq!(context_words(840, None), "Context 840", "no size known: only the count");
    }

    #[test]
    fn markdown_marks_are_drawn_not_shown() {
        assert_eq!(
            marks("**Where** you `are`"),
            [("Where".to_string(), Mark::Bold), (" you ".to_string(), Mark::Plain), ("are".to_string(), Mark::Code)]
        );
        let theme = &super::super::theme::built_in()[0];
        let text = |l: &Line| l.parts.iter().map(|p| p.0.as_str()).collect::<String>();
        let lines = answer_lines("## Workspace\n- Root: `E:\\x`\n```\nfn main() {}\n```", 80, theme);
        let shown: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(shown, ["  Workspace", "  • Root: E:\\x", "    fn main() {}"]);
        assert!(lines[0].parts.iter().any(|p| p.3), "a heading is bold");
    }

    fn shown(answer: &str, width: usize) -> Vec<String> {
        let theme = &super::super::theme::built_in()[0];
        answer_lines(answer, width, theme)
            .iter()
            .map(|l| l.parts.iter().map(|p| p.0.as_str()).collect::<String>().trim_end().to_string())
            .collect()
    }

    #[test]
    fn lists_keep_their_depth_and_their_later_rows_line_up_under_the_text() {
        assert_eq!(
            shown("- top\n  - nested item\n1. first step that is long enough to wrap\n12) twelfth", 26),
            ["  • top", "    • nested item", "  1. first step that is", "     long enough to wrap", "  12) twelfth"]
        );
        assert_eq!(shown("> quoted\n---\n#include <x>\n## Real heading", 40), ["  │ quoted", "  ────────────────────────────────────", "  #include <x>", "  Real heading"]);
    }

    /// A long path or link used to run past the edge of the column and be
    /// cut off there, with no sign that anything was missing.
    #[test]
    fn a_word_longer_than_the_row_continues_on_the_next_row() {
        let rows = shown("see E:\\VOID-EDITOR\\Aurora-Agent-IDE\\src-tauri\\src\\terminal_app\\chat.rs now", 30);
        assert!(rows.iter().all(|row| row.width() <= 30), "{rows:?}");
        assert_eq!(rows.concat().replace(' ', ""), "seeE:\\VOID-EDITOR\\Aurora-Agent-IDE\\src-tauri\\src\\terminal_app\\chat.rsnow");
    }

    #[test]
    fn code_keeps_its_indentation_and_a_long_line_of_it_is_not_cut() {
        let rows = shown("```rust\nfn main() {\n\tlet answer = compute_the_answer_from(all, of, these, arguments);\n}\n```", 34);
        assert_eq!(rows[0], "    fn main() {");
        assert_eq!(rows[1], "        let answer = compute_the_a");
        let rejoined: String = rows[1..4].iter().map(|row| &row[4..]).collect();
        assert_eq!(rejoined, "    let answer = compute_the_answer_from(all, of, these, arguments);", "nothing of the long line is lost");
        assert_eq!(rows.last().map(String::as_str), Some("    }"));
    }

    /// Chats made in the desktop app hold layout blocks the terminal cannot
    /// draw. Their source is not shown as if it were the answer.
    #[test]
    fn a_layout_block_is_one_line_saying_where_to_see_it() {
        let rows = shown("Before.\n```aurora-ui\nroot = Stack([a])\na = Note(\"x\")\n```\nAfter.", 80);
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].as_str(), rows[2].as_str()), ("  Before.", "  After."));
        assert!(rows[1].contains("Open this chat in the Aurora desktop app"), "{rows:?}");
    }

    #[test]
    fn clocks_read_like_the_window() {
        assert_eq!(clock(Duration::from_secs(40)), "40s");
        assert_eq!(clock(Duration::from_secs(112)), "1m 52s");
    }
}
