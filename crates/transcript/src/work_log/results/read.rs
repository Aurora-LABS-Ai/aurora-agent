//! A read: each file's path, how much of it, and its lines.

use aurora_theme as theme;
use gpui_kit::*;
use serde_json::Value;

use super::{head_of, json, string, Draw, Shown};
use crate::work_log::file_mark::file_line;
use crate::work_log::model::Call;

struct File {
    path: String,
    content: String,
    lines: Option<u64>,
    error: Option<String>,
}

fn files(call: &Call) -> Vec<File> {
    let Some(result) = json(call.result.as_deref()) else {
        return Vec::new();
    };
    let entry = |value: &Value| File {
        path: string(value, "path").unwrap_or_default().to_string(),
        content: string(value, "content").unwrap_or_default().to_string(),
        // One file alone says only how long all of it is: what was read is counted.
        lines: value.get("lines").and_then(Value::as_u64).or_else(|| {
            string(value, "content").map(|text| text.lines().count() as u64)
        }),
        error: string(value, "error").map(str::to_string),
    };
    match result.get("files").and_then(Value::as_array) {
        Some(files) => files.iter().map(entry).collect(),
        None if result.get("content").is_some() => vec![entry(&result)],
        None => Vec::new(),
    }
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let files = files(call);
    if files.is_empty() {
        return None;
    }
    let t = theme::get(draw.cx);
    let (color, space) = (t.color, t.space);
    let mut body = draw.block().gap(space.s2);
    for (number, file) in files.iter().enumerate() {
        let (shown, left) = head_of(&file.content);
        let mut block = div().w_full().flex().flex_col().child(
            div()
                .flex()
                .gap(space.s2)
                .child(
                    file_line(&file.path, draw.cx)
                        .flex_1()
                        .text_color(color.text),
                )
                .child(
                    draw.note(
                        file.lines
                            .map(|n| format!("{n} {}", if n == 1 { "line" } else { "lines" }))
                            .unwrap_or_default(),
                    ),
                ),
        );
        if let Some(error) = &file.error {
            block = block.child(
                div()
                    .text_color(color.removed)
                    .child(draw.text(format_args!("error-{number}"), error.clone())),
            );
        }
        if !shown.is_empty() {
            block = block.child(draw.text(number, shown.to_string()));
        }
        if left > 0 {
            block = block.child(draw.note(format!("{left} more lines")));
        }
        body = body.child(block);
    }
    Some(Shown {
        head: None,
        body: body.into_any_element(),
    })
}
