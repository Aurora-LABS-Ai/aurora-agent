//! A line diff of one file, worked out once and drawn by [`DiffView`]. The edit
//! result and the Review panel use the same one.

mod coming;
mod highlight;
mod lines;
mod near;
mod split;
mod view;

pub(crate) use coming::ComingDiff;
pub(crate) use near::{Fit, Heights, Near};
pub use highlight::{lines_colored, Spans, Token};
pub use lines::{lines_of, Kind, Line};
pub use split::SplitDiff;
pub use view::DiffView;

/// One file's changes.
#[derive(Clone, Debug, PartialEq)]
pub struct FileDiff {
    pub path: String,
    /// The changed lines with a few around them; long unchanged runs are folded.
    pub rows: Vec<Line>,
    pub added: usize,
    pub removed: usize,
    /// The coloured runs of each row, same order as `rows`.
    pub colors: Vec<Spans>,
}

impl FileDiff {
    /// From the whole text before and after. Do this once, not on every draw.
    pub fn new(path: impl Into<String>, old: &str, new: &str) -> Self {
        let path = path.into();
        let (rows, added, removed) = lines_of(old, new);
        let (before, after) = (lines_colored(&path, old), lines_colored(&path, new));
        let colors = rows
            .iter()
            .map(|row| match (row.kind, row.old, row.new) {
                (Kind::Removed, Some(line), _) => before.get(line - 1),
                (Kind::Gap, ..) => None,
                (_, _, Some(line)) => after.get(line - 1),
                _ => None,
            })
            .map(|spans| spans.cloned().unwrap_or_default())
            .collect();
        Self {
            path,
            rows,
            added,
            removed,
            colors,
        }
    }
}
