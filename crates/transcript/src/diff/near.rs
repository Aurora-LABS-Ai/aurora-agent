//! Only the lines near the view are made. A line costs the same whether it is
//! seen or not, and a box of 600 of them took 27 ms of every frame while a file
//! was being written (2027-01-02). Every line is drawn once, so its height is
//! known and never guessed; far from the view that height stands in its place.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::*;

use super::FileDiff;

/// What the lines' heights hang on.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Fit {
    pub width: Pixels,
    /// The height of a line that does not wrap.
    pub line: Pixels,
    pub font: SharedString,
}

/// The heights of one file's lines, kept while its box is open.
#[derive(Default)]
pub(crate) struct Heights {
    of: Option<Rc<FileDiff>>,
    fit: Fit,
    rows: Vec<Option<f32>>,
    /// The first line shown, and how many lines there were, while it was
    /// written before the reader's eyes.
    written: Option<(usize, usize)>,
}

impl Heights {
    /// Forget what no longer holds: another width or font, a line that changed.
    pub fn know(&mut self, file: &Rc<FileDiff>, fit: &Fit) {
        if self.fit != *fit {
            self.fit = fit.clone();
            self.rows.clear();
        }
        let before = self.of.replace(file.clone());
        let before = before.filter(|before| !Rc::ptr_eq(before, file));
        if let Some(before) = before {
            for (at, height) in self.rows.iter_mut().enumerate() {
                let same = match (before.rows.get(at), file.rows.get(at)) {
                    (Some(was), Some(is)) => was.kind == is.kind && was.text == is.text,
                    _ => false,
                };
                if !same {
                    *height = None;
                }
            }
        }
        self.rows.resize(file.rows.len(), None);
    }

    /// The lines to show, `most` of them when they have not been seen before.
    /// Of a file being written the end, and what was shown of it stays when it
    /// is whole.
    pub fn part(&mut self, writing: bool, most: usize) -> Range<usize> {
        let rows = self.rows.len();
        if writing {
            let from = self.written.map_or(rows.saturating_sub(most), |(from, _)| from.min(rows));
            self.written = Some((from, rows));
            return from..rows;
        }
        match self.written {
            // The last lines may have come together with its end.
            Some((from, written)) if rows >= written => from..rows.min(written + most),
            _ => 0..rows.min(most),
        }
    }

    /// How tall these lines are together; one not drawn yet counts as one line.
    pub fn tall(&self, part: Range<usize>) -> f32 {
        self.rows[part].iter().map(|height| height.unwrap_or(f32::from(self.fit.line))).sum()
    }
}

/// A file's place in the box it scrolls in.
pub(crate) struct Near {
    pub files: Rc<RefCell<Vec<Heights>>>,
    /// Which of them.
    pub number: usize,
    /// What is to be drawn, from the top of its first shown line.
    pub sight: Range<f32>,
}

/// A line to draw, or the room of those that are not.
#[derive(Debug, PartialEq)]
pub(super) enum Piece {
    Row(usize),
    Room(f32),
}

impl Near {
    pub(super) fn pieces(&self, part: Range<usize>) -> Vec<Piece> {
        let files = self.files.borrow();
        let heights = &files[self.number];
        let line = f32::from(heights.fit.line);
        let mut out = Vec::new();
        let mut top = 0.0;
        for row in part {
            let known = heights.rows.get(row).copied().flatten();
            let bottom = top + known.unwrap_or(line);
            match known {
                Some(height) if bottom < self.sight.start || top > self.sight.end => match out.last_mut() {
                    Some(Piece::Room(room)) => *room += height,
                    _ => out.push(Piece::Room(height)),
                },
                _ => out.push(Piece::Row(row)),
            }
            top = bottom;
        }
        out
    }

    /// Keeps the heights of the lines that were drawn.
    pub(super) fn listen(self, drawn: Vec<Option<usize>>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) {
        move |bounds, _, _| {
            let mut files = self.files.borrow_mut();
            let Some(heights) = files.get_mut(self.number) else { return };
            for (row, bounds) in drawn.iter().zip(bounds) {
                if let Some(height) = row.and_then(|row| heights.rows.get_mut(row)) {
                    *height = Some(f32::from(bounds.size.height));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{px, FileDiff, Fit, Heights, Near, Piece, Rc, RefCell};

    fn lines(count: usize) -> Rc<FileDiff> {
        let text: String = (0..count).map(|n| format!("line {n}\n")).collect();
        Rc::new(FileDiff::new("a.txt", "", &text))
    }

    fn fit(width: f32) -> Fit {
        Fit { width: px(width), line: px(10.0), font: "Mono".into() } // theme-exempt: made-up sizes
    }

    #[test]
    fn a_line_is_drawn_once_and_then_only_near_the_view() {
        let mut heights = Heights::default();
        heights.know(&lines(6), &fit(100.0));
        let files = Rc::new(RefCell::new(vec![heights]));
        let near = |sight| Near { files: files.clone(), number: 0, sight };
        assert!(near(0.0..1.0).pieces(0..6).iter().all(|piece| matches!(piece, Piece::Row(_))), "not seen yet");
        // The second line wraps.
        files.borrow_mut()[0].rows = [10.0, 20.0, 10.0, 10.0, 10.0, 10.0].map(Some).to_vec();
        let pieces = near(35.0..45.0).pieces(0..6);
        assert_eq!(pieces, [Piece::Room(30.0), Piece::Row(2), Piece::Row(3), Piece::Room(20.0)]);
        // One more line: the others keep what is known of them.
        files.borrow_mut()[0].know(&lines(7), &fit(100.0));
        assert_eq!(files.borrow()[0].tall(0..7), 80.0);
        assert_eq!(near(0.0..1.0).pieces(0..7).last(), Some(&Piece::Row(6)));
        // Another width: nothing is known.
        files.borrow_mut()[0].know(&lines(7), &fit(90.0));
        assert!(files.borrow()[0].rows.iter().all(Option::is_none));
    }

    #[test]
    fn what_was_written_before_the_readers_eyes_stays_whole() {
        let mut heights = Heights::default();
        let mut shown = |count: usize, writing: bool| {
            heights.know(&lines(count), &fit(100.0));
            heights.part(writing, 5)
        };
        assert_eq!(shown(2, true), 0..2);
        assert_eq!(shown(9, true), 0..9, "a line that was shown does not leave");
        assert_eq!(shown(9, false), 0..9, "nor when the file is whole");
        assert_eq!(shown(10, false), 0..10, "its last line came with its end");
        assert_eq!(shown(3, false), 0..3, "the real change is another one");
        // Opened late: its end.
        let mut late = Heights::default();
        late.know(&lines(20), &fit(100.0));
        assert_eq!(late.part(true, 5), 15..20);
        // Never watched: its beginning.
        let mut whole = Heights::default();
        whole.know(&lines(20), &fit(100.0));
        assert_eq!(whole.part(false, 5), 0..5);
    }
}
