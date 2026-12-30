//! A `generate_video` result (`VideoResultView.tsx`): where the clip stands,
//! its facts, the prompt, and the saved file. The window draws no video, so a
//! saved clip is shown in its folder; checking a queued one is not offered
//! (it calls the provider).

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::Value;

use super::{json, string, Draw, Shown};
use crate::work_log::model::Call;

fn status<'a>(path: Option<&str>, status: &'a str) -> &'a str {
    if path.is_some() {
        return "Ready";
    }
    match status {
        "submitting" => "Submission pending",
        "queued" => "Queued",
        "running" => "Generating",
        "succeeded" => "Ready to download",
        "failed" => "Generation failed",
        "cancelled" => "Cancelled",
        "unknown" => "Submission unconfirmed",
        other => other,
    }
}

/// "6s · 720p · model".
fn facts(video: &Value) -> String {
    let seconds = video.get("duration").and_then(Value::as_f64).map(|s| format!("{s}s"));
    [
        seconds,
        string(video, "resolution").map(str::to_string),
        string(video, "model").map(str::to_string),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("  \u{00b7}  ")
}

pub(super) fn show(call: &Call, draw: &Draw) -> Option<Shown> {
    let result = json(call.result.as_deref())?;
    let video = result.get("video")?;
    let state = string(video, "status")?;
    let path = string(video, "path");
    let t = theme::get(draw.cx);
    let (color, space) = (t.color, t.space);
    let quiet_size = t.roles.get(theme::Role::Quiet).size;
    let bad = matches!(state, "failed" | "cancelled");
    let folder = path.map(|path| {
        let path = std::path::PathBuf::from(path);
        let button = ui::button(
            SharedString::from(format!("video-folder:{}", draw.id)),
            "Show in folder",
            ui::ButtonKind::Secondary,
            draw.cx,
        )
        // Shows the file; never opens or runs it.
        .on_click(move |_, _, cx| cx.reveal_path(&path));
        div().flex().child(button)
    });
    let line = |words: String| div().text_size(quiet_size).child(words);
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(space.s2)
        .child(
            line(status(path, state).to_string()).text_color(if bad {
                color.removed
            } else {
                color.text
            }),
        )
        .child(line(facts(video)).text_color(color.text_subtle))
        .children(string(video, "prompt").map(|prompt| {
            line(prompt.to_string()).text_color(color.text_muted)
        }))
        .children(string(video, "error").map(|error| line(error.to_string()).text_color(color.removed)))
        .children(folder)
        .into_any_element();
    Some(Shown { head: None, body })
}

#[cfg(test)]
mod tests {
    use super::{facts, status};

    #[test]
    fn the_state_is_named_as_today() {
        assert_eq!(status(None, "queued"), "Queued");
        assert_eq!(status(Some("a.mp4"), "succeeded"), "Ready");
        assert_eq!(status(None, "unknown"), "Submission unconfirmed");
        let video = serde_json::json!({"duration":6,"resolution":"720p","model":"m"});
        assert_eq!(facts(&video), "6s  \u{00b7}  720p  \u{00b7}  m");
    }
}
