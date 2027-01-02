//! A command: its line, how it ended, and what it printed, live while it runs.

use std::rc::Rc;

use aurora_theme as theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{arriving, json, string, tail, Draw, Shown};
use crate::ansi;
use crate::copy::Copy;
use crate::work_log::header::argument;
use crate::work_log::model::Call;

struct Command {
    command: String,
    output: String,
    /// "exit 1", "timed out", "running in the background".
    ending: Option<String>,
    failed: bool,
}

fn parse(call: &Call) -> Command {
    let result = json(call.result.as_deref());
    let field = |key| {
        result
            .as_ref()
            .and_then(|r| string(r, key))
            .map(str::to_string)
    };
    let command = field("command")
        .or_else(|| argument(&call.args, "command"))
        // As far as it has been written.
        .or_else(|| string(&arriving::so_far(&call.args)?, "command").map(str::to_string))
        .unwrap_or_default();
    // What it printed: the result's once there is one, the live stream before.
    let output = match &result {
        Some(r) => {
            let parts: Vec<&str> = ["stdout", "stderr", "output", "preview"]
                .iter()
                .filter_map(|key| string(r, key))
                .collect();
            parts.join("\n")
        }
        None => call
            .result
            .as_deref()
            .map_or_else(|| call.output.to_string(), str::to_string),
    };
    let flag = |key| {
        result
            .as_ref()
            .and_then(|r| r.get(key))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    };
    let exit = result
        .as_ref()
        .and_then(|r| r.get("exitCode"))
        .and_then(serde_json::Value::as_i64);
    let ending = if flag("detached") {
        Some("running in the background".to_string())
    } else if flag("timedOut") {
        Some("timed out".to_string())
    } else {
        exit.map(|code| format!("exit {code}"))
    };
    Command {
        command,
        output,
        ending,
        failed: call.failed || exit.is_some_and(|code| code != 0),
    }
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let data = parse(call);
    if data.command.is_empty() && data.output.is_empty() {
        return None;
    }
    let t = theme::get(draw.cx);
    let (color, space) = (t.color, t.space);
    let line = t.roles.get(theme::Role::Quiet).size * theme::LINE_BODY;
    let copied = data.command.clone();
    // As tall as one line of the command, so it stands beside the first and the
    // head grows no taller for it.
    let copy = (!copied.is_empty()).then(|| {
        div().flex_none().h(line).flex().items_center().child(Copy {
            key: format!("copy-command:{}", draw.id).into(),
            name: "Copy command",
            words: Rc::new(move || copied.clone()),
        })
    });

    let head = draw
        .block()
        .flex_row()
        .items_start()
        .gap(space.s2)
        .text_color(color.text)
        .child(div().flex_none().text_color(color.text_subtle).child("$"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(draw.text("command", data.command.clone())),
        )
        .when_some(data.ending, |this, ending| {
            this.child(
                div()
                    .flex_none()
                    .text_color(if data.failed {
                        color.removed
                    } else {
                        color.text_subtle
                    })
                    .child(ending),
            )
        })
        .children(copy);

    let (shown, left) = tail(&data.output);
    let (text, styled) = ansi::parse(shown);
    let highlights = ansi::highlights(styled, draw.cx);
    // Long lines stop short of the copy button in the corner.
    let mut body = draw.block().pr(t.control.sm.height);
    if left > 0 {
        body = body.child(draw.note(format!("{left} earlier lines hidden")));
    }
    if !text.is_empty() {
        let selectable = gpui_kit::base::SelectableText::new(
            SharedString::from(format!("result-{}-output", draw.id)),
            SharedString::from(text),
        )
        .highlights(highlights)
        .selection_color(color.selection);
        body = body.child(selectable);
    } else if call.running {
        body = body.child(draw.note("No output yet"));
    }
    Some(Shown {
        head: Some(head.into_any_element()),
        body: body.into_any_element(),
    })
}

/// Copies all the result holds, not only the lines drawn, without the colour
/// codes. `None` when nothing was printed.
pub(super) fn copy_output(call: &Call) -> Option<Copy> {
    let output = parse(call).output;
    (!output.trim().is_empty()).then(|| Copy {
        key: format!("copy-output:{}", call.id).into(),
        name: "Copy output",
        words: Rc::new(move || ansi::parse(&output).0),
    })
}

#[cfg(test)]
mod tests {
    use super::{copy_output, parse, Call};

    #[test]
    fn the_output_is_copied_whole_and_without_colour_codes() {
        let lines: String = (1..=700).map(|n| format!("line {n}\\n")).collect();
        let call = Call {
            result: Some(format!(r#"{{"command":"x","stdout":"\u001b[32mok\u001b[0m\n{lines}","exitCode":0}}"#).into()),
            ..Call::default()
        };
        let words = (copy_output(&call).expect("a button").words)();
        assert!(words.starts_with("ok\nline 1\n") && words.contains("line 700"), "{}", words.len());
        let silent = Call { result: Some(r#"{"command":"x","stdout":"","exitCode":0}"#.into()), ..Call::default() };
        assert!(copy_output(&silent).is_none());
    }

    #[test]
    fn the_result_gives_the_output_and_how_it_ended() {
        let call = Call {
            result: Some(r#"{"command":"cargo test","stdout":"ok","stderr":"warn","exitCode":101}"#.into()),
            ..Call::default()
        };
        let c = parse(&call);
        assert_eq!((c.command.as_str(), c.output.as_str()), ("cargo test", "ok\nwarn"));
        assert_eq!(c.ending.as_deref(), Some("exit 101"));
        assert!(c.failed);
        // While it runs: the arguments and the live output.
        let call = Call {
            args: r#"{"command":"pnpm dev"}"#.into(),
            output: "ready".into(),
            running: true,
            ..Call::default()
        };
        let c = parse(&call);
        assert_eq!((c.command.as_str(), c.output.as_str()), ("pnpm dev", "ready"));
        assert!(c.ending.is_none() && !c.failed);
    }
}
