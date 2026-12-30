//! Words taken from a terminal: a pill where the caret was, written out in
//! full as a fenced block when the message is sent.

use std::collections::BTreeMap;

use gpui_kit::component::input::{InlineToken, InlineTokenError, InputContent};
use gpui_kit::{Context, Window};
use serde_json::{json, Map, Value};

use crate::Composer;

const PREFIX: &str = "term:";
const MARKER: &str = "@terminal-text:";
/// The most characters one pill carries. A terminal's end says the most, so
/// the start is what is left out.
const MOST: usize = 20_000;
/// Lines shown in the pill's tooltip.
const PEEK: usize = 8;

/// What each pill stands for, by its number. Kept after a send, for undo and
/// for a send that fails.
#[derive(Default)]
pub(crate) struct TerminalText {
    taken: BTreeMap<u64, Taken>,
    next: u64,
}

struct Taken {
    title: String,
    text: String,
    cut: bool,
}

impl Taken {
    fn new(title: &str, text: &str) -> Self {
        let text = text.trim_end().trim_start_matches(['\n', '\r']).replace("\r\n", "\n");
        let extra = text.chars().count().saturating_sub(MOST);
        let kept: String = text.chars().skip(extra).collect();
        let title: String = title.chars().filter(|c| !c.is_control()).collect();
        Self {
            title: if title.trim().is_empty() { "Terminal".into() } else { title },
            text: kept,
            cut: extra > 0,
        }
    }

    fn label(&self) -> String {
        let lines = self.text.lines().count();
        let mut title: String = self.title.chars().take(24).collect();
        if title.len() < self.title.len() {
            title = format!("{}…", title.trim_end());
        }
        let unit = if lines == 1 { "line" } else { "lines" };
        format!("{title} · {lines} {unit}")
    }

    fn tooltip(&self) -> String {
        let lines: Vec<&str> = self.text.lines().collect();
        let from = lines.len().saturating_sub(PEEK);
        let mut shown: Vec<String> = lines[from..]
            .iter()
            .map(|line| line.chars().take(80).collect())
            .collect();
        if from > 0 {
            shown.insert(0, format!("… {from} more lines above"));
        }
        shown.join("\n")
    }

    /// The words the model reads.
    fn block(&self) -> String {
        // A fence longer than any in the words cannot be closed by them.
        let longest = self
            .text
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(longest.max(2) + 1);
        let cut = if self.cut { " (earlier lines left out)" } else { "" };
        format!("\nFrom the terminal \"{}\"{cut}:\n{fence}text\n{}\n{fence}\n", self.title, self.text)
    }
}

impl Composer {
    /// Put words from a terminal into the message as a pill. Not in Aurora
    /// Chat, which has no terminal. Says whether a pill was added.
    pub fn add_terminal_text(&mut self, title: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.chat_surface || text.trim().is_empty() {
            return false;
        }
        self.follow_draft(window, cx);
        let number = self.terminal_text.next + 1;
        let taken = Taken::new(title, text);
        let token = InlineToken::new(format!("{PREFIX}{number}"), format!("{MARKER}{number}"))
            .with_label(taken.label());
        let space = {
            let state = self.input.read(cx);
            let value = state.value();
            value[..state.cursor()].chars().next_back().is_some_and(|c| !c.is_whitespace())
        };
        let added = self.input.update(cx, |input, cx| {
            if space {
                input.insert(" ", window, cx);
            }
            input.replace_with_token(token, window, cx)?;
            input.insert(" ", window, cx);
            Ok::<_, InlineTokenError>(())
        });
        match added {
            Ok(()) => {
                self.terminal_text.next = number;
                self.terminal_text.taken.insert(number, taken);
                self.focus(window, cx);
                cx.notify();
                true
            }
            Err(error) => {
                self.warn(&format!("Those terminal lines cannot be added: {error:?}"), cx);
                false
            }
        }
    }

    /// `words` with every terminal pill written out in full.
    pub(crate) fn with_terminal_text(&self, mut words: String) -> String {
        // Highest first, so that 1 never matches the start of 12.
        for (number, taken) in self.terminal_text.taken.iter().rev() {
            words = words.replace(&format!("{MARKER}{number}"), &taken.block());
        }
        words
    }

    /// What the pills named in the saved `words` stand for, to be written
    /// beside them.
    pub(crate) fn terminal_kept(&self, words: &BTreeMap<String, String>) -> Map<String, Value> {
        self.terminal_text
            .taken
            .iter()
            .filter(|(number, _)| {
                let marker = format!("{MARKER}{number}");
                // `1` is not named by `@terminal-text:12`.
                words.values().any(|words| {
                    words.match_indices(&marker).any(|(at, _)| {
                        !words[at + marker.len()..].starts_with(|c: char| c.is_ascii_digit())
                    })
                })
            })
            .map(|(number, taken)| {
                let kept = json!({ "title": taken.title, "text": taken.text, "cut": taken.cut });
                (number.to_string(), kept)
            })
            .collect()
    }

    /// Bring back what was kept, before the saved words are made into drafts.
    pub(crate) fn terminal_restore(&mut self, kept: &Map<String, Value>) {
        for (number, saved) in kept {
            let (Ok(number), Some(title), Some(text)) =
                (number.parse::<u64>(), saved["title"].as_str(), saved["text"].as_str())
            else {
                continue;
            };
            let taken = Taken { title: title.into(), text: text.into(), cut: saved["cut"] == true };
            self.terminal_text.next = self.terminal_text.next.max(number);
            self.terminal_text.taken.insert(number, taken);
        }
    }

    /// `words` from a saved draft, their terminal markers pills again.
    pub(crate) fn with_terminal_pills(&self, words: String) -> InputContent {
        let mut content = InputContent::new(words.clone());
        // Highest first, so that 1 never matches the start of 12.
        for (number, taken) in self.terminal_text.taken.iter().rev() {
            let marker = format!("{MARKER}{number}");
            for (at, _) in words.match_indices(&marker) {
                if words[at + marker.len()..].starts_with(|c: char| c.is_ascii_digit()) {
                    continue;
                }
                let token = InlineToken::new(format!("{PREFIX}{number}"), marker.clone())
                    .with_label(taken.label());
                match content.clone().with_token(at..at + marker.len(), token) {
                    Ok(with) => content = with,
                    // It stays as its words, which are still written out when sent.
                    Err(error) => eprintln!("a terminal pill was not put back: {error}"),
                }
            }
        }
        content
    }

    /// The tooltip of the pill with this id, when it is a terminal's.
    pub(crate) fn terminal_tooltip(&self, id: &str) -> Option<String> {
        let number = id.strip_prefix(PREFIX)?.parse().ok()?;
        self.terminal_text.taken.get(&number).map(Taken::tooltip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_cannot_be_closed_by_its_own_words_and_a_flood_is_cut_at_the_start() {
        let taken = Taken::new("pwsh", "a\r\n```\r\nb\n\n");
        assert_eq!(taken.block(), "\nFrom the terminal \"pwsh\":\n````text\na\n```\nb\n````\n");
        assert_eq!(taken.label(), "pwsh · 3 lines");
        let long = format!("start\n{}\nlast line", "x".repeat(MOST));
        let taken = Taken::new("  ", &long);
        assert!(taken.cut && taken.text.ends_with("last line") && !taken.text.contains("start"));
        assert_eq!(taken.text.chars().count(), MOST);
        assert!(taken.block().contains("\"Terminal\" (earlier lines left out)"));
    }
}
