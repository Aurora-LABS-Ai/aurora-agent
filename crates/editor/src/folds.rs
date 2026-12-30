//! Folding by indentation, for the languages where braces say nothing.

use gpui_kit::component::input::FoldRange;

/// Languages folded by their indentation.
pub fn by_indent(language: &str) -> bool {
    matches!(language, "py" | "yaml")
}

/// A line folds the deeper-indented lines under it.
pub fn indent_folds(text: &str, tab_width: usize) -> Vec<FoldRange> {
    let mut folds = Vec::new();
    // Lines still waiting for their end: (line, indent).
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut last = 0;
    let mut close = |open: &mut Vec<(usize, usize)>, indent: usize, last: usize| {
        while let Some(&(line, depth)) = open.last() {
            if depth < indent {
                break;
            }
            open.pop();
            if last > line {
                folds.push(FoldRange::new(line, last));
            }
        }
    };
    for (number, line) in text.split('\n').enumerate() {
        let mut indent = 0;
        let mut blank = true;
        for c in line.chars() {
            match c {
                ' ' => indent += 1,
                '\t' => indent += tab_width - indent % tab_width.max(1),
                '\r' => {}
                _ => {
                    blank = false;
                    break;
                }
            }
        }
        if blank {
            continue;
        }
        close(&mut open, indent, last);
        open.push((number, indent));
        last = number;
    }
    close(&mut open, 0, last);
    folds.sort_by_key(|f| f.start_line);
    folds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<(usize, usize)> {
        indent_folds(text, 4)
            .into_iter()
            .map(|f| (f.start_line, f.end_line))
            .collect()
    }

    #[test]
    fn blocks_end_before_the_next_line_at_their_level() {
        let text = "def a():\n    if x:\n        y\n\n    z\n\ndef b():\n    pass\n";
        assert_eq!(spans(text), [(0, 4), (1, 2), (6, 7)]);
        assert_eq!(spans("a:\n\tb:\n\t\tc: 1\n"), [(0, 2), (1, 2)]);
        assert_eq!(spans("flat\nlines\n"), []);
        assert_eq!(spans(""), []);
    }
}
