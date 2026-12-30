//! What a `generate_image` call's opened step shows (`MediaRequest.tsx`,
//! `ImageResult.tsx`, `background-picture.ts`): the prompt, the facts that
//! decide what came back, and then the picture, the wait or the reason.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::Value;

use crate::view::{TranscriptEvent, TranscriptView};
use crate::work_log::model::Call;

/// How long between looks at a background picture's outcome file.
const LOOK_EVERY: Duration = Duration::from_secs(2); // theme-exempt: a file poll, not motion
/// The picture's share of an opened result's height: the prompt and the facts
/// stay in view above it.
const PICTURE_SHARE: f32 = 0.45;
/// Looks before giving up (ten minutes).
const LOOKS: u32 = 300;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Picture {
    pub path: Option<PathBuf>,
    /// The Canvas entry it was placed in.
    pub artifact: Option<String>,
    pub name: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum State {
    /// The call is still running.
    Making,
    /// Made while the agent carried on; how it ended is in this file.
    Background(PathBuf),
    Made(Picture),
    Failed(String),
    /// The person stopped the run: it wrote no outcome.
    Stopped,
    /// Nothing is claimed: the result says neither.
    Other,
}

enum Loaded {
    Reading,
    Ready(Arc<Image>),
    Gone,
}

/// Picture bytes and background outcomes already read, by path.
#[derive(Default)]
pub(crate) struct Made {
    pictures: HashMap<PathBuf, Loaded>,
    outcomes: HashMap<PathBuf, Option<State>>,
    stopped: HashSet<String>,
}

impl Made {
    pub fn stopped(&mut self, process_id: &str) {
        self.stopped.insert(process_id.to_string());
    }
}

/// The run's id is the outcome file's name (`bg-….picture.json`).
fn process_of(file: &Path) -> &str {
    file.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".picture.json"))
        .unwrap_or_default()
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The provider the caption says answered: `… with <model> via <name> in 7s.`
fn provider_from(result: &str) -> Option<String> {
    let after = result.split(" via ").nth(1)?;
    let end = after.find(" in ").filter(|&end| {
        let secs = after[end + 4..].split("s.").next().unwrap_or_default();
        !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit())
    });
    let name = &after[..end.or_else(|| after.find(':'))?];
    (!name.contains('\n')).then(|| name.trim().to_string())
}

/// The prompt, and model, provider, size and quality in the order a reader
/// compares them.
pub(crate) fn request(args: &str, result: Option<&str>) -> (String, Vec<String>) {
    let args: Value = serde_json::from_str(args).unwrap_or(Value::Null);
    let answer: Value = result
        .and_then(|r| serde_json::from_str(r).ok())
        .unwrap_or(Value::Null);
    let mut facts = Vec::new();
    facts.extend(text(&args, "model").or_else(|| text(&answer, "model")));
    facts.extend(
        text(&args, "provider")
            .or_else(|| text(&answer, "provider"))
            .or_else(|| provider_from(result?)),
    );
    facts.extend(text(&args, "size").map(|size| size.replace(['x', 'X'], "\u{00d7}")));
    facts.extend(text(&args, "quality").map(|quality| {
        let mut letters = quality.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        format!("{}{} quality", first.unwrap_or_default(), letters.as_str())
    }));
    if text(&args, "op").as_deref() == Some("edit") {
        facts.extend(text(&args, "source").map(|source| format!("from {source}")));
    }
    (text(&args, "prompt").unwrap_or_default(), facts)
}

fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The header of an `<aurora_image …>` block, as a reopened chat may carry it.
fn marker(result: &str) -> Option<Picture> {
    let from = result.find("<aurora_image ")?;
    let header = &result[from..from + result[from..].find('>')?];
    let attr = |name: &str| {
        let after = header.split(&format!(" {name}=\"")).nth(1)?;
        Some(unescape(after.split('"').next()?))
    };
    Some(Picture {
        path: attr("src").map(PathBuf::from),
        artifact: attr("artifact"),
        name: attr("name"),
        width: attr("width").and_then(|w| w.parse().ok()),
        height: attr("height").and_then(|h| h.parse().ok()),
    })
}

fn picture_of(value: &Value) -> Picture {
    let number = |key: &str| value.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    Picture {
        path: text(value, "path").map(PathBuf::from),
        artifact: text(value, "artifactId"),
        name: text(value, "name"),
        width: number("width"),
        height: number("height"),
    }
}

/// What became of the call, from its result alone.
pub(crate) fn state(result: Option<&str>, error: Option<&str>, running: bool) -> State {
    if let Some(error) = error.filter(|e| !e.trim().is_empty()) {
        return State::Failed(error.trim().to_string());
    }
    let Some(result) = result else {
        return if running { State::Making } else { State::Other };
    };
    if let Ok(value) = serde_json::from_str::<Value>(result) {
        if value.get("background") == Some(&Value::Bool(true)) {
            return text(&value, "pictureFile").map_or(State::Other, |f| State::Background(f.into()));
        }
        if let Some(shot) = value.get("screenshot") {
            return State::Made(picture_of(shot));
        }
        return State::Other;
    }
    marker(result).map_or(State::Other, State::Made)
}

/// A capture or a file read whose result is one picture.
pub(crate) fn holds_picture(result: Option<&str>) -> bool {
    matches!(state(result, None, false), State::Made(picture) if picture.path.is_some())
}

/// `<process id>.picture.json`, as the engine writes it when the work ends.
fn outcome(text_of_file: &str) -> Option<State> {
    let value: Value = serde_json::from_str(text_of_file).ok()?;
    match value.get("outcome")?.as_str()? {
        "made" => Some(State::Made(value.get("image").map(picture_of).unwrap_or_default())),
        "failed" => Some(State::Failed(
            text(&value, "reason").unwrap_or_else(|| "The picture failed.".into()),
        )),
        _ => None,
    }
}

fn format_of(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        _ => None,
    }
}

impl TranscriptView {
    /// Show "Open in Canvas" on made pictures. The window must handle
    /// [`TranscriptEvent::ShowArtifact`].
    pub fn offer_canvas(&mut self, offer: bool, cx: &mut Context<Self>) {
        self.canvas_offer = offer;
        cx.notify();
    }

    /// Read a picture once, off the window's thread.
    fn load_picture(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.made.pictures.contains_key(path) {
            return;
        }
        let Some(format) = format_of(path) else {
            self.made.pictures.insert(path.to_path_buf(), Loaded::Gone);
            return;
        };
        self.made.pictures.insert(path.to_path_buf(), Loaded::Reading);
        let path = path.to_path_buf();
        let read = {
            let path = path.clone();
            cx.background_spawn(async move { std::fs::read(path).ok() })
        };
        cx.spawn(async move |view, cx| {
            let loaded = read.await.map_or(Loaded::Gone, |bytes| {
                Loaded::Ready(Arc::new(Image::from_bytes(format, bytes)))
            });
            let _ = view.update(cx, |view, cx| {
                view.made.pictures.insert(path, loaded);
                view.picture_changed(cx);
            });
        })
        .detach();
    }

    /// Look for a background picture's outcome until it is written.
    fn watch_outcome(&mut self, file: &Path, cx: &mut Context<Self>) {
        if self.made.outcomes.contains_key(file) {
            return;
        }
        self.made.outcomes.insert(file.to_path_buf(), None);
        let file = file.to_path_buf();
        // Only the engine's own outcome files are ever read.
        if !file.to_string_lossy().ends_with(".picture.json") {
            return;
        }
        cx.spawn(async move |view, cx| {
            for _ in 0..LOOKS {
                let path = file.clone();
                let found = cx
                    .background_spawn(async move {
                        outcome(&std::fs::read_to_string(path).ok()?)
                    })
                    .await;
                let done = found.is_some();
                let alive = view.update(cx, |view, cx| {
                    if done {
                        view.made.outcomes.insert(file.clone(), found);
                        view.picture_changed(cx);
                    }
                });
                if done || alive.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
        .detach();
    }

    /// The head and body of an opened `generate_image` step.
    pub(crate) fn made_picture(&mut self, call: &Call, cx: &mut Context<Self>) -> AnyElement {
        let (prompt, facts) = request(&call.args, call.result.as_deref());
        let mut now = state(call.result.as_deref(), call.error.as_deref(), call.running);
        let mut background = false;
        if let State::Background(file) = &now {
            let file = file.clone();
            background = true;
            self.watch_outcome(&file, cx);
            let process = process_of(&file);
            if !process.is_empty()
                && (self.made.stopped.contains(process) || self.chat.was_stopped(process))
            {
                now = State::Stopped;
            }
            // An outcome written anyway is the truth of it.
            if let Some(Some(found)) = self.made.outcomes.get(&file) {
                now = match found {
                    State::Made(p) => State::Made(Picture {
                        path: p.path.clone(),
                        artifact: p.artifact.clone(),
                        name: p.name.clone(),
                        width: p.width,
                        height: p.height,
                    }),
                    State::Failed(reason) => State::Failed(reason.clone()),
                    _ => now,
                };
            }
        }
        if let State::Made(Picture { path: Some(path), .. }) = &now {
            let path = path.clone();
            self.load_picture(&path, cx);
        }
        let words = (!prompt.is_empty())
            .then(|| self.message_words(&format!("media:{}", call.id), prompt.into(), cx));
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let quiet = |words: String, cx: &App| {
            div()
                .text_role(Role::Quiet, cx)
                .text_color(color.text_subtle)
                .child(words)
        };
        let facts = (!facts.is_empty()).then(|| quiet(facts.join("  \u{00b7}  "), cx));
        let id = call.id.clone();
        let outcome: AnyElement = match now {
            State::Making | State::Background(_) => {
                let args: Value = serde_json::from_str(&call.args).unwrap_or_default();
                if args["op"] == "list" {
                    quiet("Loading image models…".into(), cx).into_any_element()
                } else {
                    let ratio = args["size"].as_str()
                        .and_then(|size| size.split_once(['x', 'X', '×']))
                        .and_then(|(w, h)| Some(w.trim().parse::<u32>().ok()? as f32 / h.trim().parse::<u32>().ok()? as f32))
                        .filter(|r| r.is_finite() && *r > 0.)
                        .unwrap_or(1.);
                    let label = if background { "Making in the background" } else { "Making the picture" };
                    div().id(SharedString::from(format!("making:{id}")))
                        .debug_selector(move || format!("making-{id}"))
                        .aria_label(label).relative().flex_none()
                        .w(theme::BLOCK_MAX_HEIGHT * PICTURE_SHARE * ratio)
                        .max_w_full().aspect_ratio(ratio).rounded(radius.lg).overflow_hidden()
                        .child(ui::silk::Placeholder(format!("tool-silk:{}", call.id).into()))
                        .into_any_element()
                }
            }
            State::Stopped => quiet("Stopped in the background".into(), cx).into_any_element(),
            State::Failed(reason) => div()
                .debug_selector({
                    let id = id.clone();
                    move || format!("picture-failed-{id}")
                })
                .text_role(Role::Help, cx)
                .text_color(color.removed)
                .child(if background {
                    format!("Failed in the background. {reason}")
                } else {
                    reason
                })
                .into_any_element(),
            State::Made(picture) => self.shown_picture(&id, picture, cx),
            State::Other => Empty.into_any_element(),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space.s2)
            .rounded(radius.md)
            // The outcome first: it is what the step is opened for, and a
            // narrow window must not push the picture out of the box.
            .child(outcome)
            .children(words.map(|words| {
                words
                    .text_role(Role::Help, cx)
                    .text_color(color.text_muted)
            }))
            .children(facts)
            .into_any_element()
    }

    fn shown_picture(&mut self, id: &str, picture: Picture, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let quiet_spec = t.roles.get(Role::Quiet).clone();
        let quiet = |words: &str| {
            div()
                .font_family(quiet_spec.font.clone())
                .text_size(quiet_spec.size)
                .font_weight(quiet_spec.weight)
                .line_height(relative(quiet_spec.line))
                .text_color(color.text_subtle)
                .child(words.to_string())
        };
        let loaded = picture.path.as_deref().and_then(|p| self.made.pictures.get(p));
        let tall = theme::BLOCK_MAX_HEIGHT * PICTURE_SHARE;
        let canvas = picture.artifact.filter(|_| self.canvas_offer).map(|artifact| {
            let title = picture.name.unwrap_or_else(|| "Picture".into());
            let chat = self.chat.id.clone();
            let button = ui::button(
                SharedString::from(format!("canvas-open:{id}")),
                "Open in Canvas",
                ui::ButtonKind::Secondary,
                cx,
            )
            .icon(ui::icon(ui::Name::External))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(TranscriptEvent::ShowArtifact {
                    chat_id: chat.clone(),
                    artifact_id: artifact.clone(),
                    title: title.clone(),
                })
            }));
            let id = id.to_string();
            div().debug_selector(move || format!("open-canvas-{id}")).child(button)
        });
        let body = match loaded {
            Some(Loaded::Ready(image)) => {
                let full = image.clone();
                // The room is kept in the picture's own shape.
                let wide = match (picture.width, picture.height) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => tall * (w as f32 / h as f32),
                    _ => tall,
                };
                div()
                    .id(SharedString::from(format!("made:{id}")))
                    .debug_selector({
                        let id = id.to_string();
                        move || format!("made-{id}")
                    })
                    .w(wide)
                    .max_w_full()
                    .h(tall)
                    // Its own edge: a dark page on the dark conversation has none.
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.card_line)
                    .rounded(radius.md)
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(
                        img(image.clone())
                            .size_full()
                            .rounded(radius.md)
                            .object_fit(ObjectFit::Contain),
                    )
                    .on_click(move |_, window, cx| ui::show_picture(window, cx, full.clone()))
                    .into_any_element()
            }
            Some(Loaded::Reading) => div()
                .h(tall)
                .child(quiet("Opening the picture\u{2026}"))
                .into_any_element(),
            _ if canvas.is_some() => {
                quiet("Saved to Canvas. The preview is not on this PC any more.").into_any_element()
            }
            _ => quiet("The picture is not on this PC any more.").into_any_element(),
        };
        // Beside the picture, so it is in view with it.
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(space.s2)
            .child(body)
            .children(canvas)
            .into_any_element()
    }

    /// A read finished: the rows that hold pictures are another height now.
    fn picture_changed(&mut self, cx: &mut Context<Self>) {
        self.remeasure();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Named one by one: the module's glob would bring in gpui's `test`.
    use super::{outcome, request, state, PathBuf, State};

    #[test]
    fn the_request_says_model_provider_size_and_quality() {
        let (prompt, facts) = request(
            r#"{"prompt":"a red kite","model":"gpt-image-2.5","size":"1024x1536","quality":"high"}"#,
            Some("Made with gpt-image-2.5 via OpenAI in 7s."),
        );
        assert_eq!(prompt, "a red kite");
        assert_eq!(facts, ["gpt-image-2.5", "OpenAI", "1024\u{00d7}1536", "High quality"]);
    }

    #[test]
    fn a_result_is_read_in_every_shape_it_arrives_in() {
        assert_eq!(state(None, None, true), State::Making);
        assert_eq!(state(None, Some("no key"), false), State::Failed("no key".into()));
        let live = r#"{"screenshot":{"path":"C:/a.png","width":8,"height":4}}"#;
        assert!(matches!(state(Some(live), None, false), State::Made(p) if p.width == Some(8)));
        let saved = r#"<aurora_image media_type="image/png" src="C:\a &amp; b.png" artifact="art-1">x</aurora_image>"#;
        let State::Made(picture) = state(Some(saved), None, false) else {
            panic!("not made")
        };
        assert_eq!(picture.path, Some(PathBuf::from(r"C:\a & b.png")));
        assert_eq!(picture.artifact.as_deref(), Some("art-1"));
        let later = r#"{"success":true,"background":true,"pictureFile":"C:/t/bg-1.picture.json"}"#;
        assert!(matches!(state(Some(later), None, false), State::Background(_)));
        assert!(matches!(
            outcome(r#"{"outcome":"failed","reason":"refused"}"#),
            Some(State::Failed(r)) if r == "refused"
        ));
    }
}
