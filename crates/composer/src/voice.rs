//! The microphone button and read aloud: drives `aurora-voice` with the
//! engine's speech commands and draws its states (today's `useAgentSpeech.ts`
//! in `AgentComposer.tsx`).
//!
//! Nothing is started until the person presses the microphone, or, with read
//! aloud on, until a reply arrives.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::ChatEvent;
use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_voice::dictation::MessageBox;
use aurora_voice::reader::Say;
use aurora_voice::settings::READ_ALOUD_PREFS;
use aurora_voice::{
    audio, sentence, CpalMicrophone, CpalSpeaker, Dictation, Do, Input, Microphone, Notice, Phase,
    Reader, ReadAloudSettings, Recording, Speaker, SpeechSettings, StreamEvent, StreamKind,
};
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::{
    div, linear_color_stop, linear_gradient, AnyElement, AsyncWindowContext, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Task, WeakEntity, Window,
};
use serde_json::{json, Value};

use crate::Composer;

/// How long a line about the microphone stays; a read-aloud one longer.
const NOTICE: Duration = Duration::from_secs(5); // theme-exempt: today's behaviour, not motion
const READ_NOTICE: Duration = Duration::from_secs(8); // theme-exempt: today's behaviour, not motion
/// How long the local model may tidy a transcript before it goes in as heard.
const CLEANUP: Duration = Duration::from_secs(6); // theme-exempt: a time limit on a call
/// How often the speaker is asked what is left while something is read.
const TICK: Duration = Duration::from_millis(200); // theme-exempt: polling, not motion
const REFINE_PREFS: &str = "aurora-agent-window-refine";

/// "Remember this choice" for the microphone: an empty file in the window's own
/// folder. Today's app keeps its answer in its web storage, and nothing of
/// Aurora's saved settings is written while it may be running.
fn remembered_file() -> Option<PathBuf> {
    Some(aurora_host::places::window_folder()?.join("microphone-allowed"))
}

/// A block of the recording and the meter's value.
type Heard = (Vec<f32>, f32);

pub(crate) struct Voice {
    host: Arc<dyn Host>,
    mic: Rc<dyn Microphone>,
    speaker: Box<dyn Speaker>,
    /// Where "remember this choice" is kept; `None` asks every time.
    memory: Option<PathBuf>,
    dictation: Dictation,
    reader: Reader,
    recording: Option<Box<dyn Recording>>,
    level: f32,
    /// The line shown, and whether it is soft yellow rather than red.
    notice: Option<(String, bool)>,
    fade: Option<Task<()>>,
    /// The tick in "Remember this choice".
    remember: bool,
    /// The dictation cleanup's settings, when it is on and set up.
    cleanup: Option<Value>,
    /// Writes and stops, one after another.
    ordered: async_channel::Sender<Do>,
    ticking: Option<Task<()>>,
    _tasks: Vec<Task<()>>,
}

/// The message box as dictation sees it.
struct BoxWords<'a, 'b> {
    input: Entity<TextareaState>,
    window: &'a mut Window,
    cx: &'a mut Context<'b, Composer>,
}

impl MessageBox for BoxWords<'_, '_> {
    fn append(&mut self, words: &str) {
        let window = &mut *self.window;
        self.input.update(self.cx, |input, cx| input.insert(words.to_string(), window, cx));
    }

    fn replace(&mut self, previous: &str, next: &str) -> String {
        let window = &mut *self.window;
        self.input.update(self.cx, |input, cx| {
            let value = input.value();
            let caret = input.cursor().min(value.len());
            let before = value.get(..caret).unwrap_or(&value);
            let change = sentence::replace(before, previous, next);
            if change.remove > 0 {
                input.set_selected_range(caret - change.remove..caret, cx);
                input.replace(change.insert, window, cx);
            } else if !change.insert.is_empty() {
                input.insert(change.insert, window, cx);
            }
            change.shown
        })
    }
}

/// What today's cleanup needs, from its saved preference.
fn cleanup_config(saved: &str) -> Option<Value> {
    let state = serde_json::from_str::<Value>(saved).ok()?["state"].clone();
    let text = |key: &str| state[key].as_str().unwrap_or_default().trim().to_string();
    let (llama, model) = (text("llamaDir"), text("modelPath"));
    if !state["dictationCleanupEnabled"].as_bool().unwrap_or(false) || llama.is_empty() || model.is_empty() {
        return None;
    }
    let device = state["device"].as_str().unwrap_or("gpu");
    let format = state["chatFormat"].as_str().unwrap_or("auto");
    Some(json!({ "llamaDir": llama, "modelPath": model, "device": device, "chatFormat": format }))
}

impl Composer {
    /// Give the box its microphone and speaker. `set_models` calls this with
    /// the PC's; a test calls it first with made-up ones.
    pub fn join_voice(
        &mut self,
        host: Arc<dyn Host>,
        mic: Rc<dyn Microphone>,
        speaker: Box<dyn Speaker>,
        memory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.voice.is_some() {
            return;
        }
        let mut tasks = Vec::new();
        for (name, kind) in StreamKind::ALL {
            let events = host.events(name);
            tasks.push(cx.spawn_in(window, async move |this, cx| {
                while let Ok(payload) = events.recv().await {
                    let event = StreamEvent {
                        session: payload["sessionId"].as_str().unwrap_or_default().to_string(),
                        kind,
                        text: payload["text"].as_str().unwrap_or_default().to_string(),
                    };
                    if this.update_in(cx, |this, window, cx| this.dictate(Input::Stream(event), window, cx)).is_err() {
                        return;
                    }
                }
            }));
        }
        let (ordered, queued) = async_channel::unbounded::<Do>();
        let writer = host.clone();
        tasks.push(cx.spawn_in(window, async move |this, cx| {
            while let Ok(job) = queued.recv().await {
                let (command, args, stop) = match job {
                    Do::Write { session, audio } => {
                        ("speech_stream_write", json!({ "sessionId": session, "pcmBase64": audio }), false)
                    }
                    Do::Stop(session) => ("speech_stream_stop", json!({ "sessionId": session }), true),
                    Do::Cancel(session) => ("speech_stream_cancel", json!({ "sessionId": session }), false),
                    _ => continue,
                };
                let Err(error) = writer.call(command, args).await else { continue };
                // A lost block is only logged; a lost stop is said.
                eprintln!("voice: {command}: {error}");
                if stop && this.update_in(cx, |this, window, cx| this.dictate(Input::Failed(error), window, cx)).is_err() {
                    return;
                }
            }
        }));
        self.voice = Some(Voice {
            host,
            mic,
            speaker,
            memory,
            dictation: Dictation::default(),
            reader: Reader::default(),
            recording: None,
            level: 0.0,
            notice: None,
            fade: None,
            remember: true,
            cleanup: None,
            ordered,
            ticking: None,
            _tasks: tasks,
        });
        let chat = self.queue.chat.clone();
        if let Some(voice) = &mut self.voice {
            voice.reader.set_open_chat(chat);
        }
        self.read_voice(window, cx, false);
    }

    pub(crate) fn join_pc_voice(&mut self, host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) {
        let (mic, speaker) = (Rc::new(CpalMicrophone), Box::new(CpalSpeaker::default()));
        self.join_voice(host, mic, speaker, remembered_file(), window, cx);
    }

    /// Read Preferences → Voice input and Read aloud again; with `click`, then
    /// act on the microphone button.
    pub(crate) fn read_voice(&mut self, window: &mut Window, cx: &mut Context<Self>, click: bool) {
        let Some(host) = self.voice.as_ref().map(|v| v.host.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let app = host.call("get_app_settings", json!({})).await;
            let prefs = host.call("client_prefs_get", json!({})).await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(voice) = &mut this.voice else { return };
                let mut out = Vec::new();
                if let Ok(Value::Object(app)) = app {
                    let speech = SpeechSettings::from_app(&app);
                    let values = prefs.ok().map(|p| p["values"].clone()).unwrap_or_default();
                    let read = ReadAloudSettings::from_saved(values[READ_ALOUD_PREFS].as_str(), &speech);
                    voice.reader.set_settings(read);
                    voice.cleanup = values[REFINE_PREFS].as_str().and_then(cleanup_config);
                    if voice.memory.as_ref().is_some_and(|file| file.exists()) {
                        voice.dictation.set_allowed();
                    }
                    voice.dictation.set_settings(speech, &mut out);
                }
                this.act(out, window, cx);
                this.after_reading(window, cx);
                if click {
                    this.dictate(Input::Click, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Press the microphone without a pointer (the states example).
    #[doc(hidden)]
    pub fn press_mic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording() {
            self.dictate(Input::Click, window, cx);
        } else {
            self.read_voice(window, cx, true);
        }
    }

    /// Whether the microphone is recording (the window reports nothing else).
    pub fn recording(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| v.dictation.phase() == Phase::Recording)
    }

    /// The turn's events, for read aloud. The window hands every one over.
    pub fn hear(&mut self, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_replies(event, cx);
        if let Some(voice) = &mut self.voice {
            voice.reader.event(event);
            self.after_reading(window, cx);
        }
    }

    /// The chat on screen changed: leaving the one being read ends it.
    pub(crate) fn voice_chat(&mut self, chat: Option<String>) {
        if let Some(voice) = &mut self.voice {
            voice.reader.set_open_chat(chat);
            if voice.reader.take_stop() {
                voice.speaker.stop();
            }
        }
    }

    /// Stop was pressed: the rest of that reply is not wanted either.
    pub(crate) fn voice_stopped_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.queue.chat.clone();
        if let (Some(voice), Some(chat)) = (&mut self.voice, chat) {
            voice.reader.silence_thread(&chat);
            self.after_reading(window, cx);
        }
    }

    fn dictate(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.voice else { return };
        let mut words = BoxWords { input: self.input.clone(), window: &mut *window, cx: &mut *cx };
        let out = voice.dictation.handle(input, &mut words);
        self.act(out, window, cx);
        cx.notify();
    }

    fn act(&mut self, out: Vec<Do>, window: &mut Window, cx: &mut Context<Self>) {
        for job in out {
            let Some(voice) = &mut self.voice else { return };
            match job {
                Do::Silence => {
                    voice.reader.silence();
                    self.after_reading(window, cx);
                }
                Do::RememberPermission => {
                    if let Some(file) = voice.memory.clone() {
                        cx.background_executor()
                            .spawn(async move {
                                let made = file
                                    .parent()
                                    .map_or(Ok(()), std::fs::create_dir_all)
                                    .and_then(|()| std::fs::write(&file, b""));
                                // Not saved: it is only asked again.
                                if let Err(error) = made {
                                    eprintln!("voice: the microphone choice was not saved: {error}");
                                }
                            })
                            .detach();
                    }
                }
                Do::Validate(request) => self.ask("speech_validate_config", json!({ "request": request }), window, cx, Input::Validated),
                Do::Arm(config) => self.ask("speech_stream_arm", json!({ "config": config }), window, cx, |answer| {
                    Input::Armed(answer.map(|id| id.as_str().unwrap_or_default().to_string()))
                }),
                Do::Transcribe(request) => self.ask("speech_transcribe_pcm", json!({ "request": request }), window, cx, |answer| {
                    Input::Transcribed(answer.map(|r| r["transcript"].as_str().unwrap_or_default().to_string()))
                }),
                Do::OpenMic => self.open_mic(window, cx),
                Do::CloseMic => {
                    if voice.recording.take().is_some() {
                        self.light(false, cx);
                    }
                    if let Some(voice) = &mut self.voice {
                        voice.level = 0.0;
                    }
                }
                job @ (Do::Write { .. } | Do::Stop(_) | Do::Cancel(_)) => {
                    // The worker lives as long as the box.
                    let _ = voice.ordered.try_send(job);
                }
                Do::Insert(text) => self.insert_transcript(text, window, cx),
                Do::Idle { seconds, timer } => {
                    let wait = cx.background_executor().timer(Duration::from_secs(seconds));
                    cx.spawn_in(window, async move |this, cx| {
                        wait.await;
                        let _ = this.update_in(cx, |this, window, cx| this.dictate(Input::IdleOver { timer }, window, cx));
                    })
                    .detach();
                }
                Do::Notice(Notice { text, warning }) => {
                    // Named once: many of these say "Microphone" themselves.
                    let line = if text.to_lowercase().contains("microphone") { text } else { format!("Microphone: {text}") };
                    self.voice_notice(line, warning, NOTICE, cx);
                }
                Do::ClearNotice => {
                    voice.notice = None;
                    voice.fade = None;
                }
            }
        }
    }

    /// Call the engine and give the answer back to dictation.
    fn ask(
        &mut self,
        command: &'static str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
        answered: impl FnOnce(Result<Value, String>) -> Input + 'static,
    ) {
        let Some(host) = self.voice.as_ref().map(|v| v.host.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let answer = host.call(command, args).await;
            let _ = this.update_in(cx, |this, window, cx| this.dictate(answered(answer), window, cx));
        })
        .detach();
    }

    fn open_mic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.voice else { return };
        let (send, heard) = async_channel::unbounded::<Heard>();
        let opened = voice.mic.open(Box::new(move |block, level| {
            // Fails only once the recording is over.
            let _ = send.try_send((block, level));
        }));
        let answer = match opened {
            Ok(recording) => {
                voice.recording = Some(recording);
                self.light(true, cx);
                cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
                    // Ends when the recording is dropped, and the sender with it.
                    while let Ok((block, level)) = heard.recv().await {
                        let fed = this.update_in(cx, |this: &mut Composer, window, cx| {
                            if let Some(voice) = &mut this.voice {
                                voice.level = level;
                            }
                            this.dictate(Input::Audio(block), window, cx);
                        });
                        if fed.is_err() {
                            return;
                        }
                    }
                })
                .detach();
                Ok(())
            }
            Err(error) => Err(error),
        };
        // After this update, so the state is settled.
        cx.defer_in(window, move |this, window, cx| this.dictate(Input::Mic(answer), window, cx));
    }

    /// Settings → Lights: the strips show Recording while you dictate.
    fn light(&mut self, recording: bool, cx: &mut Context<Self>) {
        let Some(host) = self.voice.as_ref().map(|v| v.host.clone()) else { return };
        cx.background_executor()
            .spawn(async move {
                if host.call("lights_feature_get", json!({})).await.ok().and_then(|v| v.as_bool()) != Some(true) {
                    return;
                }
                if let Err(error) = host.call("lights_signal", json!({ "recording": recording })).await {
                    eprintln!("voice: the lights were not told: {error}");
                }
            })
            .detach();
    }

    /// A finished transcript goes in at the caret, tidied by the local model
    /// first when that is switched on; any failure keeps it as heard.
    fn insert_transcript(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(voice) = &self.voice else { return };
        let (host, config) = (voice.host.clone(), voice.cleanup.clone());
        let limit = cx.background_executor().timer(CLEANUP);
        cx.spawn_in(window, async move |this, cx| {
            let text = match config {
                None => text,
                Some(config) => {
                    let args = json!({ "requestId": "native-dictation", "text": text, "config": config });
                    let tidy = async { host.call("prompt_refine_dictation", args).await.ok() };
                    let late = async {
                        limit.await;
                        None
                    };
                    let cleaned = futures_lite::future::or(tidy, late).await;
                    match cleaned.as_ref().and_then(Value::as_str).map(str::trim) {
                        Some(cleaned) if !cleaned.is_empty() => cleaned.to_string(),
                        _ => text,
                    }
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.input.update(cx, |input, cx| {
                    let value = input.value();
                    let before = value.get(..input.cursor().min(value.len())).unwrap_or(&value);
                    let piece = sentence::spaced(before, &text);
                    input.insert(piece, window, cx);
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn voice_notice(&mut self, text: String, warning: bool, stays: Duration, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.voice else { return };
        let wait = cx.background_executor().timer(stays);
        voice.notice = Some((text, warning));
        voice.fade = Some(cx.spawn(async move |this, cx| {
            wait.await;
            let _ = this.update(cx, |this: &mut Composer, cx| {
                if let Some(voice) = &mut this.voice {
                    voice.notice = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The reader changed: cut the speaker off if asked, have the next sentence
    /// made, and keep asking the speaker what is left while something is said.
    fn after_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(voice) = &mut self.voice else { return };
        if voice.reader.take_stop() {
            voice.speaker.stop();
        }
        if let Some(say) = voice.reader.next() {
            self.say(say, window, cx);
        }
        let Some(voice) = &mut self.voice else { return };
        if voice.reader.speaking() && voice.ticking.is_none() {
            voice.ticking = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    let going = this.update_in(cx, |this, window, cx| {
                        let Some(voice) = &mut this.voice else { return false };
                        voice.reader.set_ahead(voice.speaker.ahead());
                        this.after_reading(window, cx);
                        let Some(voice) = &mut this.voice else { return false };
                        let going = voice.reader.speaking();
                        if !going {
                            voice.ticking = None;
                        }
                        cx.notify();
                        going
                    });
                    if !matches!(going, Ok(true)) {
                        return;
                    }
                }
            }));
        }
        cx.notify();
    }

    fn say(&mut self, say: Say, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.voice.as_ref().map(|v| v.host.clone()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("read_aloud_speak", say.args.clone())
                .await
                .and_then(|sound| audio::from_spoken(sound["pcm"].as_str().unwrap_or_default()));
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(voice) = &mut this.voice else { return };
                let problem = match voice.reader.spoken(&say, answer) {
                    Ok(Some(sound)) => voice.speaker.play(sound, say.gap).err(),
                    Ok(None) => None,
                    Err(reason) => Some(reason),
                };
                if let Some(reason) = problem {
                    voice.reader.silence();
                    this.voice_notice(format!("Read aloud: {reason}"), true, READ_NOTICE, cx);
                }
                if let Some(voice) = &mut this.voice {
                    voice.reader.set_ahead(voice.speaker.ahead());
                }
                this.after_reading(window, cx);
            });
        })
        .detach();
    }

    /// The line about the microphone or read aloud, and whether it is soft.
    pub(crate) fn voice_line(&self) -> Option<(String, bool)> {
        self.voice.as_ref().and_then(|v| v.notice.clone())
    }

    /// Escape on the permission question. Says whether there was one.
    pub(crate) fn refuse_mic(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let asking = self.voice.as_ref().is_some_and(|v| v.dictation.phase() == Phase::Asking);
        if asking {
            self.dictate(Input::Refuse, window, cx);
        }
        asking
    }

    /// Only while a reply is being read.
    pub(crate) fn speaker_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.voice.as_ref().filter(|v| v.reader.speaking())?;
        let size = theme::get(cx).control.md;
        Some(
            div()
                .debug_selector(|| "read-stop".into())
                .child(ui::icon_button("read-stop", ui::Name::Volume, "Stop reading aloud", size, cx).on_click(
                    cx.listener(|this, _, window, cx| {
                        if let Some(voice) = &mut this.voice {
                            voice.reader.silence();
                        }
                        this.after_reading(window, cx);
                    }),
                ))
                .into_any_element(),
        )
    }

    pub(crate) fn mic_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let voice = self.voice.as_ref().filter(|v| v.dictation.settings().enabled)?;
        let phase = voice.dictation.phase();
        let t = theme::get(cx);
        let size = t.control.md;
        if matches!(phase, Phase::Loading | Phase::Transcribing) {
            return Some(
                div()
                    .debug_selector(|| "mic-busy".into())
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(size.height)
                    .child(Spinner::new().with_size(Size::Small).color(t.color.text_muted))
                    .into_any_element(),
            );
        }
        let (icon, label) = match phase {
            Phase::Recording => (ui::Name::Stop, "Stop recording"),
            _ => (ui::Name::Mic, "Start speech input"),
        };
        // The stop glyph fills less than half its box: drawn larger, as today.
        let size = if phase == Phase::Recording {
            theme::ControlSize { icon: theme::icon::XL, ..size }
        } else {
            size
        };
        let button = div()
            .debug_selector(|| "mic".into())
            .child(ui::icon_button("mic", icon, label, size, cx).on_click(cx.listener(|this, _, window, cx| {
                // Recording stops at once; a start reads the settings first.
                if this.recording() {
                    this.dictate(Input::Click, window, cx);
                } else if !this.refuse_mic(window, cx) {
                    this.read_voice(window, cx, true);
                }
            })));
        // Part of its own question: a press here must reach the button, which
        // closes it, and not first close it as a press elsewhere.
        Some(ui::floating_part("mic-question", button).into_any_element())
    }

    /// "Allow microphone access", over the box the first time.
    pub(crate) fn mic_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let voice = self.voice.as_ref().filter(|v| v.dictation.phase() == Phase::Asking)?;
        let remember = voice.remember;
        let t = theme::get(cx);
        let weak: WeakEntity<Self> = cx.weak_entity();
        let weak_close = weak.clone();
        Some(
            ui::floating("mic-question", move |window, cx| {
                // Pressing elsewhere is "Not now": nothing is remembered.
                let _ = weak_close.update(cx, |this, cx| this.refuse_mic(window, cx));
            })
            .child(
                div()
                    .debug_selector(|| "mic-question".into())
                    .flex()
                    .flex_col()
                    .gap(t.space.s2)
                    .p(t.space.s3)
                    .mb(t.space.s1h)
                    .rounded(t.radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(t.color.outline)
                    .bg(t.color.popover)
                    .child(
                        div()
                            .text_role(Role::Name, cx)
                            .font_weight(t.roles.get(Role::Section).weight)
                            .child("Allow microphone access"),
                    )
                    .child(div().text_role(Role::Help, cx).text_color(t.color.text_muted).child(
                        "Aurora records audio to transcribe what you say into the composer. Everything is processed \
                         locally by your configured speech engine — nothing is uploaded.",
                    ))
                    // Not `.row()`: its own side padding would set it in from the words.
                    .child(ui::tick_box("mic-remember", remember, "Remember this choice on this machine").on_change(
                        move |on, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(voice) = &mut this.voice {
                                    voice.remember = on;
                                }
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(t.space.s2)
                            .child(div().debug_selector(|| "mic-not-now".into()).child(
                                ui::button("mic-not-now", "Not now", ui::ButtonKind::Secondary, cx).on_click(
                                    cx.listener(|this, _, window, cx| this.dictate(Input::Refuse, window, cx)),
                                ),
                            ))
                            .child(div().debug_selector(|| "mic-allow".into()).child(
                                ui::button("mic-allow", "Allow microphone", ui::ButtonKind::Primary, cx).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        let remember = this.voice.as_ref().is_some_and(|v| v.remember);
                                        this.dictate(Input::Allow { remember }, window, cx);
                                    }),
                                ),
                            )),
                    ),
            )
            .into_any_element(),
        )
    }

    /// While recording, the accent rises from the box's foot with the voice.
    pub(crate) fn voice_curtain(&self, cx: &gpui_kit::App) -> Option<AnyElement> {
        let voice = self.voice.as_ref().filter(|v| v.dictation.phase() == Phase::Recording)?;
        let t = theme::get(cx);
        let height = t.space.s4 + t.space.s6 * (voice.level * 2.0);
        let accent = t.color.accent;
        Some(
            div()
                .debug_selector(|| "voice-curtain".into())
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(height)
                .rounded_b(t.radius.composer)
                .bg(linear_gradient(
                    0.,
                    linear_color_stop(accent.opacity(theme::opacity::FAINT), 0.),
                    linear_color_stop(accent.opacity(0.), 1.),
                ))
                .into_any_element(),
        )
    }
}
