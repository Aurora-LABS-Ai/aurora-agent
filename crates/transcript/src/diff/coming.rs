//! A change that is still being written. Nothing is matched yet: what it takes
//! away, then what it puts there, so a line that is on screen stays where it is
//! while the next ones come.

use super::highlight::Growing;
use super::{lines_of, FileDiff};

/// Kept from one piece to the next, for one file.
#[derive(Default)]
pub struct ComingDiff {
    old: Growing,
    new: Growing,
}

impl ComingDiff {
    /// The rows of the change as far as it has come.
    pub fn read(&mut self, path: &str, old: &str, new: &str) -> FileDiff {
        let (mut rows, _, removed) = lines_of(old, "");
        let (coming, added, _) = lines_of("", new);
        let mut colors = self.old.colored(path, old);
        colors.resize_with(rows.len(), Default::default);
        colors.extend(self.new.colored(path, new));
        rows.extend(coming);
        colors.resize_with(rows.len(), Default::default);
        FileDiff {
            path: path.to_string(),
            rows,
            added,
            removed,
            colors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::Kind;

    #[test]
    fn a_new_file_looks_the_same_while_it_is_written_and_when_it_is_whole() {
        let text = "fn a() {\n    1\n}\n";
        let mut coming = ComingDiff::default();
        let half = coming.read("a.rs", "", "fn a() {\n    1");
        assert_eq!((half.rows.len(), half.added, half.removed), (2, 2, 0));
        assert_eq!(coming.read("a.rs", "", text), FileDiff::new("a.rs", "", text));
    }

    #[test]
    fn what_goes_stands_above_what_comes() {
        let diff = ComingDiff::default().read("a.rs", "one\ntwo\n", "one\nthr");
        let rows: Vec<(Kind, &str)> = diff.rows.iter().map(|row| (row.kind, row.text.as_str())).collect();
        assert_eq!(
            rows,
            [(Kind::Removed, "one"), (Kind::Removed, "two"), (Kind::Added, "one"), (Kind::Added, "thr")]
        );
        assert_eq!(diff.colors.len(), 4);
    }
}
