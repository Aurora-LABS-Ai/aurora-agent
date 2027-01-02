//! Words selected in the chat, put into the message where the caret is.

use gpui_kit::{Context, Window};

use crate::Composer;

/// What to write after `before`, the character the caret stands behind.
fn placed(before: Option<char>, words: &str, quote: bool) -> String {
    // A drag often takes the space beside a word. The first of several lines
    // keeps its own: code is indented with it.
    let words = words.trim_start_matches(['\r', '\n']).trim_end();
    let words = if words.contains('\n') { words } else { words.trim_start() };
    if !quote {
        let gap = if before.is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
        return format!("{gap}{words}");
    }
    // A quote has lines of its own, and what is typed next stands under it.
    let gap = if before.is_some_and(|c| c != '\n') { "\n" } else { "" };
    let lines: Vec<String> =
        words.lines().map(|line| format!("> {line}").trim_end().to_string()).collect();
    format!("{gap}{}\n\n", lines.join("\n"))
}

impl Composer {
    /// Add words of the chat, as they are or as a quote, and take the keyboard.
    pub fn add_chat_words(
        &mut self,
        words: &str,
        quote: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if words.trim().is_empty() {
            return;
        }
        // The draft of the chat on screen first: the caret is read from it.
        self.follow_draft(window, cx);
        let before = {
            let state = self.input.read(cx);
            let value = state.value();
            value[..state.cursor()].chars().next_back()
        };
        self.type_in(&placed(before, words, quote), window, cx);
        self.focus(window, cx);
    }
}

#[cfg(test)]
mod tests {
    // Not `*`: GPUI's own `test` attribute would take the plain one's place.
    use super::placed;

    #[test]
    fn words_keep_clear_of_what_is_there_and_a_quote_has_its_own_lines() {
        assert_eq!(placed(None, "\nas is\n", false), "as is");
        assert_eq!(placed(None, " as is ", false), "as is", "the spaces beside a drag");
        assert_eq!(placed(None, "    if x {\n    }\n", false), "    if x {\n    }");
        assert_eq!(placed(Some('e'), "as is", false), " as is");
        assert_eq!(placed(Some(' '), "as is", false), "as is");
        assert_eq!(placed(None, "one\r\n\r\ntwo\n", true), "> one\n>\n> two\n\n");
        assert_eq!(placed(Some('e'), "one", true), "\n> one\n\n");
        assert_eq!(placed(Some('\n'), "one", true), "> one\n\n");
    }
}
