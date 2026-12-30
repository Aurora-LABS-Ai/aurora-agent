//! What a bare `@` in the message box lists first: the side panel's file tabs
//! and the files the open chat's calls read or changed
//! (`composer/mention-groups.ts`). The box is told when either changes; it
//! keeps only those that are still files of the project.

use aurora_chat_model::Item;
use gpui_kit::Context;
use serde_json::Value;

use crate::shell::Shell;

/// Argument fields a tool call names a file in.
const PATH_FIELDS: [&str; 6] = ["path", "file_path", "paths", "target", "source", "destination"];

/// The paths one call names. Arguments are the model's to shape: anything else
/// is skipped, and so is a call still being written.
fn named(args: &str) -> Vec<String> {
    let Ok(Value::Object(args)) = serde_json::from_str::<Value>(args) else {
        return Vec::new();
    };
    PATH_FIELDS
        .iter()
        .filter_map(|field| args.get(*field))
        .flat_map(|value| match value {
            Value::Array(many) => many.iter().collect(),
            one => vec![one],
        })
        .filter_map(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// Every path the chat's calls name, newest call first.
pub fn touched<'a>(items: impl DoubleEndedIterator<Item = &'a Item>) -> Vec<String> {
    items
        .rev()
        .filter_map(|item| match item {
            Item::Tool { call, .. } => Some(named(&call.args)),
            _ => None,
        })
        .flatten()
        .collect()
}

impl Shell {
    /// The open chat's calls changed: tell the box.
    pub fn tell_chat_files(&mut self, cx: &mut Context<Self>) {
        let paths = self.chat_files.clone();
        // A reply that names one of them by its last part opens it too.
        if let Some(chat) = &self.selected {
            aurora_transcript::set_chat_files(cx, chat, paths.clone());
        }
        self.composer
            .update(cx, |composer, _| composer.set_chat_files(paths));
    }

    /// A call of the open chat arrived or finished.
    pub fn touch(&mut self, item: &Item, cx: &mut Context<Self>) {
        let mut paths = touched(std::iter::once(item));
        if paths.is_empty() {
            return;
        }
        paths.extend(
            std::mem::take(&mut self.chat_files)
                .into_iter()
                .filter(|old| !paths.contains(old))
                .collect::<Vec<_>>(),
        );
        self.chat_files = paths;
        self.tell_chat_files(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn call(args: &str) -> Item {
        Item::Tool {
            id: args.into(),
            name: "Read".into(),
            summary: String::new(),
            status: aurora_chat_model::ToolStatus::Done,
            call: Arc::new(aurora_chat_model::ToolCall {
                args: args.into(),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn the_newest_calls_files_come_first_and_half_written_calls_are_skipped() {
        let items = [
            call(r#"{"path":"a.ts"}"#),
            call(r#"{"paths":["b.ts","c.ts"],"limit":3}"#),
            call(r#"{"path":"d.ts""#),
            call(r#"{"command":"ls"}"#),
        ];
        assert_eq!(touched(items.iter()), ["b.ts", "c.ts", "a.ts"]);
    }
}
