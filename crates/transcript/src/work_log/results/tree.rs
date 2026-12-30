//! `workspace_tree` (today's `WorkspaceTreeView.tsx`): the folders and files,
//! indented, each with what explains it. Everything that came back is listed;
//! the step's own box scrolls.

use aurora_theme as theme;
use gpui_kit::*;
use serde_json::Value;

use super::{json, string, Draw, Shown, MAX_LINES};
use crate::work_log::file_mark::file_mark;
use crate::work_log::model::Call;

/// One row of the listing.
#[derive(Debug, PartialEq)]
struct Entry {
    depth: usize,
    name: String,
    folder: bool,
    /// "812 L", "not expanded", "+40 more".
    note: String,
}

fn walk(nodes: &[Value], depth: usize, out: &mut Vec<Entry>) {
    for node in nodes {
        let Some(name) = string(node, "name") else {
            continue;
        };
        let flag = |key: &str| node.get(key).and_then(Value::as_bool) == Some(true);
        let folder = string(node, "type") == Some("directory");
        // A folder that was not fully listed says so: no children must not
        // read as nothing there.
        let note = if flag("artifact") {
            "artifacts".into()
        } else if flag("hidden") {
            "not expanded".into()
        } else if flag("depthLimited") {
            "deeper\u{2026}".into()
        } else if let Some(left) = node.get("elided").and_then(Value::as_u64).filter(|n| *n > 0) {
            format!("+{left} more")
        } else {
            match node.get("lineCount").and_then(Value::as_u64) {
                Some(lines) if !folder => format!("{lines} L"),
                _ => String::new(),
            }
        };
        out.push(Entry {
            depth,
            name: name.to_string(),
            folder,
            note,
        });
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            walk(children, depth + 1, out);
        }
    }
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let result = json(call.result.as_deref())?;
    let mut entries = Vec::new();
    walk(result.get("tree")?.as_array()?, 0, &mut entries);
    if entries.is_empty() {
        return None;
    }
    let t = theme::get(draw.cx);
    let (color, space) = (t.color, t.space);
    let mut body = draw.block();
    for (number, entry) in entries.iter().take(MAX_LINES).enumerate() {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(space.s1h)
                .pl(space.s3 * entry.depth as f32)
                .child(file_mark(&entry.name, entry.folder.then_some(true)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(if entry.folder {
                            color.text
                        } else {
                            color.text_muted
                        })
                        .child(draw.text(format_args!("node-{number}"), entry.name.clone())),
                )
                .child(div().flex_none().child(draw.note(entry.note.clone()))),
        );
    }
    if entries.len() > MAX_LINES {
        body = body.child(draw.note(format!("{} more not drawn", entries.len() - MAX_LINES)));
    }
    if let Some(note) = string(&result, "note") {
        body = body.child(draw.note(note.to_string()));
    }
    Some(Shown {
        head: None,
        body: body.into_any_element(),
    })
}

#[cfg(test)]
mod tests {
    use super::walk;

    #[test]
    fn a_folder_left_unlisted_says_so() {
        let tree = serde_json::json!([{"name": "src", "type": "directory", "children": [
            {"name": "main.rs", "type": "file", "lineCount": 812},
            {"name": "target", "type": "directory", "artifact": true},
            {"name": "big", "type": "directory", "elided": 40}
        ]}]);
        let mut entries = Vec::new();
        walk(tree.as_array().expect("a list"), 0, &mut entries);
        let said: Vec<(usize, &str, &str)> = entries
            .iter()
            .map(|e| (e.depth, e.name.as_str(), e.note.as_str()))
            .collect();
        assert_eq!(
            said,
            [(0, "src", ""), (1, "main.rs", "812 L"), (1, "target", "artifacts"), (1, "big", "+40 more")]
        );
    }
}
