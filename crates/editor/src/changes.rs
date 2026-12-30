//! Which lines differ between two texts, for the marks beside them.

use std::ops::Range;

use similar::{Algorithm, DiffTag};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Changed,
    /// Lines were taken out here; the mark sits on the line after.
    Removed,
}

/// The changed rows of `new`, counted from 0.
pub fn lines(old: &str, new: &str) -> Vec<(Range<usize>, Kind)> {
    let old: Vec<&str> = old.split('\n').collect();
    let new: Vec<&str> = new.split('\n').collect();
    similar::capture_diff_slices(Algorithm::Myers, &old, &new)
        .into_iter()
        .filter_map(|op| {
            let at = op.new_range();
            match op.tag() {
                DiffTag::Equal => None,
                DiffTag::Insert => Some((at, Kind::Added)),
                DiffTag::Replace => Some((at, Kind::Changed)),
                DiffTag::Delete => {
                    let row = at.start.min(new.len() - 1);
                    Some((row..row + 1, Kind::Removed))
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_changed_and_removed_lines_are_told_apart() {
        assert_eq!(lines("a\nb\nc\n", "a\nb\nc\n"), []);
        assert_eq!(lines("a\nc\n", "a\nb\nc\n"), [(1..2, Kind::Added)]);
        assert_eq!(lines("a\nb\nc\n", "a\nB\nc\n"), [(1..2, Kind::Changed)]);
        assert_eq!(lines("a\nb\nc\n", "a\nc\n"), [(1..2, Kind::Removed)]);
        assert_eq!(lines("a\nb", "a"), [(0..1, Kind::Removed)]);
    }
}
