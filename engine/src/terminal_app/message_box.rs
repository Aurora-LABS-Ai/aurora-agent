//! The message box, the same on the start screen and in a chat: the text
//! (growing to [`MAX_ROWS`] rows as you type), pasted pictures as pills, then
//! the mode, the model and the key that sends.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

use super::app::App;
use super::composer::Composer;
use super::paint::{fill, put, style};
use super::target::Target;
use super::theme::Theme;

/// What the empty box says: the window's own words. "/ for commands" is
/// drawn beside it; `@` files are not offered, the terminal has none yet.
pub const PLACEHOLDER: &str = "Message Aurora";
/// The box grows with the text up to this many rows, then scrolls inside.
pub const MAX_ROWS: u16 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxLayout {
    pub frame: Rect,
    /// The rows the text is drawn on.
    pub text: Rect,
    pub pills: Rect,
    pub meta: Rect,
    /// The Agent / Plan word, for a click.
    pub mode: Rect,
}

/// Columns the text wraps at in a box `width` wide: inside the border and its
/// padding, less one column kept for the cursor after a full row.
pub fn text_cols(width: u16) -> usize {
    width.saturating_sub(5).max(1) as usize
}

/// Rows the text takes in a box `width` wide, from 1 to `max`.
pub fn rows(composer: &Composer, width: u16, max: u16) -> u16 {
    let wanted = composer.row_count(text_cols(width)).min(u16::MAX as usize) as u16;
    wanted.clamp(1, max.max(1))
}

/// The box's height with `rows` rows of text.
pub const fn height(rows: u16) -> u16 {
    rows + 4
}

pub fn place(left: u16, top: u16, width: u16, rows: u16) -> BoxLayout {
    let inner = width.saturating_sub(4);
    BoxLayout {
        frame: Rect::new(left, top, width, height(rows)),
        text: Rect::new(left + 2, top + 1, inner, rows),
        pills: Rect::new(left + 2, top + 1 + rows, inner, 1),
        meta: Rect::new(left + 2, top + 2 + rows, inner, 1),
        mode: Rect::new(left + 2, top + 2 + rows, 5, 1),
    }
}

pub fn draw(buf: &mut Buffer, app: &App, theme: &Theme, layout: &BoxLayout) {
    let r = layout.frame;
    if r.width < 4 || r.height < 4 {
        return;
    }
    let inside = theme.box_fill;
    fill(buf, r, style(theme, theme.ink, inside));
    let edge = style(theme, theme.lines, inside);
    let w = r.width as usize;
    buf.set_string(r.x, r.y, format!("╭{}╮", "─".repeat(w - 2)), edge);
    for y in r.y + 1..r.bottom() - 1 {
        buf.set_string(r.x, y, "│", edge);
        buf.set_string(r.right() - 1, y, "│", edge);
    }
    buf.set_string(r.x, r.bottom() - 1, format!("╰{}╯", "─".repeat(w - 2)), edge);

    // The text, or what an empty box says.
    let text = layout.text;
    if app.composer.text().is_empty() {
        let used = put(buf, text.x, text.y, PLACEHOLDER, text.width, style(theme, theme.faint, inside));
        put(buf, text.x + used + 3, text.y, "/ for commands", text.width.saturating_sub(used + 3), style(theme, theme.faint, inside));
    } else {
        let view = app.composer.view(text_cols(r.width), text.height as usize);
        for (row, line) in view.lines.iter().enumerate() {
            buf.set_stringn(text.x, text.y + row as u16, line, text.width as usize, style(theme, theme.ink, inside));
        }
    }

    // Pasted pictures, as pills.
    let mut x = layout.pills.x;
    for i in 0..app.composer.images().len() {
        let label = format!(" image {} ", i + 1);
        if x + label.width() as u16 > layout.pills.right() {
            break;
        }
        x += put(buf, x, layout.pills.y, &label, layout.pills.width, style(theme, theme.ink, Some(theme.highlight)));
        x += 1;
    }

    // Mode, model, and the key that sends (or stops, while Aurora works).
    // The mode and the model are buttons: each lights under the pointer.
    let m = layout.meta;
    let mode = app.mode.label();
    let mode_bg = if app.hover() == Some(Target::Mode) { Some(theme.highlight) } else { inside };
    let mut x = m.x + put(buf, m.x, m.y, mode, m.width, style(theme, theme.accent, mode_bg).add_modifier(Modifier::BOLD));
    x += 3;
    let (key, what) = app.send_hint();
    let hint = (key.width() + what.width()) as u16;
    let room = m.right().saturating_sub(x + hint + 2);
    let model_bg = if app.hover() == Some(Target::Model) { Some(theme.highlight) } else { inside };
    match app.model_line() {
        Ok((name, effort)) => {
            let used = put(buf, x, m.y, name, room, style(theme, theme.dim, model_bg));
            if let Some(effort) = effort {
                put(buf, x + used, m.y, &format!(" · {effort}"), room.saturating_sub(used), style(theme, theme.faint, model_bg));
            }
        }
        Err(problem) => {
            put(buf, x, m.y, problem, room, style(theme, theme.dim, model_bg));
        }
    }
    if m.width > hint {
        let sx = m.right() - hint;
        let used = put(buf, sx, m.y, key, hint, style(theme, theme.ink, inside));
        put(buf, sx + used, m.y, what, hint - used, style(theme, theme.faint, inside));
    }
}

/// Where the terminal's cursor goes: after the last typed letter.
pub fn cursor(app: &App, layout: &BoxLayout) -> (u16, u16) {
    let view = app.composer.view(text_cols(layout.frame.width), layout.text.height as usize);
    (layout.text.x + view.cursor.0 as u16, layout.text.y + view.cursor.1 as u16)
}

/// The model's name and thinking setting in the box, for a click: it opens
/// the model list.
pub fn model_rect(app: &App, layout: &BoxLayout) -> Rect {
    let m = layout.meta;
    let x = m.x + app.mode.label().width() as u16 + 3;
    let words = match app.model_line() {
        Ok((name, effort)) => name.width() + effort.map_or(0, |effort| effort.width() + 3),
        Err(problem) => problem.width(),
    };
    let (key, what) = app.send_hint();
    let room = m.right().saturating_sub(x + (key.width() + what.width()) as u16 + 2);
    Rect::new(x, m.y, (words as u16).min(room), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_grows_with_the_text_and_stops_at_its_limit() {
        let mut c = Composer::default();
        assert_eq!(rows(&c, 40, MAX_ROWS), 1, "an empty box is one row");
        c.insert("one\ntwo\nthree");
        assert_eq!(rows(&c, 40, MAX_ROWS), 3);
        c.insert(&"\nmore".repeat(20));
        assert_eq!(rows(&c, 40, MAX_ROWS), MAX_ROWS);
        assert_eq!(rows(&c, 40, 2), 2, "a short terminal allows fewer");
    }

    #[test]
    fn the_parts_stack_inside_the_frame() {
        let l = place(10, 5, 40, 3);
        assert_eq!(l.frame, Rect::new(10, 5, 40, 7));
        assert_eq!(l.text, Rect::new(12, 6, 36, 3));
        assert_eq!((l.pills.y, l.meta.y), (9, 10));
        assert_eq!(l.meta.y + 1, l.frame.bottom() - 1, "the last row is the border");
    }
}
