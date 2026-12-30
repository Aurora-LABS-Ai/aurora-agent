//! An edit or a written file: the changed lines of each file.

use aurora_theme as theme;
use gpui_kit::*;
use serde_json::Value;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::diff::{DiffView, FileDiff};
use super::{json, string, Draw, Shown, MAX_LINES};
use crate::work_log::header::argument;
use crate::work_log::model::Call;

/// The files a call changes: from the whole before and after when the result
/// has them, else from what the call was given.
fn files(call: &Call) -> Vec<FileDiff> {
    let file = |path: &str, old: &str, new: &str| FileDiff::new(path, old, new);
    let args = json(Some(&call.args));
    if let Some(result) = json(call.result.as_deref()) {
        let whole = |entry: &Value| {
            Some(file(
                string(entry, "path").unwrap_or_default(),
                entry.get("oldContent")?.as_str()?,
                entry.get("newContent")?.as_str()?,
            ))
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
    let Some(args) = args else {
        return Vec::new();
    };
    let top = string(&args, "path").unwrap_or_default();
    let edits = args
        .get("edits")
        .or_else(|| args.get("replacements"))
        .and_then(Value::as_array);
    let pair = |edit: &Value| {
        let old = edit
            .get("old_string")
            .or_else(|| edit.get("oldString"))?
            .as_str()?;
        let new = edit
            .get("new_string")
            .or_else(|| edit.get("newString"))?
            .as_str()?;
        let path = string(edit, "path").unwrap_or(top);
        Some(file(path, old, new))
    };
    match edits {
        Some(edits) => edits.iter().filter_map(pair).collect(),
        None => match args.get("content").and_then(Value::as_str) {
            Some(content) => vec![file(top, "", content)],
            None => pair(&args).into_iter().collect(),
        },
    }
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
    let files = made(call);
    if files.is_empty() {
        return None;
    }
    let space = theme::get(draw.cx).space;
    let mut body = draw.block().gap(space.s2);
    let mut left = MAX_LINES;
    for (number, file) in files.iter().enumerate() {
        let shown = file.rows.len().min(left);
        let view = DiffView::new(format!("{}-{number}", draw.id), file.clone()).limit(left);
        left -= shown;
        body = body.child(view);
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
