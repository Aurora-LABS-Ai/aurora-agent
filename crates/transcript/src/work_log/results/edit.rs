//! An edit or a written file: the changed lines of each file.

use aurora_theme as theme;
use gpui_kit::*;
use serde_json::Value;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::diff::{DiffView, FileDiff, Fit, Near};
use super::{arriving, json, string, Draw, Shown, MAX_LINES};
use crate::work_log::header::argument;
use crate::work_log::model::Call;

/// One change a call was given.
pub(super) struct Change<'a> {
    pub path: &'a str,
    pub old: &'a str,
    /// `None` while the call is still being written and has not come to it.
    pub new: Option<&'a str>,
}

impl Change<'_> {
    pub fn diff(&self) -> FileDiff {
        FileDiff::new(self.path, self.old, self.new.unwrap_or_default())
    }
}

/// What a call's arguments say it changes, in their order.
pub(super) fn changes(args: &Value) -> Vec<Change<'_>> {
    let top = string(args, "path").unwrap_or_default();
    let edits = args
        .get("edits")
        .or_else(|| args.get("replacements"))
        .and_then(Value::as_array);
    match edits {
        Some(edits) => edits.iter().filter_map(|edit| pair(edit, top)).collect(),
        None => match args.get("content").and_then(Value::as_str) {
            Some(content) => vec![Change { path: top, old: "", new: Some(content) }],
            None => pair(args, top).into_iter().collect(),
        },
    }
}

/// The old and the new text of one edit; `top` is the path of the whole call.
fn pair<'a>(edit: &'a Value, top: &'a str) -> Option<Change<'a>> {
    let text = |one: &str, other: &str| edit.get(one).or_else(|| edit.get(other))?.as_str();
    Some(Change {
        path: string(edit, "path").unwrap_or(top),
        old: text("old_string", "oldString")?,
        new: text("new_string", "newString"),
    })
}

/// The files a call changes: from the whole before and after when the result
/// has them, else from what the call was given.
fn files(call: &Call) -> Vec<FileDiff> {
    if let Some(result) = json(call.result.as_deref()) {
        let whole = |entry: &Value| {
            let change = Change {
                path: string(entry, "path").unwrap_or_default(),
                old: entry.get("oldContent")?.as_str()?,
                new: Some(entry.get("newContent")?.as_str()?),
            };
            Some(arriving::finished(&call.id, &change))
        };
        let listed: Vec<FileDiff> = result
            .get("files")
            .and_then(Value::as_array)
            .map(|files| files.iter().filter_map(whole).collect())
            .unwrap_or_default();
        if !listed.is_empty() {
            return listed;
        }
        if let Some(one) = whole(&result) {
            return vec![one];
        }
    }
    let Some(args) = json(Some(&call.args)) else {
        return Vec::new();
    };
    changes(&args)
        .iter()
        .filter(|change| change.new.is_some())
        .map(|change| arriving::finished(&call.id, change))
        .collect()
}

/// Worked out once per call: a diff and its colours are too much for every
/// frame. Keyed by what they were made from; emptied when it grows.
type Made = HashMap<(String, usize, usize), Rc<Vec<Rc<FileDiff>>>>;

thread_local! {
    static MADE: RefCell<Made> = RefCell::default();
}

fn made(call: &Call) -> Rc<Vec<Rc<FileDiff>>> {
    let key = (
        call.id.clone(),
        call.args.len(),
        call.result.as_ref().map_or(0, |result| result.len()),
    );
    MADE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 && !cache.contains_key(&key) {
            cache.clear();
        }
        cache
            .entry(key)
            .or_insert_with(|| {
                let found = files(call).into_iter().map(|mut file| {
                    if file.path.is_empty() {
                        file.path = argument(&call.args, "path").unwrap_or_default();
                    }
                    Rc::new(file)
                });
                Rc::new(found.collect())
            })
            .clone()
    })
}

pub(super) fn line_counts(call: &Call) -> (usize, usize) {
    made(call)
        .iter()
        .fold((0, 0), |(added, removed), file| (added + file.added, removed + file.removed))
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let coming = arriving::files(call);
    let writing = coming.is_some();
    let files = coming.unwrap_or_else(|| made(call));
    if files.is_empty() {
        // Never the raw request in the file's place.
        return (writing && call.running).then(|| Shown {
            head: None,
            body: draw.block().child(draw.note("No text yet")).into_any_element(),
        });
    }
    let t = theme::get(draw.cx);
    let gap = t.space.s2;
    let line = t.roles.get(theme::Role::Quiet).size * theme::LINE_BODY;
    let fit = Fit { width: draw.place.width, line, font: t.code_font.clone() };
    let (line, between) = (f32::from(line), f32::from(gap));
    let mut kept = draw.place.files.borrow_mut();
    kept.resize_with(files.len(), Default::default);
    let mut left = MAX_LINES;
    // Each file's lines, and how far down its first one stands.
    let mut parts = Vec::with_capacity(files.len());
    let mut down = 0.0;
    for (heights, file) in kept.iter_mut().zip(files.iter()) {
        heights.know(file, &fit);
        let part = heights.part(writing, left);
        left -= part.len().min(left);
        let top = down + line;
        down = top + heights.tall(part.clone()) + between;
        parts.push((part, top));
    }
    drop(kept);
    // What is seen, and as much again on both sides. The box may have stood
    // further down than what it holds now reaches.
    let Range { start, end } = draw.place.seen.clone();
    let room = f32::from(theme::BLOCK_MAX_HEIGHT);
    let start = start.min(down - (end - start)).max(0.0) - room;
    let end = end + room;
    let mut body = draw.block().gap(gap);
    for (number, (file, (part, top))) in files.iter().zip(parts).enumerate() {
        let near = Near {
            files: draw.place.files.clone(),
            number,
            sight: start - top..end - top,
        };
        let view = DiffView::new(format!("{}-{number}", draw.id), file.clone());
        body = body.child(view.part(part, near));
    }
    Some(Shown {
        head: None,
        body: body.into_any_element(),
    })
}

#[cfg(test)]
mod tests {
    use super::{files, Call};

    #[test]
    fn a_diff_comes_from_the_result_or_else_from_the_arguments() {
        let call = Call {
            args: r#"{"edits":[{"path":"a.rs","old_string":"one","new_string":"two"}]}"#.into(),
            ..Call::default()
        };
        let f = files(&call);
        assert_eq!((f[0].path.as_str(), f[0].added, f[0].removed), ("a.rs", 1, 1));
        let call = Call {
            args: r#"{"path":"new.rs","content":"a\nb\n"}"#.into(),
            ..Call::default()
        };
        assert_eq!(files(&call)[0].added, 2);
        let call = Call {
            result: Some(r#"{"path":"a.rs","oldContent":"x\n","newContent":"x\ny\n"}"#.into()),
            ..Call::default()
        };
        assert_eq!((files(&call)[0].added, files(&call)[0].removed), (1, 0));
    }
}
