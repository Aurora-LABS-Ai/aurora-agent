//! Changing an editor's text from outside (the disk, the agent) as one edit of
//! only what differs, so the cursor, the view and undo stay as they were.

use std::ops::Range;

use gpui_kit::component::input::EditorState;
use gpui_kit::{Context, Window};

/// The smallest single edit that turns `old` into `new`: the range of `old` to
/// replace and the range of `new` to put there.
pub fn difference(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
    if old == new {
        return None;
    }
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let shortest = a.len().min(b.len()) - start;
    let mut tail = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(shortest)
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(old.len() - tail) {
        tail -= 1;
    }
    Some((start..old.len() - tail, start..new.len() - tail))
}

/// Where an offset of the old text is in the new one.
pub fn moved(offset: usize, old: &Range<usize>, new: &Range<usize>) -> usize {
    if offset <= old.start {
        offset
    } else if offset >= old.end {
        offset - old.end + new.end
    } else {
        offset.min(new.end)
    }
}

pub fn replace_text(
    state: &mut EditorState,
    new: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let old = state.text().to_string();
    let Some((before, after)) = difference(&old, new) else {
        return;
    };
    let selections = state.selections();
    let scroll = state.scroll_offset();
    state.set_selected_range(before.clone(), cx);
    state.replace(new[after.clone()].to_string(), window, cx);
    let selections = selections
        .into_iter()
        .map(|(range, reversed)| {
            let at = |o| moved(o, &before, &after);
            (at(range.start)..at(range.end), reversed)
        })
        .collect();
    state.set_selections(selections, cx);
    state.set_scroll_offset(scroll, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(old: &str, new: &str) -> String {
        match difference(old, new) {
            None => old.into(),
            Some((before, after)) => {
                format!("{}{}{}", &old[..before.start], &new[after], &old[before.end..])
            }
        }
    }

    #[test]
    fn one_edit_turns_the_old_text_into_the_new() {
        for (old, new) in [
            ("", ""),
            ("abc", "abc"),
            ("", "abc"),
            ("abc", ""),
            ("aaaa", "aa"),
            ("aa", "aaaa"),
            ("one two three", "one 2 three"),
            ("héllo", "hèllo"),
            ("é", "ée"),
            ("\u{4f60}a", "\u{4f61}a"),
        ] {
            assert_eq!(applied(old, new), new, "{old:?} -> {new:?}");
        }
    }

    #[test]
    fn a_cursor_after_the_change_moves_with_its_text() {
        let (before, after) = difference("a\nb\nc\n", "a\nnew\nb\nc\n").unwrap();
        // The caret before "c" stays before "c".
        assert_eq!(moved(4, &before, &after), 8);
        assert_eq!(moved(1, &before, &after), 1);
    }
}
