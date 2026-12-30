//! "Hear it": one sentence in the chosen voice and speed, and Stop
//! (`ReadAloudSettings.tsx`).

use std::time::Duration;

use aurora_voice::{audio, ReadAloudSettings, Speaker};
use gpui_kit::*;
use serde_json::json;

use super::{Preferences, RUNTIME, SPEED, VOICE, VOICE_FOLDER};
use crate::store::Store;

/// How often the speaker is asked whether it has finished.
const TICK: Duration = Duration::from_millis(200); // theme-exempt: polling the speaker, not motion

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Making,
    Playing,
}

pub(super) struct Hear {
    speaker: Box<dyn Speaker>,
    phase: Phase,
    /// A newer press or Stop drops what an older one is still doing.
    run: u64,
    /// Why the voice could not be heard.
    pub problem: Option<String>,
}

impl Default for Hear {
    fn default() -> Self {
        Self {
            speaker: speaker(),
            phase: Phase::Idle,
            run: 0,
            problem: None,
        }
    }
}

#[cfg(not(test))]
fn speaker() -> Box<dyn Speaker> {
    Box::new(aurora_voice::CpalSpeaker::default())
}

/// Tests make no sound: what is queued is "playing" until stopped.
#[cfg(test)]
fn speaker() -> Box<dyn Speaker> {
    #[derive(Default)]
    struct Silent(bool);
    impl Speaker for Silent {
        fn play(&mut self, _: Vec<f32>, _: f32) -> Result<(), String> {
            self.0 = true;
            Ok(())
        }
        fn ahead(&self) -> f32 {
            if self.0 {
                1.0
            } else {
                0.0
            }
        }
        fn stop(&mut self) {
            self.0 = false;
        }
    }
    Box::<Silent>::default()
}

impl Hear {
    pub fn label(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "Hear it",
            _ => "Stop",
        }
    }

    pub fn making(&self) -> bool {
        self.phase == Phase::Making
    }
}

fn saved(store: &Store) -> ReadAloudSettings {
    let voice = store.text(&VOICE);
    ReadAloudSettings {
        enabled: true,
        voice_folder: store.text(&VOICE_FOLDER),
        voice: if voice.is_empty() { "heart".into() } else { voice },
        speed: store.number(&SPEED, 1.0),
        runtime_path: store.text(&RUNTIME),
    }
}

impl Preferences {
    pub(super) fn hear_or_stop(&mut self, store: &Entity<Store>, cx: &mut Context<Self>) {
        let host = store.read(cx).host.clone();
        let hear = &mut self.composer.hear;
        hear.run += 1;
        hear.problem = None;
        if hear.phase != Phase::Idle {
            hear.phase = Phase::Idle;
            hear.speaker.stop();
            cx.notify();
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = host.call("read_aloud_release", json!({})).await {
                        eprintln!("the voice program was not released: {error}");
                    }
                })
                .detach();
            return;
        }
        hear.phase = Phase::Making;
        let run = hear.run;
        let settings = saved(store.read(cx));
        let mut name = settings.voice.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let args = settings.speak_args(&format!(
            "Hi, I'm {name}. This is how I sound when I read a reply to you."
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = host
                .call("read_aloud_speak", args)
                .await
                .and_then(|sound| audio::from_spoken(sound["pcm"].as_str().unwrap_or_default()));
            let playing = this.update(cx, |this: &mut Self, cx| {
                let hear = &mut this.composer.hear;
                if hear.run != run {
                    return false;
                }
                let played = answer.and_then(|sound| hear.speaker.play(sound, 0.0));
                hear.phase = match &played {
                    Ok(()) => Phase::Playing,
                    Err(_) => Phase::Idle,
                };
                hear.problem = played.err();
                cx.notify();
                hear.phase == Phase::Playing
            });
            if !matches!(playing, Ok(true)) {
                return;
            }
            loop {
                cx.background_executor().timer(TICK).await;
                let going = this.update(cx, |this, cx| {
                    let hear = &mut this.composer.hear;
                    if hear.run != run {
                        return false;
                    }
                    if hear.speaker.ahead() > 0.0 {
                        return true;
                    }
                    hear.phase = Phase::Idle;
                    cx.notify();
                    false
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }
}
