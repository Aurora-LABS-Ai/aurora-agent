//! A made document in the reply (`CanvasLaunchCard` in `ToolCallCard.tsx`): a
//! card with its title and what it is, never a step that opens. A click opens
//! it on the Canvas; a refused one says why on the card.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use crate::view::{TranscriptEvent, TranscriptView};
use crate::work_log::model::Call;
use crate::work_log::results;
use crate::work_log::header::argument;

/// What it is: what the model chose from the list of subjects, or else what
/// kind of thing was made (`KIND_LABELS` in `CanvasPanel.tsx`). "report" is
/// also what an unnamed subject falls to, so the kind says more than it does.
fn what_it_is(category: Option<String>, kind: Option<String>) -> &'static str {
    let lower = |name: Option<String>| name.unwrap_or_default().trim().to_ascii_lowercase();
    match lower(category).as_str() {
        "architecture" => "Architecture",
        "flow" => "Flow",
        "structure" => "Data structure",
        "api" => "API",
        "roadmap" => "Roadmap",
        "comparison" => "Comparison",
        "metrics" => "Metrics",
        "ui" => "Interface",
        _ => match lower(kind).as_str() {
            "html" => "Design",
            "svg" => "Graphic",
            "markdown" => "Document",
            "mermaid" => "Diagram",
            "react" => "Interactive",
            "image" => "Image",
            _ => "Report",
        },
    }
}

/// The most of a reason a closed card shows.
const REASON_CHARS: usize = 320;
const REASON_LINES: usize = 4;

/// Why it was refused, as a person would say it: without the runtime's words in
/// front.
fn plain(reason: &str) -> &str {
    ["[error]", "execution failed:", "present_artifact:"]
        .iter()
        .fold(reason.trim(), |left, prefix| {
            left.strip_prefix(prefix).map_or(left, str::trim_start)
        })
}

/// The start of a reason too long for the card, ending on a whole word;
/// `None` when it fits.
fn shortened(reason: &str) -> Option<&str> {
    let lines = reason
        .match_indices('\n')
        .nth(REASON_LINES - 1)
        .map(|(at, _)| at);
    let chars = reason.char_indices().nth(REASON_CHARS).map(|(at, _)| at);
    let end = match (lines, chars) {
        (None, None) => return None,
        (lines, chars) => lines.unwrap_or(reason.len()).min(chars.unwrap_or(reason.len())),
    };
    let head = &reason[..end];
    // Cut by the count, not on a space: back to the word before.
    let whole_word = reason[end..].starts_with(char::is_whitespace);
    let head = match head.rfind(char::is_whitespace) {
        Some(space) if !whole_word => &head[..space],
        _ => head,
    };
    Some(head.trim_end())
}

/// Everything the card says.
#[derive(Debug, PartialEq)]
pub(crate) struct Document {
    pub title: Option<String>,
    pub meta: String,
    /// `meta` in full, when it was cut.
    pub whole: Option<String>,
    pub failed: bool,
    /// The artifact's id, once it can be opened.
    pub artifact: Option<String>,
}

pub(crate) fn read(args: &str, result: Option<&str>, error: Option<&str>, running: bool) -> Document {
    let either = |a: &str, b: &str| argument(args, a).or_else(|| argument(args, b));
    let id = argument(args, "artifactId");
    let title = either("artifactTitle", "title");
    let kind = what_it_is(
        argument(args, "artifactCategory"),
        either("artifactKind", "kind"),
    );
    let answer: Value = result
        .and_then(|r| serde_json::from_str(r).ok())
        .unwrap_or(Value::Null);
    let version = results::string(&answer, "versionTag").map(str::to_string);
    let refused = error
        .map(str::to_string)
        .or_else(|| result?.trim_start().strip_prefix("[error]").map(str::to_string))
        .or_else(|| results::string(&answer, "error").map(str::to_string));
    if let Some(reason) = refused {
        let said = |reason: &str| format!("Couldn\u{2019}t save  \u{00b7}  {reason}");
        let reason = plain(&reason);
        let (meta, whole) = match shortened(reason) {
            Some(start) => (said(&format!("{start}\u{2026}")), Some(said(reason))),
            None => (said(reason), None),
        };
        return Document {
            title,
            meta,
            whole,
            failed: true,
            artifact: None,
        };
    }
    if running {
        let meta = if title.is_some() { kind } else { "Writing a canvas" };
        return Document {
            title,
            meta: meta.to_string(),
            whole: None,
            failed: false,
            artifact: None,
        };
    }
    let revised = argument(args, "baseVersionTag").is_some() || args.contains("\"patches\":[{");
    let mut meta = vec![kind.to_string()];
    if revised {
        meta.push("revised".into());
    }
    meta.extend(version);
    Document {
        title,
        meta: meta.join("  \u{00b7}  "),
        whole: None,
        failed: false,
        artifact: result.and(id),
    }
}

impl TranscriptView {
    pub(crate) fn document_card(&mut self, call: &Call, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let card = read(&call.args, call.result.as_deref(), call.error.as_deref(), call.running);
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let open = card.artifact.clone().filter(|_| self.canvas_offer);
        let title = card.title.clone();
        let chat = self.chat.id.clone();
        let name = title.clone().unwrap_or_else(|| "Canvas".into());
        let id = call.id.clone();
        // A reason cut short is read whole by clicking the card.
        let unfolded = self.open_steps.contains(&call.id);
        let more = card.whole.is_some().then(|| if unfolded { "Show less" } else { "Show all" });
        let meta = match card.whole {
            Some(whole) if unfolded => whole,
            _ => card.meta,
        };
        let line = div()
            .id(SharedString::from(format!("document:{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("document-{id}")
            })
            .w(width.min(theme::PROMPT_MAX_WIDTH * 0.66))
            .flex()
            .items_center()
            .gap(space.s3)
            .px(space.s3)
            .py(space.s2h)
            .rounded(radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.outline)
            .bg(color.surface_elevated)
            .child(
                ui::icon(ui::Name::PanelRight)
                    .size(theme::icon::LG)
                    .flex_none()
                    .text_color(if card.failed { color.removed } else { color.text_muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // No placeholder noun for a title not yet written.
                    .child(match title {
                        Some(title) => div()
                            .text_role(Role::Name, cx)
                            .font_weight(t.roles.get(Role::Section).weight)
                            .child(ui::label(title)),
                        None => div()
                            .my(space.s1)
                            .h(space.s2)
                            .w(theme::THUMB_SIZE * 2.0)
                            .rounded(radius.sm)
                            .bg(color.hover),
                    })
                    .child(
                        div()
                            .text_role(Role::Quiet, cx)
                            .text_color(if card.failed { color.removed } else { color.text_subtle })
                            .child(meta),
                    ),
            )
            .when_some(more, |this, words| {
                let step = call.id.clone();
                this.cursor_pointer()
                    .hover(|this| this.bg(color.hover))
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Name, cx)
                            .text_color(color.text_muted)
                            .child(words),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.toggle_step_by_id(&step, cx);
                    }))
            })
            .when_some(open, |this, artifact| {
                this.cursor_pointer()
                    .hover(|this| this.bg(color.hover))
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Name, cx)
                            .text_color(color.text_muted)
                            .child("Open"),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TranscriptEvent::ShowArtifact {
                            chat_id: chat.clone(),
                            artifact_id: artifact.clone(),
                            title: name.clone(),
                        })
                    }))
            });
        line.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn the_card_says_what_it_is_or_why_not() {
        let args = r#"{"artifactId":"a1","artifactTitle":"Plan","artifactCategory":"roadmap","baseVersionTag":"v1"}"#;
        let done = read(args, Some(r#"{"versionTag":"v2"}"#), None, false);
        assert_eq!(done.meta, "Roadmap  \u{00b7}  revised  \u{00b7}  v2");
        assert_eq!(done.artifact.as_deref(), Some("a1"));
        let page = read(r#"{"artifactKind":"html","artifactCategory":"report"}"#, None, None, false);
        assert_eq!(page.meta, "Design");
        let writing = read("{\"artifactId\":\"a1\"", None, None, true);
        assert_eq!((writing.title, writing.meta.as_str()), (None, "Writing a canvas"));
        let refused = read(args, Some("[error] it did not compile"), None, false);
        assert!(refused.failed && refused.meta.ends_with("it did not compile"));
        assert_eq!(refused.artifact, None);
    }

    const REFUSED: &str = "execution failed: present_artifact: this window cannot draw or check a Mermaid diagram yet, so nothing was saved. Use markdown, html or svg, or put it in your reply. It works in the Aurora desktop app.";

    #[test]
    fn a_refusal_is_said_whole_without_its_machine_prefixes() {
        let said = "Couldn\u{2019}t save  \u{00b7}  this window cannot draw or check a Mermaid diagram yet, so nothing was saved. Use markdown, html or svg, or put it in your reply. It works in the Aurora desktop app.";
        for card in [
            read("{}", None, Some(REFUSED), false),
            read("{}", Some(&format!("[error] {REFUSED}")), None, false),
        ] {
            assert_eq!((card.meta.as_str(), card.whole), (said, None));
        }
    }

    #[test]
    fn a_very_long_reason_is_cut_at_a_word_and_kept_whole_beside_it() {
        for long in [
            "expected a closing tag ".repeat(40),
            (1..=30).map(|n| format!("line {n}: expected a tag")).collect::<Vec<_>>().join("\n"),
        ] {
            let card = read("{}", None, Some(&long), false);
            let short = card.meta.strip_suffix('\u{2026}').expect("cut");
            let whole = card.whole.expect("kept");
            assert!(whole.ends_with(long.trim()));
            assert!(whole.starts_with(short));
            assert!(whole[short.len()..].starts_with(char::is_whitespace), "cut inside a word");
            assert!(short.lines().count() <= 4 && short.len() < 400);
        }
    }
}
