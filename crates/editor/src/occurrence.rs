//! Ctrl+D: select the word, then the next place it appears, one cursor each.

use std::ops::Range;

use gpui_kit::component::input::EditorState;
use gpui_kit::{Context, Window};

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around or just before `offset`.
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(offset, |(i, _)| i);
    let end = text[offset..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| offset + i);
    (start < end).then_some(start..end)
}

fn whole(text: &str, range: &Range<usize>) -> bool {
    !text[..range.start].chars().next_back().is_some_and(is_word)
        && !text[range.end..].chars().next().is_some_and(is_word)
}

/// The first place `needle` appears after `from`, going round to the start,
/// that no cursor is on yet.
pub fn next_occurrence(
    text: &str,
    needle: &str,
    from: usize,
    taken: &[Range<usize>],
    whole_word: bool,
) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let found = |at: usize| {
        let range = at..at + needle.len();
        let free = !taken
            .iter()
            .any(|t| t.start < range.end && range.start < t.end);
        (free && (!whole_word || whole(text, &range))).then_some(range)
    };
    let after = text[from..].match_indices(needle).map(|(i, _)| from + i);
    let before = text.match_indices(needle).map(|(i, _)| i);
    after
        .chain(before.take_while(|&i| i < from))
        .find_map(found)
}

/// What the last Ctrl+D left behind, so the next one carries on from there.
#[derive(Default)]
pub struct Run {
    selections: Vec<Range<usize>>,
    last: usize,
    whole_word: bool,
}

pub fn select_next(
    state: &mut EditorState,
    run: &mut Run,
    _: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let text = state.text().to_string();
    let selections: Vec<Range<usize>> = state.selections().into_iter().map(|(r, _)| r).collect();
    let Some(primary) = selections.first().cloned() else {
        return;
    };
    let carrying_on = selections == run.selections;
    if primary.is_empty() {
        if let Some(word) = word_at(&text, primary.start) {
            state.set_selected_range(word, cx);
            run.whole_word = true;
            run.last = state.selected_range().end;
            run.selections = vec![state.selected_range()];
        }
        return;
    }
    if !carrying_on {
        // Chosen by hand: match it wherever it is, as written.
        run.whole_word = false;
        run.last = selections.iter().map(|r| r.end).max().unwrap_or(primary.end);
    }
    let needle = &text[primary];
    if let Some(next) = next_occurrence(&text, needle, run.last, &selections, run.whole_word) {
        run.last = next.end;
        state.add_selection(next, cx);
        run.selections = state.selections().into_iter().map(|(r, _)| r).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_under_the_cursor() {
        let text = "let café_1 = café;";
        assert_eq!(word_at(text, 4), Some(4..11));
        assert_eq!(word_at(text, 11), Some(4..11), "just after it");
        assert_eq!(word_at(text, 12), None);
        assert_eq!(word_at("", 0), None);
    }

    #[test]
    fn the_next_place_goes_round_and_skips_taken_ones() {
        let text = "ab abc ab";
        assert_eq!(next_occurrence(text, "ab", 2, &[0..2], false), Some(3..5));
        assert_eq!(next_occurrence(text, "ab", 2, &[0..2], true), Some(7..9));
        assert_eq!(next_occurrence(text, "ab", 9, &[7..9], true), Some(0..2));
        assert_eq!(next_occurrence(text, "ab", 9, &[0..2, 7..9], true), None);
    }
}
