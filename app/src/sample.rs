//! Made-up chats for `--sample`. Never shown otherwise.

use aurora_chat_model::{ChatSummary, Item, Project, ToolStatus, Transcript};

pub fn project() -> Project {
    Project {
        root: "C:\\sample\\lantern-notes".into(),
        name: "lantern-notes".into(),
    }
}

pub fn chats() -> Vec<ChatSummary> {
    [
        ("s1", "Sample: search box loses focus"),
        ("s2", "Sample: export notes as Markdown"),
        ("s3", "Sample: a very long chat title that has to be cut with an ellipsis"),
    ]
    .into_iter()
    .map(|(id, title)| ChatSummary {
        id: id.into(),
        title: title.into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    })
    .collect()
}

pub fn said(id: &str, text: &str) -> Item {
    Item::User {
        id: id.into(),
        text: text.into(),
        started_at: None,
        ended_at: None,
        pictures: Vec::new(),
    }
}

pub fn transcript(chat_id: &str, title: &str) -> Transcript {
    Transcript {
        chat_id: chat_id.into(),
        title: title.into(),
        items: vec![
            said("u1", "The search box loses focus after one letter. Why?"),
            Item::Tool {
                id: "t1".into(),
                name: "Read".into(),
                summary: "SearchBox.tsx".into(),
                status: ToolStatus::Done,
                call: Default::default(),
            },
            Item::Assistant {
                id: "a1".into(),
                markdown: "The box is rebuilt on every keystroke, so the cursor is lost.".into(),
            },
        ],
    }
}
