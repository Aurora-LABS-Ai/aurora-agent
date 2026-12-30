//! Where typing help stays out, as plain rules on the text before the caret:
//! code, paths, addresses, `@` and `/` words, and other languages.

/// A letter of an English word, or the apostrophe inside one (the engine's
/// `is_word_char`).
pub(crate) fn word_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\''
}

/// The word being typed (ending at the end of `text`) and the word before it.
pub(crate) fn split_tail(text: &str) -> (&str, &str) {
    let start = text.len() - text.chars().rev().take_while(|c| word_char(*c)).count();
    let current = &text[start..];
    let rest = text[..start].trim_end_matches(|c| !word_char(c));
    let previous = rest.len() - rest.chars().rev().take_while(|c| word_char(*c)).count();
    (current, &rest[previous..])
}

/// Whether help may look at the end of `text` (everything before the caret,
/// without the boundary just typed).
pub(crate) fn may_help(text: &str) -> bool {
    // Inside a fenced block or an inline `code` span.
    if text.matches("```").count() % 2 == 1 {
        return false;
    }
    let line = text.rsplit('\n').next().unwrap_or_default();
    if line.matches('`').count() % 2 == 1 {
        return false;
    }
    // A command line of the box's own.
    if line.starts_with('/') {
        return false;
    }
    // Another language: a letter English does not write, anywhere on the line.
    if line.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return false;
    }
    // The last word written, also once a space follows it; the punctuation
    // that ends a sentence is not part of it.
    let token = line.split_whitespace().next_back().unwrap_or_default();
    let token = token.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let code_like = token.contains(['/', '\\', '@', '#', ':', '_', '.', '=', '<', '>', '(', ')'])
        || token.chars().any(|c| c.is_ascii_digit())
        || token.starts_with('-')
        // camelCase and PascalCase names.
        || token.chars().skip(1).any(char::is_uppercase) && token.chars().any(char::is_lowercase);
    !code_like
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_typed_and_the_one_before_it() {
        assert_eq!(split_tail("I don't kn"), ("kn", "don't"));
        assert_eq!(split_tail("the "), ("", "the"));
        assert_eq!(split_tail(""), ("", ""));
        assert_eq!(split_tail("one, two"), ("two", "one"));
    }

    #[test]
    fn code_paths_commands_and_other_languages_are_left_alone() {
        for left in [
            "see src/main", r"open C:\dev", "mail a@exmple", "run /compact", "call getValue",
            "set my_var", "file.tx", "use `teh", "```\nteh", "আমি teh", "café teh", "v2teh", "--flg",
            "https://exmple", "see src/main ", "read a.txt, ",
        ] {
            assert!(!may_help(left), "{left}");
        }
        for helped in ["teh", "I wnat", "`done` and teh", "```\ncode\n```\nteh", "Hello wrold", "THE teh", "Hello. ", "well, "] {
            assert!(may_help(helped), "{helped}");
        }
    }
}
