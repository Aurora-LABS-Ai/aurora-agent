//! Small painting helpers every screen uses: a style on the theme's
//! background, text cut to a width, a filled area.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::theme::{color, mix, Rgb, Theme};

/// The fill of a window drawn over the screen: a step lighter than the
/// message box, so it reads as lying on top.
pub fn panel(theme: &Theme) -> Rgb {
    mix(theme.bg, theme.ink, 0.09)
}

/// Push everything in `area` into the background, for a window to sit on:
/// every cell keeps its letter and loses its colour.
pub fn dim(buf: &mut Buffer, area: Rect, theme: &Theme) {
    let back = color(mix(theme.bg, [0, 0, 0], 0.35));
    let ink = color(mix(theme.bg, theme.faint, 0.45));
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_fg(ink).set_bg(back);
                cell.modifier = ratatui::style::Modifier::empty();
            }
        }
    }
}

/// `fg` on `bg`, or on the theme's own background.
pub fn style(theme: &Theme, fg: Rgb, bg: Option<Rgb>) -> Style {
    Style::new().fg(color(fg)).bg(color(bg.unwrap_or(theme.bg)))
}

/// Write `text` at (x, y), cut to `max` columns with "…", in `style`.
/// Returns the columns used.
pub fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, max: u16, style: Style) -> u16 {
    let text = fit(text, max as usize);
    buf.set_stringn(x, y, &text, max as usize, style);
    text.width() as u16
}

/// `text` cut to `max` columns, with "…" when it was longer.
pub fn fit(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Text as the screen's grid of cells can hold it: colour and cursor codes
/// taken out (a command's output is full of them), a tab as four spaces (the
/// screen would drop it, and code would lose its indentation), a line a
/// program redrew with a carriage return as its last drawing, and no other
/// control characters. Line breaks stay.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut line_start = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // A control sequence: up to its final letter.
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                // An operating-system command (a window title, a link): up
                // to its bell or string terminator.
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                // Any other escape is itself and one more character.
                _ => {}
            },
            '\n' => {
                out.push('\n');
                line_start = out.len();
            }
            // Before a line break it is only Windows' line ending.
            '\r' if matches!(chars.peek(), Some('\n') | None) => {}
            '\r' => out.truncate(line_start),
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The end of `text` in at most `max` columns, with "…" in front when its
/// start was cut: for a path, or a line being typed, where the end matters.
pub fn fit_end(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    let mut used = 1;
    let mut start = text.len();
    for (i, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > max {
            break;
        }
        start = i;
    }
    format!("…{}", &text[start..])
}

/// Paint `area` in `style`, with nothing written in it.
pub fn fill(buf: &mut Buffer, area: Rect, style: Style) {
    buf.set_style(area, style);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(" ");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commands_output_is_made_plain_for_the_screen() {
        assert_eq!(plain("\u{1b}[1m\u{1b}[31merror\u{1b}[0m: no"), "error: no", "colour codes go");
        assert_eq!(plain("\u{1b}]0;title\u{7}ok \u{1b}]8;;http://x\u{1b}\\link"), "ok link", "so do titles and links");
        assert_eq!(plain("\tfn main() {\r\n\t\tx\r\n}"), "    fn main() {\n        x\n}", "tabs keep their indentation");
        assert_eq!(plain("Compiling 1/9\rCompiling 9/9\rFinished\nnext"), "Finished\nnext", "a redrawn line is its last drawing");
        assert_eq!(plain("bell\u{7} and nul\u{0}"), "bell and nul");
    }

    #[test]
    fn titles_are_cut_by_columns_with_an_ellipsis() {
        assert_eq!(fit("Continue probe HTML audit", 12), "Continue pr…");
        assert_eq!(fit("short", 12), "short");
        assert!(fit("আলো আলো আলো", 4).width() <= 4);
        assert_eq!(fit_end("E:\\VOID-EDITOR\\Aurora-Agent-IDE", 18), "…\\Aurora-Agent-IDE");
        assert_eq!(fit_end("short", 12), "short");
    }
}
