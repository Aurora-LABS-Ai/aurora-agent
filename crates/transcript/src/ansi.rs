//! Terminal colour codes as styled ranges (`ansi.ts`): colour, weight, dim and
//! underline are kept, every other sequence is dropped.

use std::ops::Range;

use aurora_theme as theme;
use gpui_kit::{App, HighlightStyle, UnderlineStyle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// One of the 16 terminal colours.
    pub color: Option<u8>,
    pub bold: bool,
    pub dim: bool,
    pub underline: bool,
}

/// The text without its codes, and the ranges that are styled.
pub fn parse(input: &str) -> (String, Vec<(Range<usize>, Style)>) {
    let mut text = String::with_capacity(input.len());
    let mut styled = Vec::new();
    let mut style = Style::default();
    let mut from = 0;
    let mut chars = input.chars().peekable();
    let mut close = |style: Style, from: usize, to: usize| {
        if style != Style::default() && to > from {
            styled.push((from..to, style));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    let mut codes = String::new();
                    let mut last = None;
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            last = Some(c);
                            break;
                        }
                        codes.push(c);
                    }
                    if last == Some('m') {
                        close(style, from, text.len());
                        apply(&mut style, &codes);
                        from = text.len();
                    }
                }
                // An operating-system command runs to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            // A bare return redraws the line: keep only what follows it.
            '\r' => {
                let line = text.rfind('\n').map_or(0, |at| at + 1);
                close(style, from, text.len());
                text.truncate(line);
                from = line;
            }
            c => text.push(c),
        }
    }
    close(style, from, text.len());
    styled.retain(|(range, _)| range.end <= text.len());
    (text, styled)
}

fn apply(style: &mut Style, codes: &str) {
    let mut codes = codes.split(';').map(|c| c.parse::<u16>().unwrap_or(0));
    while let Some(code) = codes.next() {
        match code {
            0 => *style = Style::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            4 => style.underline = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            24 => style.underline = false,
            30..=37 => style.color = Some(code as u8 - 30),
            90..=97 => style.color = Some(code as u8 - 90 + 8),
            39 => style.color = None,
            // Extended colours: the 16 are kept, others fall back to plain.
            38 | 48 => {
                let value = match codes.next() {
                    Some(5) => codes.next(),
                    Some(2) => {
                        codes.nth(2);
                        None
                    }
                    _ => None,
                };
                if code == 38 {
                    style.color = value.and_then(|v| u8::try_from(v).ok()).filter(|&v| v < 16);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_become_ranges_and_other_codes_vanish() {
        let (text, styled) = parse("a \u{1b}[31;1mred\u{1b}[0m b\u{1b}[2K\n50%\r100%");
        assert_eq!(text, "a red b\n100%");
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].0, 2..5);
        assert_eq!((styled[0].1.color, styled[0].1.bold), (Some(1), true));
    }
}

/// The styled ranges of [`parse`] as GPUI highlights, in the terminal's colours.
pub fn highlights(
    styled: Vec<(Range<usize>, Style)>,
    cx: &App,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let t = theme::get(cx);
    styled
        .into_iter()
        .map(|(range, style)| {
            let base = style.color.map(|c| t.terminal.ansi[usize::from(c % 16)]);
            let highlight = HighlightStyle {
                color: if style.dim {
                    Some(base.unwrap_or(t.color.text_muted).opacity(theme::opacity::DIM))
                } else {
                    base
                },
                font_weight: style.bold.then_some(t.roles.get(theme::Role::Section).weight),
                underline: style.underline.then(|| UnderlineStyle {
                    thickness: theme::stroke::HAIRLINE,
                    ..Default::default()
                }),
                ..Default::default()
            };
            (range, highlight)
        })
        .collect()
}
