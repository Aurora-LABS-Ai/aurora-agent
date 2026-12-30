//! The start screen: layout 01 of `Documents/aurora-terminal-start-designs.html`,
//! the window's home in the terminal. The big wordmark, the project line, the
//! message box with the mode and model under the text, the starter rows, and
//! one line of keys at the bottom.
//!
//! [`layout`] works out where everything goes; [`draw`] paints it. The mouse
//! handler reads the same layout, so a click lands on what was drawn there.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use super::app::{App, Focus};
use super::composer::Composer;
use super::message_box::{self, BoxLayout};
use super::commands::Command;
use super::paint::{fill, fit_end, put, style};
use super::target::Target;
use super::theme::Theme;
use super::wordmark::{self, Pattern, LARGE, SMALL};

/// The message box and rows are at most this wide, like the window's column.
const COLUMN: u16 = 78;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The big word and where it goes; `None` when the terminal is too small.
    pub wordmark: Option<(&'static Pattern, Rect)>,
    /// A plain "aurora" line in its place on a small terminal.
    pub title: Option<Rect>,
    pub input: BoxLayout,
    pub starters: Vec<Rect>,
    pub dividers: bool,
    pub footer: Rect,
}

/// Where everything goes. The box takes the rows `composer`'s text needs;
/// the starter rows, then the big word, make room for it.
pub fn layout(area: Rect, starter_count: usize, composer: &Composer) -> Layout {
    let footer = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1.min(area.height));
    let body_h = area.height.saturating_sub(1);
    let width = COLUMN.min(area.width.saturating_sub(4)).max(20.min(area.width));
    let left = area.x + area.width.saturating_sub(width) / 2;
    // The box may take what the screen has under a one-line title.
    let room = body_h.saturating_sub(1 + 1 + message_box::height(0));
    let box_h = message_box::height(message_box::rows(composer, width, message_box::MAX_ROWS.min(room)));

    // Largest wordmark that fits, then the rows that fit under it.
    let mut pattern = if area.width >= LARGE.width() + 2 && area.height >= 30 {
        Some(&LARGE)
    } else if area.width >= SMALL.width() + 2 && area.height >= 22 {
        Some(&SMALL)
    } else {
        None
    };
    let compact = area.height < 30;
    let mut dividers = !compact;
    let mut shown = starter_count;
    let height = |pattern: Option<&Pattern>, dividers: bool, shown: usize| -> u16 {
        let mark = pattern.map_or(1, Pattern::height);
        let gap = if compact { 1 } else { 2 };
        let rows = if shown == 0 { 0 } else if dividers { shown * 2 - 1 } else { shown } as u16;
        mark + gap + box_h + 1 + rows
    };
    while height(pattern, dividers, shown) > body_h {
        if dividers {
            dividers = false;
        } else if shown > 0 {
            shown -= 1;
        } else if pattern.is_some() {
            pattern = None;
        } else {
            break;
        }
    }
    let total = height(pattern, dividers, shown);
    let mut y = area.y + body_h.saturating_sub(total) * 42 / 100;

    let (wordmark, title) = match pattern {
        Some(p) => {
            let rect = wordmark::centred(p, area, y);
            y += p.height();
            (Some((p, rect)), None)
        }
        None => {
            let rect = Rect::new(left, y, width, 1);
            y += 1;
            (None, Some(rect))
        }
    };
    // No project line: the folder is already on the keys line at the bottom.
    y += if compact { 1 } else { 2 };
    let input = message_box::place(left, y, width, box_h - message_box::height(0));
    y += box_h + 1;
    let mut starters = Vec::with_capacity(shown);
    for _ in 0..shown {
        starters.push(Rect::new(left, y, width, 1));
        y += if dividers { 2 } else { 1 };
    }
    Layout { wordmark, title, input, starters, dividers, footer }
}

// ── Painting ─────────────────────────────────────────────────────────────────

pub fn draw(frame: &mut Frame, app: &App, layout: &Layout, extras: &Extras) {
    let theme = app.themes.theme();
    let area = frame.area();
    let buf = frame.buffer_mut();
    fill(buf, area, style(theme, theme.ink, None));

    // The word, with its light passing unless motion is off.
    match (&layout.wordmark, layout.title) {
        (Some((pattern, rect)), _) => {
            wordmark::draw(buf, (rect.x, rect.y), pattern, theme, app.light_ms());
        }
        (None, Some(rect)) => {
            let s = style(theme, theme.accent, None).add_modifier(Modifier::BOLD);
            let x = rect.x + rect.width.saturating_sub(6) / 2;
            put(buf, x, rect.y, "aurora", rect.width, s);
        }
        (None, None) => {}
    }

    message_box::draw(buf, app, theme, &layout.input);
    draw_starters(buf, app, theme, layout);
    draw_footer(buf, app, theme, layout.footer);
    // Over the starter rows, last: the command list under the box.
    if !extras.command_rows.is_empty() {
        super::commands::draw(buf, theme, &extras.commands, &extras.command_rows, extras.command_first, app.command_lit());
    }

    if app.focus == Focus::Composer {
        frame.set_cursor_position(message_box::cursor(app, &layout.input));
    }
}

fn draw_starters(buf: &mut Buffer, app: &App, theme: &Theme, layout: &Layout) {
    for (i, rect) in layout.starters.iter().enumerate() {
        let Some(starter) = app.data.starters.get(i) else { break };
        let lit = app.highlight == Some(i);
        let bg = lit.then_some(theme.highlight);
        if lit {
            fill(buf, *rect, style(theme, theme.highlight_ink, bg));
        }
        let kind_w = starter.kind.width() as u16;
        let title_w = rect.width.saturating_sub(kind_w + 6);
        let ink = if lit { theme.highlight_ink } else { theme.ink };
        put(buf, rect.x + 2, rect.y, &starter.title, title_w, style(theme, ink, bg));
        let kind_fg = if lit { theme.dim } else { theme.faint };
        put(buf, rect.right().saturating_sub(kind_w + 2), rect.y, &starter.kind, kind_w, style(theme, kind_fg, bg));
        if layout.dividers && i + 1 < layout.starters.len() {
            let line = "─".repeat(rect.width.saturating_sub(4) as usize);
            buf.set_string(rect.x + 2, rect.y + 1, line, style(theme, theme.lines, None));
        }
    }
}

/// The bottom line, as in the chat: on the left a passing notice, else the
/// project's folder (this line is the only place it is named; a long path
/// keeps its end); on the right the two ways in, `/` and `?`.
fn draw_footer(buf: &mut Buffer, app: &App, theme: &Theme, r: Rect) {
    let room = r.width.saturating_sub(24);
    match app.notice() {
        Some(notice) => put(buf, r.x + 1, r.y, notice, room, style(theme, theme.ink, None)),
        None => put(buf, r.x + 1, r.y, &fit_end(&app.data.path, room as usize), room, style(theme, theme.faint, None)),
    };
    super::chat::draw_status_targets(buf, theme, r, app.hover());
}

/// What lies over the start screen and what can be clicked on it besides
/// the starter rows: the mode and the model in the box, the two ways in on
/// the bottom line, and the command list under the box while `/` is typed.
pub struct Extras {
    pub hits: Vec<(Rect, Target)>,
    command_rows: Vec<Rect>,
    /// Which command is on the first row, when not all of them fit.
    command_first: usize,
    commands: Vec<(Command, &'static str, &'static str)>,
}

pub fn extras(layout: &Layout, app: &App, area: Rect) -> Extras {
    let commands = app.command_list().unwrap_or_default();
    // Under the box, down to the line above the bottom line.
    let above_footer = Rect::new(area.x, area.y, area.width, layout.footer.y.saturating_sub(area.y) + 1);
    let command_rows = if app.command_list().is_some() { super::commands::layout(commands.len(), layout.input.frame, false, above_footer) } else { Vec::new() };
    let command_first = super::commands::first_shown(app.command_lit(), command_rows.len(), commands.len());
    let mut hits: Vec<(Rect, Target)> = command_rows
        .iter()
        .enumerate()
        .filter(|(i, _)| command_first + i < commands.len())
        .map(|(i, row)| (*row, Target::Command(command_first + i)))
        .collect();
    hits.push((layout.input.mode, Target::Mode));
    hits.push((message_box::model_rect(app, &layout.input), Target::Model));
    let (slash, help) = super::chat::status_targets(layout.footer);
    hits.push((slash, Target::Slash));
    hits.push((help, Target::Help));
    Extras { hits, command_rows, command_first, commands }
}

/// Which target of [`Extras`], if any, is at (x, y).
pub fn target_at(extras: &Extras, x: u16, y: u16) -> Option<Target> {
    extras.hits.iter().find(|(r, _)| r.contains((x, y).into())).map(|(_, target)| *target)
}

/// The key that takes a picture from the clipboard. Windows Terminal keeps
/// Ctrl+V for its own paste (text only), so there it is Alt+V; Ctrl+V works
/// wherever the terminal lets it through.
pub const PICTURE_KEY: &str = if cfg!(windows) { "Alt+V" } else { "Ctrl+V" };

/// Which starter row, if any, is at (x, y).
pub fn starter_at(layout: &Layout, x: u16, y: u16) -> Option<usize> {
    layout.starters.iter().position(|r| r.contains((x, y).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Composer {
        Composer::default()
    }

    #[test]
    fn a_big_terminal_gets_the_large_word_and_dividers() {
        let l = layout(Rect::new(0, 0, 120, 34), 4, &empty());
        assert!(std::ptr::eq(l.wordmark.unwrap().0, &LARGE));
        assert!(l.dividers);
        assert_eq!(l.starters.len(), 4);
        assert_eq!(l.input.frame.width, 78);
        assert_eq!(l.input.frame.height, 5, "an empty box is as tall as it always was");
        assert!(l.starters[3].y < l.footer.y);
    }

    #[test]
    fn eighty_by_twenty_four_gets_the_small_word_and_no_dividers() {
        let l = layout(Rect::new(0, 0, 80, 24), 4, &empty());
        assert!(std::ptr::eq(l.wordmark.unwrap().0, &SMALL));
        assert!(!l.dividers);
        assert_eq!(l.starters.len(), 4);
        assert!(l.starters[3].y < l.footer.y, "everything above the keys line");
    }

    #[test]
    fn a_tiny_terminal_keeps_the_box_and_drops_rows_first() {
        let l = layout(Rect::new(0, 0, 60, 12), 4, &empty());
        assert!(l.wordmark.is_none());
        assert!(l.title.is_some());
        assert!(l.input.frame.bottom() <= l.footer.y);
        assert!(l.starters.len() < 4);
    }

    /// The box grows with what is typed, and the rest of the screen gives
    /// way for it (rows first, then the big word) so nothing runs into the
    /// keys line.
    #[test]
    fn a_long_message_grows_the_box_and_the_screen_makes_room() {
        let mut typed = Composer::default();
        typed.insert("one\ntwo\nthree\nfour\nfive\nsix");
        for area in [Rect::new(0, 0, 120, 34), Rect::new(0, 0, 80, 24), Rect::new(0, 0, 60, 12)] {
            let l = layout(area, 4, &typed);
            assert!(l.input.frame.bottom() <= l.footer.y, "{area:?}: the box stays above the keys");
            assert!(l.starters.iter().all(|row| row.bottom() <= l.footer.y), "{area:?}");
            assert!(l.input.text.height >= 2, "{area:?}: more than one row of the message shows");
        }
        assert_eq!(layout(Rect::new(0, 0, 120, 34), 4, &typed).input.text.height, 6);
    }
}
