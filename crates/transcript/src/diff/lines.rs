//! A line diff (`diff.ts`): shared ends trimmed, the middle matched, long
//! unchanged runs folded. Pure.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Removed,
    Same,
    /// Unchanged lines left out.
    Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

/// Unchanged lines kept on each side of a change.
const CONTEXT: usize = 3;
/// Above this many cells the middle is shown as all removed, then all added.
const MAX_MATRIX: usize = 4_000_000;

fn split(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

fn middle(a: &[&str], b: &[&str]) -> Vec<(Kind, usize)> {
    if a.len().saturating_mul(b.len()) > MAX_MATRIX {
        return (0..a.len())
            .map(|i| (Kind::Removed, i))
            .chain((0..b.len()).map(|j| (Kind::Added, j)))
            .collect();
    }
    let width = b.len() + 1;
    let mut longest = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = if a[i] == b[j] {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push((Kind::Same, j));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || longest[(i + 1) * width + j] >= longest[i * width + j + 1])
        {
            out.push((Kind::Removed, i));
            i += 1;
        } else {
            out.push((Kind::Added, j));
            j += 1;
        }
    }
    out
}

/// The rows of a diff, with how many lines were added and removed.
pub fn lines_of(old: &str, new: &str) -> (Vec<Line>, usize, usize) {
    let (a, b) = (split(old), split(new));
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let foot = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut all: Vec<Line> = Vec::new();
    let same = |old: usize, new: usize, text: &str| Line {
        kind: Kind::Same,
        old: Some(old + 1),
        new: Some(new + 1),
        text: text.to_string(),
    };
    all.extend((0..head).map(|i| same(i, i, a[i])));
    let (mid_a, mid_b) = (&a[head..a.len() - foot], &b[head..b.len() - foot]);
    let (mut old_at, mut new_at) = (head, head);
    let (mut added, mut removed) = (0, 0);
    for (kind, _) in middle(mid_a, mid_b) {
        match kind {
            Kind::Removed => {
                all.push(Line {
                    kind,
                    old: Some(old_at + 1),
                    new: None,
                    text: a[old_at].to_string(),
                });
                old_at += 1;
                removed += 1;
            }
            Kind::Added => {
                all.push(Line {
                    kind,
                    old: None,
                    new: Some(new_at + 1),
                    text: b[new_at].to_string(),
                });
                new_at += 1;
                added += 1;
            }
            _ => {
                all.push(same(old_at, new_at, a[old_at]));
                old_at += 1;
                new_at += 1;
            }
        }
    }
    all.extend((0..foot).map(|i| same(old_at + i, new_at + i, a[old_at + i])));

    // Keep a few lines around every change; fold the rest.
    let keep: Vec<bool> = (0..all.len())
        .map(|i| {
            let from = i.saturating_sub(CONTEXT);
            let to = (i + CONTEXT + 1).min(all.len());
            all[from..to].iter().any(|line| line.kind != Kind::Same)
        })
        .collect();
    let mut out = Vec::new();
    let mut hidden = 0;
    for (line, keep) in all.into_iter().zip(keep) {
        if keep {
            if hidden > 0 {
                out.push(gap(hidden));
                hidden = 0;
            }
            out.push(line);
        } else {
            hidden += 1;
        }
    }
    if hidden > 0 && !out.is_empty() {
        out.push(gap(hidden));
    }
    (out, added, removed)
}

fn gap(count: usize) -> Line {
    Line {
        kind: Kind::Gap,
        old: None,
        new: None,
        text: format!("{count} unchanged {}", if count == 1 { "line" } else { "lines" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_three_lines_around_it_and_folds_the_rest() {
        let old: String = (1..=20).map(|n| format!("l{n}\n")).collect();
        let new = old.replace("l10\n", "ten\n");
        let (rows, added, removed) = lines_of(&old, &new);
        assert_eq!((added, removed), (1, 1));
        assert_eq!(rows[0].text, "6 unchanged lines");
        let shown: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            shown[1..shown.len() - 1],
            ["l7", "l8", "l9", "l10", "ten", "l11", "l12", "l13"]
        );
        assert_eq!(rows.last().map(|r| r.kind), Some(Kind::Gap));
        // A whole new file is all added.
        let (rows, added, removed) = lines_of("", "a\nb\n");
        assert_eq!((added, removed, rows.len()), (2, 0, 2));
    }
}
