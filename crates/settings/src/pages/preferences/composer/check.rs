//! "Is it ready?" for Voice input and Read aloud: today's status badge and, for
//! the voice, the list of voices in the folder. Asked on a press, never by
//! opening the page, because asking starts the person's own program. The answer
//! is kept only while what it was asked about stays the same.

use aurora_ui as ui;
use aurora_ui::Disableable as _;
use aurora_voice::SpeechSettings;
use gpui_kit::*;
use serde_json::{json, Value};

use super::{Preferences, DEVICE, RUNTIME, SPEECH_MODE, VOICE, VOICE_FOLDER};
use crate::block::{setting, Setting};
use crate::commands::{self, Ready};
use crate::store::Store;

/// Which check a row is about.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum About {
    Speech,
    Voice,
}

/// One check: the question last asked, and what came back for it.
#[derive(Default)]
pub(super) struct Check {
    asked: Option<Value>,
    running: bool,
    answer: Option<Result<Ready, String>>,
}

impl Check {
    /// The answer, if it is about what is set now.
    pub fn answer(&self, question: &Value) -> Option<&Result<Ready, String>> {
        self.answer
            .as_ref()
            .filter(|_| self.asked.as_ref() == Some(question))
    }
}

/// The command and arguments of the check, from what is saved now.
pub(super) fn question(store: &Store, about: About) -> Value {
    match about {
        About::Voice => json!({
            "command": "read_aloud_validate",
            "args": { "config": {
                "runtimePath": store.text(&RUNTIME),
                "voiceFolder": store.text(&VOICE_FOLDER),
            } },
        }),
        About::Speech => {
            let speech = store.app().map(SpeechSettings::from_app).unwrap_or_default();
            if store.text(&SPEECH_MODE) == "live" {
                json!({
                    "command": "speech_stream_validate",
                    "args": { "config": speech.stream_config() },
                })
            } else {
                let device = store.text(&DEVICE);
                let device = if device.is_empty() { "auto" } else { device.as_str() };
                json!({
                    "command": "speech_validate_config",
                    "args": { "request": speech.runtime_request(device) },
                })
            }
        }
    }
}

impl Preferences {
    pub(super) fn run_check(&mut self, about: About, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let (host, question) = (store.host.clone(), question(store, about));
        let check = self.composer.check_mut(about);
        if check.running {
            return;
        }
        check.running = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let command = question["command"].as_str().unwrap_or_default().to_string();
            let answer = commands::ready(&*host, &command, question["args"].clone()).await;
            // Fails only once the page is gone.
            let _ = this.update(cx, |this: &mut Preferences, cx| {
                let voices = answer
                    .as_ref()
                    .ok()
                    .filter(|a| a.ready)
                    .map(|a| a.voices.clone())
                    .unwrap_or_default();
                let check = this.composer.check_mut(about);
                check.running = false;
                check.asked = Some(question);
                check.answer = Some(answer);
                if about == About::Voice {
                    this.composer.set_voices(voices.clone());
                    // A folder without the chosen voice would fail on the
                    // first sentence.
                    this.store.update(cx, |store, cx| {
                        let chosen = store.text(&VOICE);
                        if let Some(first) = voices.first() {
                            let chosen = if chosen.is_empty() { "heart" } else { &chosen };
                            if !voices.iter().any(|voice| voice == chosen) {
                                store.set(VOICE, json!(first), cx);
                            }
                        }
                        // The picker reads the new list.
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The "Status" row: what the last check found, and the button that asks.
pub(super) fn row(check: &Check, question: &Value, about: About, cx: &mut Context<Preferences>) -> Setting {
    let page = cx.entity();
    let (id, words) = match about {
        About::Speech => ("check-speech", "voice input ready validate status"),
        About::Voice => ("check-voice", "read aloud ready validate status"),
    };
    let button = ui::button(id, "Check", ui::ButtonKind::Secondary, cx)
        .disabled(check.running)
        .loading(check.running)
        .on_click(move |_, _, cx| page.update(cx, |this, cx| this.run_check(about, cx)));
    let found = check.answer(question);
    let badge = if check.running {
        Some(ui::badge("Checking…", ui::Tone::Neutral, cx))
    } else {
        match found {
            Some(Ok(ready)) if ready.ready => Some(ui::badge("Ready", ui::Tone::Success, cx)),
            Some(_) => Some(ui::badge("Needs setup", ui::Tone::Warning, cx)),
            None => None,
        }
    };
    let (hint, problem) = match found {
        Some(Ok(ready)) if !ready.message.is_empty() => (ready.message.clone(), None),
        Some(Err(why)) => (String::new(), Some(format!("Could not check: {why}"))),
        _ => (
            "Looks for the program and the model.".to_string(),
            None,
        ),
    };
    let gap = aurora_theme::get(cx).space.s2;
    let mut row = setting("Status")
        .words(words)
        .control(div().flex().items_center().gap(gap).children(badge).child(button))
        .problem(problem);
    if !hint.is_empty() {
        row = row.hint(hint);
    }
    row
}
