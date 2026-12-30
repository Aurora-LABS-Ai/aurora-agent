//! A search: matches by file (`grep`), or the files found (`glob`).

use aurora_theme as theme;
use gpui_kit::*;
use serde_json::Value;

use super::{json, string, Draw, Shown, MAX_LINES};
use crate::work_log::file_mark::{file_line, file_mark};
use crate::work_log::model::Call;

struct Match {
    file: String,
    line: u64,
    content: String,
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let result = json(call.result.as_deref())?;
    let matches: Vec<Match> = result
        .get("matches")
        .and_then(Value::as_array)
        .map(|matches| {
            matches
                .iter()
                .map(|m| Match {
                    file: string(m, "file").unwrap_or_default().to_string(),
                    line: m.get("lineNumber").and_then(Value::as_u64).unwrap_or(0),
                    content: string(m, "content").unwrap_or_default().trim_end().to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let files: Vec<String> = result
        .get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|f| f.as_str().or_else(|| string(f, "file")))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if matches.is_empty() && files.is_empty() && result.get("matches").is_none() {
        result.get("files")?;
    }

    let t = theme::get(draw.cx);
    let (color, space) = (t.color, t.space);
    let mut body = draw.block();
    let total = matches.len().max(files.len());
    if total == 0 {
        body = body.child(draw.note("Nothing matched"));
    }
    let mut last = "";
    for (number, found) in matches.iter().take(MAX_LINES).enumerate() {
        if found.file != last {
            last = &found.file;
            body = body.child(
                file_line(&found.file, draw.cx)
                    .pt(space.s1)
                    .text_color(color.text),
            );
        }
        body = body.child(
            div()
                .flex()
                .gap(space.s2)
                .child(
                    div()
                        .flex_none()
                        .w(space.s6 + space.s2)
                        .flex()
                        .justify_end()
                        .text_color(color.text_subtle)
                        .child(found.line.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(draw.text(number, found.content.clone())),
                ),
        );
    }
    if matches.is_empty() && !files.is_empty() {
        for (number, file) in files.iter().take(MAX_LINES).enumerate() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space.s1h)
                    .child(file_mark(file, None))
                    .child(
                        div()
                            .min_w_0()
                            .child(draw.text(format_args!("file-{number}"), file.clone())),
                    ),
            );
        }
    }
    let truncated = result
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if total > MAX_LINES || truncated {
        body = body.child(draw.note("More results were left out"));
    }
    Some(Shown {
        head: None,
        body: body.into_any_element(),
    })
}
