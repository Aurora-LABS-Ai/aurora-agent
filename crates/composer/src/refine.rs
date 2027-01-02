//! "Refine prompt" (today's `useComposerRefine`): a model on this PC rewrites
//! what is in the box, and one press puts the old words back. Shown only when
//! Preferences has it on with a provider's model, or a llama.cpp folder and a
//! model.

use std::time::Instant;

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::InputContent;
use gpui_kit::{Context, IntoElement, Window};
use serde_json::{json, Value};

use crate::Composer;

/// Today's limit; a pasted log is not a prompt.
const MAX_CHARS: usize = 8000;
/// The saved choices, held by the engine.
const PREFS: &str = "aurora-agent-window-refine";

#[derive(Default)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Refining {
        request: String,
        /// The words it was asked about.
        asked: String,
    },
    /// The old words, and what replaced them.
    Refined {
        before: InputContent,
        after: String,
    },
}

#[derive(Default)]
pub(crate) struct Refine {
    /// What the engine needs to run the model; `None` hides the button.
    config: Option<Value>,
    phase: Phase,
    count: u64,
    /// When the words last changed their look, and how strong they were then.
    words: Option<(Instant, f32)>,
}

impl Refine {
    fn is_running(&self) -> bool {
        matches!(self.phase, Phase::Refining { .. })
    }

    /// How strong the words in the box are now, and whether that is changing:
    /// quieter while the model works on them, and new ones come up.
    pub(crate) fn words(&self, still: bool) -> (f32, bool) {
        let to = if self.is_running() { theme::opacity::LABEL } else { 1.0 };
        let Some((since, from)) = self.words.filter(|_| !still) else {
            return (to, false);
        };
        let part = since.elapsed().as_secs_f32() / theme::motion::SLOW.as_secs_f32();
        (from + (to - from) * theme::motion::OUT.at(part), part < 1.0)
    }
}

/// `{"state": {…}}` as the settings page saves it: the command that rewrites,
/// and what it is told besides the words. A chosen provider's model wins over
/// the model on this PC, as today (`useComposerRefine`).
fn config_of(saved: &str) -> Option<Value> {
    let saved: Value = serde_json::from_str(saved).ok()?;
    let state = &saved["state"];
    let text = |key: &str| state[key].as_str().unwrap_or_default().trim().to_string();
    if state["enabled"] != true {
        return None;
    }
    let provider = text("refineModel");
    if !provider.is_empty() {
        return Some(json!({ "command": "native_refine_cloud", "selection": provider }));
    }
    let (llama, model) = (text("llamaDir"), text("modelPath"));
    if llama.is_empty() || model.is_empty() {
        return None;
    }
    let device = state["device"].as_str().unwrap_or("gpu");
    let format = state["chatFormat"].as_str().unwrap_or("auto");
    Some(json!({
        "command": "prompt_refine_run",
        "config": { "llamaDir": llama, "modelPath": model, "device": device, "chatFormat": format },
    }))
}

impl Composer {
    /// Read the box's saved choices: whether Refine is offered, whether quick
    /// replies follow each reply, and typing help. Called on a chat switch and
    /// whenever the settings may have changed.
    pub fn read_refine(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.queue.host() else { return };
        cx.spawn(async move |this, cx| {
            let answer = host.call("client_prefs_get", json!({})).await;
            let _ = this.update(cx, |this, cx| {
                // No answer: the button stays away.
                let saved = answer.ok();
                let values = saved.as_ref().map(|prefs| &prefs["values"]);
                let refine = values.and_then(|values| values[PREFS].as_str());
                this.refine.config = refine.and_then(config_of);
                this.set_reply_prefs(values);
                this.set_typing_prefs(values, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_refine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(host), Some(config)) = (self.queue.host(), self.refine.config.clone()) else {
            return;
        };
        let asked = self.text(cx).trim().to_string();
        if asked.is_empty() || asked.chars().count() > MAX_CHARS {
            return;
        }
        self.refine.count += 1;
        let request = format!("native-refine-{}-{}", std::process::id(), self.refine.count);
        let strong = self.refine.words(false).0;
        self.refine.phase = Phase::Refining {
            request: request.clone(),
            asked,
        };
        self.refine.words = Some((Instant::now(), strong));
        self.edge_light.update(cx, |light, cx| light.run(true, cx));
        let text = self.text(cx).trim().to_string();
        let chat = self.queue.chat.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut args = config;
            let command = args["command"].as_str().unwrap_or_default().to_string();
            args["requestId"] = json!(request);
            args["text"] = json!(text);
            let answer = host.call(&command, args).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.follow_draft(window, cx);
                // Cancelled, asked again, or the box is another chat's now.
                let Phase::Refining { request: now, asked } = &this.refine.phase else {
                    return;
                };
                if *now != request {
                    return;
                }
                let same = this.queue.chat == chat && this.text(cx).trim() == asked;
                this.refining_ended(cx);
                match answer {
                    Ok(Value::String(words)) if same && !words.trim().is_empty() => {
                        let before = this.input.read(cx).content();
                        let after = words.trim().to_string();
                        this.set_text(&after, window, cx);
                        this.refine.phase = Phase::Refined { before, after };
                        // The new words come up from nothing.
                        this.refine.words = Some((Instant::now(), 0.0));
                    }
                    Ok(_) if same => this.warn("The model returned nothing to apply.", cx),
                    Ok(_) => {}
                    Err(error) => this.warn(&error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The light goes out and the words are as strong as ever.
    fn refining_ended(&mut self, cx: &mut Context<Self>) {
        self.refine.words = Some((Instant::now(), self.refine.words(false).0));
        self.refine.phase = Phase::Idle;
        self.edge_light.update(cx, |light, cx| light.run(false, cx));
    }

    /// The words in the box are other ones than were asked about: what comes
    /// back could not be used, so nothing waits for it.
    pub(crate) fn refine_follows_words(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.refine.phase, Phase::Refining { asked, .. } if self.text(cx).trim() != asked) {
            self.cancel_refine(cx);
        }
    }

    pub(crate) fn cancel_refine(&mut self, cx: &mut Context<Self>) {
        let Phase::Refining { request, .. } = &self.refine.phase else {
            return;
        };
        let request = request.clone();
        self.refining_ended(cx);
        if let Some(host) = self.queue.host() {
            cx.spawn(async move |_, _| {
                // Nothing to tell: the answer is no longer wanted either way.
                let _ = host
                    .call("prompt_refine_cancel", json!({ "requestId": request }))
                    .await;
            })
            .detach();
        }
        cx.notify();
    }

    fn undo_refine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Refined { before, .. } = std::mem::take(&mut self.refine.phase) else {
            return;
        };
        self.fill_box(before, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// The button, when it is offered.
    pub(crate) fn refine_button(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.refine.config.as_ref()?;
        let text = self.text(cx);
        // Words changed since: there is nothing to undo any more.
        if matches!(&self.refine.phase, Phase::Refined { after, .. } if *after != text) {
            self.refine.phase = Phase::Idle;
        }
        let long = text.trim().chars().count() > MAX_CHARS;
        let (icon, label) = match self.refine.phase {
            Phase::Refining { .. } => (ui::Name::Stop, "Stop refining"),
            Phase::Refined { .. } => (ui::Name::Undo, "Undo refine"),
            Phase::Idle if long => (ui::Name::Refine, "Prompt too long to refine (max 8,000 characters)"),
            Phase::Idle => (ui::Name::Refine, "Refine prompt"),
        };
        let idle = matches!(self.refine.phase, Phase::Idle);
        let size = theme::get(cx).control.md;
        let button = ui::icon_button("refine", icon, label, size, cx);
        Some(
            ui::Disableable::disabled(button, idle && (long || text.trim().is_empty())).on_click(
                cx.listener(|this, _, window, cx| match this.refine.phase {
                    Phase::Idle => this.start_refine(window, cx),
                    Phase::Refining { .. } => this.cancel_refine(cx),
                    Phase::Refined { .. } => this.undo_refine(window, cx),
                }),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::config_of;

    #[test]
    fn the_button_needs_it_on_with_a_folder_and_a_model() {
        let saved = |state: &str| format!(r#"{{"state":{state},"version":0}}"#);
        let full = r#"{"enabled":true,"llamaDir":"C:\\llama","modelPath":"C:\\m.gguf"}"#;
        let run = config_of(&saved(full)).unwrap();
        assert_eq!(run["command"], "prompt_refine_run");
        assert_eq!(run["config"]["device"], "gpu");
        assert_eq!(run["config"]["chatFormat"], "auto");
        // A chosen provider's model wins, and needs no folder.
        let provider = r#"{"enabled":true,"llamaDir":"","refineModel":"acme:one"}"#;
        assert_eq!(config_of(&saved(provider)).unwrap()["selection"], "acme:one");
        for off in [
            r#"{"enabled":false,"llamaDir":"a","modelPath":"b"}"#,
            r#"{"enabled":false,"refineModel":"acme:one"}"#,
            r#"{"enabled":true,"llamaDir":"","modelPath":"b"}"#,
        ] {
            assert_eq!(config_of(&saved(off)), None, "{off}");
        }
        assert_eq!(config_of("not json"), None);
    }
}
