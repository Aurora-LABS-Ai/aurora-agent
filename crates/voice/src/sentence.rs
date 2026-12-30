//! The open dictated sentence: kept whole, and put into the message box
//! without touching what the user wrote (`open-sentence.ts`, `replaceWords`).

/// Words compared when finding where the new text starts in the old.
const ANCHOR_WORDS: usize = 3;
/// Below this many words the engine's 30 second window cannot have slid yet,
/// so a changed first word is the model correcting itself.
const MIN_WORDS_BEFORE_SLIDE: usize = 50;

fn normalize(word: &str) -> String {
    word.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// A sentence longer than the engine re-reads comes back without its start:
/// keep the start that was shown.
pub fn merge_open_sentence(previous: &str, next: &str) -> String {
    let previous: Vec<&str> = previous.split_whitespace().collect();
    let words: Vec<&str> = next.split_whitespace().collect();
    let next = next.trim().to_string();
    if previous.len() < MIN_WORDS_BEFORE_SLIDE
        || words.len() < ANCHOR_WORDS
        || normalize(previous[0]) == normalize(words[0])
    {
        return next;
    }
    let anchor: Vec<String> = words[..ANCHOR_WORDS].iter().map(|w| normalize(w)).collect();
    if anchor.iter().any(String::is_empty) {
        return next;
    }
    for at in 1..=previous.len() - ANCHOR_WORDS {
        if anchor.iter().enumerate().all(|(i, word)| *word == normalize(previous[at + i])) {
            let mut whole = previous[..at].to_vec();
            whole.extend(&words);
            return whole.join(" ");
        }
    }
    next
}

/// How to turn the open sentence in the box into its newer reading.
#[derive(Debug, PartialEq)]
pub struct Replace {
    /// Bytes to take away before the caret.
    pub remove: usize,
    /// What to type there.
    pub insert: String,
    /// What the box holds for the sentence afterwards, leading space included.
    pub shown: String,
}

/// `before` is the text up to the caret, `previous` what the box was last told
/// it holds for this sentence (empty for a new one). Only the changed tail is
/// retyped. If the text before the caret is no longer `previous` (the user
/// typed or clicked elsewhere), nothing is removed.
pub fn replace(before: &str, previous: &str, next: &str) -> Replace {
    let previous = if before.ends_with(previous) { previous } else { "" };
    let lead: String = if !previous.is_empty() {
        previous.chars().take_while(|c| c.is_whitespace()).collect()
    } else if before.is_empty() || before.ends_with(char::is_whitespace) {
        String::new()
    } else {
        " ".to_string()
    };
    let target = if next.is_empty() { String::new() } else { lead + next };
    let common: usize = previous
        .chars()
        .zip(target.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    Replace {
        remove: previous.len() - common,
        insert: target[common..].to_string(),
        shown: target,
    }
}

/// A finished piece placed after what is there, with a space when needed.
pub fn spaced(before: &str, text: &str) -> String {
    if before.is_empty() || before.ends_with(char::is_whitespace) {
        text.to_string()
    } else {
        format!(" {text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_changed_tail_is_retyped() {
        let got = replace("Note: settings for the", " settings for the", "settings file and");
        assert_eq!(got.shown, " settings file and");
        assert_eq!((got.remove, got.insert.as_str()), ("or the".len(), "ile and"));
    }

    #[test]
    fn a_new_sentence_gets_a_space_and_typed_text_is_never_removed() {
        assert_eq!(replace("Hello", "", "there").insert, " there");
        assert_eq!(replace("", "", "there").insert, "there");
        // The user typed over the end: the reading starts again at the caret.
        let got = replace("open the door!", " the door", "the doors");
        assert_eq!((got.remove, got.insert.as_str()), (0, " the doors"));
    }

    #[test]
    fn letters_of_more_than_one_byte_are_not_split() {
        let got = replace("café au", "café au", "café à côté");
        assert_eq!(got.remove, "au".len());
        assert_eq!(got.insert, "à côté");
    }

    #[test]
    fn a_long_sentence_keeps_its_beginning() {
        let previous: Vec<String> = (0..60).map(|i| format!("w{i}")).collect();
        let next = "w10 w11 w12 and more";
        let merged = merge_open_sentence(&previous.join(" "), next);
        assert!(merged.starts_with("w0 w1 "));
        assert!(merged.ends_with("w9 w10 w11 w12 and more"));
        // A short one is the model correcting itself.
        assert_eq!(merge_open_sentence("Ye Hey", "Hey now then"), "Hey now then");
    }
}
