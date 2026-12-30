//! What is framed around the cursor: the bracket and its partner, and the
//! other places the word under it appears.

use std::ops::Range;

use aurora_theme as theme;
use gpui_kit::component::input::{
    EditorState, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::*;

use crate::occurrence::word_at;

/// Past this size the whole text is not searched on every cursor move.
const LARGE: usize = 1024 * 1024;
/// How far a partner bracket is looked for.
const REACH: usize = 100_000;

/// The bracket just before or after `at`, and its partner. Brackets inside
/// strings and comments are counted like any other.
pub fn bracket_pair(text: &[u8], at: usize) -> Option<(usize, usize)> {
    let pair = |b: u8| match b {
        b'(' => Some((b')', true)),
        b'[' => Some((b']', true)),
        b'{' => Some((b'}', true)),
        b')' => Some((b'(', false)),
        b']' => Some((b'[', false)),
        b'}' => Some((b'{', false)),
        _ => None,
    };
    let (here, (partner, forward)) = [Some(at), at.checked_sub(1)]
        .into_iter()
        .flatten()
        .find_map(|i| Some((i, pair(*text.get(i)?)?)))?;
    let own = text[here];
    let mut depth = 0usize;
    let mut step = |i: usize| {
        if text[i] == own {
            depth += 1;
        } else if text[i] == partner {
            if depth == 0 {
                return Some((here, i));
            }
            depth -= 1;
        }
        None
    };
    if forward {
        (here + 1..text.len()).take(REACH).find_map(&mut step)
    } else {
        (0..here).rev().take(REACH).find_map(&mut step)
    }
}

/// The other whole-word appearances of the word under the cursor, or of a
/// selected whole word.
pub fn same_words(text: &str, selection: Range<usize>) -> Vec<Range<usize>> {
    let Some(word) = word_at(text, selection.start) else {
        return Vec::new();
    };
    if !selection.is_empty() && selection != word {
        return Vec::new();
    }
    let needle = &text[word];
    let found: Vec<Range<usize>> = text
        .match_indices(needle)
        .map(|(i, _)| i..i + needle.len())
        .filter(|r| word_at(text, r.start).as_ref() == Some(r))
        .collect();
    if found.len() > 1 {
        found
    } else {
        Vec::new()
    }
}

#[derive(Default)]
pub struct Highlights {
    at: Option<(Range<usize>, usize)>,
    frames: Option<RangeDecorationCollection>,
}

impl Highlights {
    /// Follow the cursor. Cheap when neither it nor the text's length moved.
    pub fn update(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        let state = editor.read(cx);
        let selection = state.selected_range();
        let key = (selection.clone(), state.text().len());
        if self.at.as_ref() == Some(&key) {
            return;
        }
        self.at = Some(key);
        let mut ranges = Vec::new();
        if state.text().len() <= LARGE {
            let text = state.text().to_string();
            if selection.is_empty() {
                if let Some((a, b)) = bracket_pair(text.as_bytes(), selection.start) {
                    ranges.extend([a..a + 1, b..b + 1]);
                }
            }
            ranges.extend(same_words(&text, selection));
        }
        let color = theme::get(cx).color.border_strong;
        let frames = ranges
            .into_iter()
            .map(|r| {
                RangeDecoration::new(r)
                    .with_style(RangeDecorationStyle::Frame)
                    .with_color(color)
            })
            .collect();
        match &self.frames {
            Some(collection) => collection.set(frames, cx),
            None => {
                self.frames = Some(editor.update(cx, |state, cx| {
                    state.create_range_decorations_collection(frames, cx)
                }));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.frames.as_ref().map_or(Vec::new(), |f| f.get_ranges(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{bracket_pair, same_words};

    #[test]
    fn brackets_find_their_partner_both_ways() {
        let text = b"a(b[c](d)) }";
        assert_eq!(bracket_pair(text, 1), Some((1, 9)));
        assert_eq!(bracket_pair(text, 10), Some((9, 1)), "just after it");
        assert_eq!(bracket_pair(text, 3), Some((3, 5)));
        assert_eq!(bracket_pair(text, 12), None, "no partner");
        assert_eq!(bracket_pair(text, 0), None);
    }

    #[test]
    fn the_word_under_the_cursor_is_framed_where_it_appears() {
        let text = "ab abc ab";
        assert_eq!(same_words(text, 1..1), [0..2, 7..9]);
        assert_eq!(same_words(text, 0..2), [0..2, 7..9]);
        assert!(same_words(text, 0..1).is_empty(), "part of a word selected");
        assert!(same_words(text, 4..4).is_empty(), "appears once");
    }
}
