//! The big "aurora" on the start screen, in half blocks.
//!
//! The patterns are the probe's own (`Documents/aurora-terminal-palette-designs.html`):
//! Inter Bold drawn on a canvas and sampled to one pixel per half cell, exported
//! once and baked in, so the terminal shows the letters Alvan approved. Each
//! terminal cell is two pixels tall: `▀` with the top pixel as its colour and
//! the bottom pixel as its background.
//!
//! The light passes letter by letter, 0.25 s apart, every 9 s, as on the
//! window's home screen (`.agw-home-wordmark` in `07-rail-home.css`).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use super::theme::{color, mix, Theme};

/// One drawing of the word.
#[derive(Debug, PartialEq, Eq)]
pub struct Pattern {
    rows: &'static [&'static str],
    /// The column each letter ends at, left to right (six letters).
    edges: [u16; 6],
}

impl Pattern {
    pub fn width(&self) -> u16 {
        self.rows[0].len() as u16
    }

    /// Terminal rows: two pixel rows each.
    pub fn height(&self) -> u16 {
        self.rows.len().div_ceil(2) as u16
    }

    fn on(&self, x: usize, y: usize) -> bool {
        self.rows.get(y).and_then(|row| row.as_bytes().get(x)).is_some_and(|b| *b == b'#')
    }

    fn letter(&self, x: u16) -> usize {
        self.edges.iter().position(|edge| x < *edge).unwrap_or(5)
    }
}

/// 16 pixels tall (8 rows), for terminals at least 104 columns wide.
pub static LARGE: Pattern = Pattern {
    rows: &[
        ".......#####....................................##........#####..................##......#####........",
        "...###########......#####.....######....#####.####.....###########......######.####...###########.....",
        "...############.....#####.....######....##########....#############.....###########...############....",
        "...#############....#####.....######....##########...###############....###########...############....",
        "...#.......#####....#####.....######....##########..######....######....###########...#.......#####...",
        "...........#####....#####.....######....######......######.....######...#######...............#####...",
        ".......#########....#####.....######....#####.......#####.......#####...######............#########...",
        "....############....#####.....######....#####.......#####.......#####...######........#############...",
        "..##############....#####.....######....#####.......#####.......#####...######.......##############...",
        "..#####....#####....#####.....######....#####.......#####.......#####...######.......#####....#####...",
        ".#####.....#####....#####.....######....#####.......#####.......#####...######......#####.....#####...",
        ".#####.....#####....#####.....######....#####.......######.....######...######......#####.....#####...",
        ".######...######....#######.########....#####........######...######....######......######...######...",
        "..##############....################....#####........##############.....######......###############...",
        "..##############.....###############....#####.........############......######.......##############...",
        "...#######.#####......#######..#####....#####...........#########.......######........######..#####...",
    ],
    edges: [18, 38, 51, 70, 83, 101],
};

/// 12 pixels tall (6 rows), for terminals 80–103 columns wide or short ones.
pub static SMALL: Pattern = Pattern {
    rows: &[
        "....#####......###.....###....###...##.....#####.......###..##....#####......",
        "..#########....####....####...########...#########....####.####.#########....",
        "..##########...####....####...########..###########...#########.##########...",
        "........####...####....####...######.#.#####...#####..######..........####...",
        "........####...####....####...####.....####.....####..#####...........####...",
        "...#########...####....####...####.....####.....####..####.......#########...",
        "..##########...####....####...####.....####.....####..####......##########...",
        ".####....###...####....####...####.....####.....####..####.....####....###...",
        ".####...####...####....####...####.....####.....####..####.....####...####...",
        ".#####.#####...############...####......###########...####.....#####.#####...",
        "..##########....###########...####......##########....####......##########...",
        "..######.###.....#####.####...####........#######.....####.......#####.###...",
    ],
    edges: [14, 28, 38, 53, 63, 76],
};

/// How lit one letter is at `ms` into the 9-second cycle: up over 0.53 s,
/// down over the next 0.97 s, then dark.
fn light(ms: u64, letter: usize) -> f32 {
    let start = letter as u64 * 250;
    let local = (ms + 9_000 - start % 9_000) % 9_000;
    match local {
        0..530 => local as f32 / 530.0,
        530..1_500 => 1.0 - (local - 530) as f32 / 970.0,
        _ => 0.0,
    }
}

/// Whether the light is passing at `ms`, so the caller can redraw often only
/// then and sleep the rest of the cycle.
pub fn is_lit(ms: u64) -> bool {
    (ms % 9_000) < 6 * 250 + 1_500
}

/// Draw `pattern` with its top-left corner at `at`, clipped to `buf`.
/// `ms` is the time into the light's cycle; `None` draws it at rest.
pub fn draw(buf: &mut Buffer, at: (u16, u16), pattern: &Pattern, theme: &Theme, ms: Option<u64>) {
    let width = pattern.width();
    let px_rows = pattern.rows.len();
    let bg = theme.bg;
    let area = buf.area;
    for row in 0..pattern.height() {
        let y = at.1 + row;
        if y >= area.bottom() {
            break;
        }
        for col in 0..width {
            let x = at.0 + col;
            if x >= area.right() {
                break;
            }
            let lit = ms.map_or(0.0, |ms| light(ms, pattern.letter(col))) * 0.85;
            let px = |py: usize| -> Option<[u8; 3]> {
                pattern.on(col as usize, py).then(|| {
                    let fx = f32::from(col) / f32::from(width.saturating_sub(1).max(1));
                    let fy = py as f32 / (px_rows.saturating_sub(1).max(1)) as f32;
                    mix(theme.wordmark.at(bg, fx, fy), theme.wordmark.light, lit)
                })
            };
            let top = px(row as usize * 2);
            let bottom = px(row as usize * 2 + 1);
            let (symbol, fg, back) = match (top, bottom) {
                (Some(t), Some(b)) => ("▀", t, b),
                (Some(t), None) => ("▀", t, bg),
                (None, Some(b)) => ("▄", b, bg),
                (None, None) => (" ", bg, bg),
            };
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(symbol).set_style(Style::new().fg(color(fg)).bg(color(back)));
            }
        }
    }
}

/// The area the pattern covers when centred in `within`, from row `y`.
pub fn centred(pattern: &Pattern, within: Rect, y: u16) -> Rect {
    let w = pattern.width().min(within.width);
    Rect::new(within.x + (within.width - w) / 2, y, w, pattern.height())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_of_a_pattern_is_the_same_width() {
        for pattern in [&LARGE, &SMALL] {
            assert!(pattern.rows.iter().all(|r| r.len() == pattern.rows[0].len()));
            assert_eq!(pattern.edges[5] as usize, pattern.width() as usize - 1);
        }
        assert_eq!(LARGE.height(), 8);
        assert_eq!(SMALL.height(), 6);
    }

    #[test]
    fn the_light_crosses_the_word_then_rests() {
        assert_eq!(light(0, 0), 0.0);
        assert!(light(530, 0) > 0.99, "first letter at its brightest");
        assert!(light(530 + 250, 1) > 0.99, "the next one 0.25 s later");
        assert_eq!(light(5_000, 5), 0.0, "all dark by five seconds in");
        assert!(is_lit(100) && !is_lit(5_000));
    }

    #[test]
    fn a_cell_with_both_pixels_on_is_an_upper_half_block_over_the_lower_colour() {
        let theme = &super::super::theme::built_in()[0];
        let mut buf = Buffer::empty(Rect::new(0, 0, 110, 10));
        draw(&mut buf, (0, 0), &LARGE, theme, None);
        // Row 1 of the pattern (pixels 2 and 3) at column 3: both on.
        let cell = &buf[(3, 1)];
        assert_eq!(cell.symbol(), "▀");
        assert_ne!(cell.fg, cell.bg, "two different shades of the gradient");
    }
}
