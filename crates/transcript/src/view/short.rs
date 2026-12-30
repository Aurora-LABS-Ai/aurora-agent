//! The chat's last reply on its own, for a window too small for the chat
//! (`mini`). Drawn as in the chat: the same text, links and code blocks.

use aurora_chat_model::Item;
use gpui_kit::*;

use super::TranscriptView;

/// What the chat's last turn came to.
#[derive(Clone, Debug, PartialEq)]
pub enum LastReply {
    /// The id of the item that holds the words, for [`TranscriptView::reply_alone`].
    Words(String),
    Failed(SharedString),
    /// It ended (or was stopped) with nothing written.
    Nothing,
    /// Nobody has said anything in this chat.
    NoTurn,
}

/// The first words of a reply as one plain line.
fn plain_line(markdown: &str) -> Option<String> {
    let mut fenced = false;
    markdown.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            return None;
        }
        // A table's row or a rule says nothing by itself.
        if fenced || line.starts_with('|') || line.chars().all(|c| "-*_=# ".contains(c)) {
            return None;
        }
        let line = line.trim_start_matches(['#', '>', ' ']);
        let line = ["- ", "* ", "+ "].iter().find_map(|mark| line.strip_prefix(mark)).unwrap_or(line);
        let line = line.replace("**", "").replace('`', "");
        (!line.trim().is_empty()).then(|| line.trim().to_string())
    })
}

impl TranscriptView {
    /// The last message of the person and what came after it.
    fn last_turn(&self) -> &[Item] {
        let items = &self.chat.items;
        let from = items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap_or(0);
        &items[from..]
    }

    pub fn last_reply(&self) -> LastReply {
        if let Some(error) = &self.chat.failure {
            return LastReply::Failed(error.clone().into());
        }
        if self.chat.items.is_empty() {
            return LastReply::NoTurn;
        }
        self.last_turn()
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Assistant { id, markdown } if !markdown.trim().is_empty() => {
                    Some(LastReply::Words(id.clone()))
                }
                _ => None,
            })
            .unwrap_or(LastReply::Nothing)
    }

    /// The person's message is shown and the engine does not have it yet.
    pub fn is_asking(&self) -> bool {
        self.chat.is_asking()
    }

    /// What the person last sent, empty when that was only pictures.
    pub fn last_asked(&self) -> Option<SharedString> {
        match self.last_turn().first() {
            Some(Item::User { text, .. }) => Some(text.clone().into()),
            _ => None,
        }
    }

    fn markdown_of(&self, id: &str) -> Option<&str> {
        self.chat.items.iter().rev().find_map(|item| match item {
            Item::Assistant { id: other, markdown } if other == id => Some(markdown.as_str()),
            _ => None,
        })
    }

    pub fn reply_line(&self, id: &str) -> Option<SharedString> {
        self.markdown_of(id).and_then(plain_line).map(SharedString::from)
    }

    /// The words of one reply, `width` wide and as tall as they are.
    pub fn reply_alone(
        &mut self,
        id: &str,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let text = self.markdown_of(id)?.to_string();
        Some(self.prose(id, &text, width, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::plain_line;

    #[test]
    fn a_reply_reads_as_one_plain_line() {
        let line = |text| plain_line(text);
        assert_eq!(line("## Done\n\nmore").as_deref(), Some("Done"));
        assert_eq!(line("\n- **It works** in `a.rs`").as_deref(), Some("It works in a.rs"));
        assert_eq!(line("```rust\nfn a() {}\n```\nThat is it.").as_deref(), Some("That is it."));
        assert_eq!(line("---\n| a | b |\n|---|---|\nBoth.").as_deref(), Some("Both."));
        assert_eq!(line("```\nonly code\n```"), None);
        assert_eq!(line("*"), None);
    }
}
