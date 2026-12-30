//! Dictation as a state machine (today's `useAgentSpeech.ts`).
//!
//! The message box feeds it [`Input`]s and carries out the [`Do`]s. Nothing
//! here records, plays or calls the engine, so every path can be driven by a
//! test.
//!
//! Two shapes of recording. "On stop": the whole recording is transcribed once.
//! "As I speak": a program listens while you talk. Phonon and Quantum Speech
//! re-read the open sentence, so the box replaces it; R2T2 only adds words.

use serde_json::Value;

use crate::audio;
use crate::sentence::merge_open_sentence;
use crate::settings::SpeechSettings;

/// Recordings shorter than this (a quarter second) are not sent.
const SHORTEST: usize = audio::HEARD_RATE as usize / 4;

/// What the box does for the words as they come.
pub trait MessageBox {
    /// Add words at the caret exactly as given.
    fn append(&mut self, words: &str);
    /// Turn the open sentence (`previous`, empty for a new one) into `next`,
    /// and return what the box now holds for it (see [`crate::sentence::replace`]).
    fn replace(&mut self, previous: &str, next: &str) -> String;
}

/// What the microphone button shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// The "Allow microphone access" question is open.
    Asking,
    /// Starting: checking the setup or opening the microphone.
    Starting,
    /// The R2T2 model is loading ("Loading the speech model…").
    Loading,
    Recording,
    /// "Transcribing…": the words held back are still coming.
    Transcribing,
}

/// A line about the microphone, shown under the box for a few seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    /// Soft yellow rather than red.
    pub warning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Ready,
    Words,
    Revise,
    Commit,
    Final,
    Error,
}

impl StreamKind {
    /// The engine's event names.
    pub const ALL: [(&'static str, StreamKind); 6] = [
        ("speech_stream_ready", StreamKind::Ready),
        ("speech_stream_partial", StreamKind::Words),
        ("speech_stream_revise", StreamKind::Revise),
        ("speech_stream_commit", StreamKind::Commit),
        ("speech_stream_final", StreamKind::Final),
        ("speech_stream_error", StreamKind::Error),
    ];
}

/// One event from the dictation program.
#[derive(Clone, Debug)]
pub struct StreamEvent {
    pub session: String,
    pub kind: StreamKind,
    pub text: String,
}

pub enum Input {
    /// The microphone button.
    Click,
    Allow { remember: bool },
    Refuse,
    /// The answer to [`Do::Validate`] (`speech_validate_config`).
    Validated(Result<Value, String>),
    /// The answer to [`Do::Arm`]: the session id.
    Armed(Result<String, String>),
    Stream(StreamEvent),
    /// The answer to [`Do::OpenMic`].
    Mic(Result<(), String>),
    /// 16 kHz mono from the microphone.
    Audio(Vec<f32>),
    /// The answer to [`Do::Transcribe`].
    Transcribed(Result<String, String>),
    /// A write or a stop did not reach the program.
    Failed(String),
    /// The idle time set in Preferences has passed; `timer` from [`Do::Idle`].
    IdleOver { timer: u64 },
}

#[derive(Debug, PartialEq)]
pub enum Do {
    /// The user talks now; a reply being read aloud gives way.
    Silence,
    RememberPermission,
    Validate(Value),
    /// Start a dictation program; answer with [`Input::Armed`].
    Arm(Value),
    OpenMic,
    CloseMic,
    /// Send audio (base64 `f32`), in order.
    Write { session: String, audio: String },
    /// No more audio: the last words and `final` follow.
    Stop(String),
    /// Throw the program away.
    Cancel(String),
    Transcribe(Value),
    /// Put a finished transcript at the caret (the box may tidy it first).
    Insert(String),
    /// Count this many seconds, then send [`Input::IdleOver`].
    Idle { seconds: u64, timer: u64 },
    Notice(Notice),
    ClearNotice,
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    ready: bool,
    /// It got as far as listening: only then is it replaced when it exits.
    heard: bool,
    failed: bool,
}

#[derive(Default)]
pub struct Dictation {
    settings: SpeechSettings,
    allowed: bool,
    phase: Phase,
    /// The program waiting with its model loaded, or recording.
    session: Option<Session>,
    /// Events that came before the session id was known.
    early: Vec<StreamEvent>,
    /// The microphone opens as soon as the program can take it.
    want_mic: bool,
    /// Stopped before the model was ready: close once it has had the audio.
    stop_asked: bool,
    /// Held until the program is ready (Phonon, Quantum Speech).
    pending: Vec<f32>,
    /// The "On stop" recording.
    recorded: Vec<f32>,
    /// The device asked for this recording ("auto" after a GPU that is not there).
    device: String,
    open_raw: String,
    open_shown: String,
    /// R2T2: everything this recording put into the box.
    inserted: String,
    timer: u64,
}

impl Dictation {
    pub fn new(settings: SpeechSettings, allowed: bool) -> Self {
        Self { settings, allowed, ..Self::default() }
    }

    /// The saved "remember this choice".
    pub fn set_allowed(&mut self) {
        self.allowed = true;
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn settings(&self) -> &SpeechSettings {
        &self.settings
    }

    /// Preferences changed. A waiting program started for other settings is
    /// let go; a recording in progress finishes first.
    pub fn set_settings(&mut self, settings: SpeechSettings, out: &mut Vec<Do>) {
        let key = |s: &SpeechSettings| {
            (
                s.enabled && s.live,
                s.stream_config().to_string(),
                s.keep_loaded,
            )
        };
        let changed = key(&self.settings) != key(&settings);
        self.settings = settings;
        if changed && self.phase != Phase::Recording {
            self.release(out);
        }
    }

    /// The box goes away: nothing is left running.
    pub fn close(&mut self) -> Vec<Do> {
        let mut out = Vec::new();
        if self.phase == Phase::Recording {
            out.push(Do::CloseMic);
        }
        self.phase = Phase::Idle;
        self.release(&mut out);
        out
    }

    fn release(&mut self, out: &mut Vec<Do>) {
        self.timer += 1;
        self.want_mic = false;
        self.stop_asked = false;
        self.early.clear();
        self.pending.clear();
        if let Some(id) = self.session.take().and_then(|s| s.id) {
            out.push(Do::Cancel(id));
        }
    }

    pub fn handle(&mut self, input: Input, words: &mut dyn MessageBox) -> Vec<Do> {
        let mut out = Vec::new();
        match input {
            Input::Click => self.click(&mut out),
            Input::Allow { remember } if self.phase == Phase::Asking => {
                if remember {
                    self.allowed = true;
                    out.push(Do::RememberPermission);
                }
                self.start(&mut out);
            }
            Input::Refuse if self.phase == Phase::Asking => self.phase = Phase::Idle,
            Input::Allow { .. } | Input::Refuse => {}
            Input::Validated(answer) => self.validated(answer, &mut out),
            Input::Armed(answer) => self.armed(answer, words, &mut out),
            Input::Stream(event) => self.stream(event, words, &mut out),
            Input::Mic(Ok(())) => {
                if self.phase == Phase::Starting {
                    self.phase = Phase::Recording;
                } else {
                    out.push(Do::CloseMic);
                }
            }
            Input::Mic(Err(error)) => {
                out.push(Do::CloseMic);
                self.phase = Phase::Idle;
                notice(&mut out, error, false);
                if self.settings.live && self.session.is_some() {
                    if !self.settings.revises() {
                        self.idle(&mut out);
                    } else if !self.settings.keep_loaded {
                        self.release(&mut out);
                    }
                }
            }
            Input::Audio(block) => self.audio(block, &mut out),
            Input::Transcribed(answer) => {
                if self.phase != Phase::Transcribing {
                    return out;
                }
                self.phase = Phase::Idle;
                match answer {
                    Ok(text) if !text.trim().is_empty() => {
                        out.push(Do::Insert(text.trim().to_string()));
                    }
                    Ok(_) => {}
                    Err(error) => {
                        // Silence is expected and soft.
                        let lower = error.to_lowercase();
                        let quiet = ["return a transcript", "returned a transcript", "no speech", "no transcript"]
                            .iter()
                            .any(|words| lower.contains(words));
                        notice(&mut out, error, quiet);
                    }
                }
            }
            Input::Failed(error) => {
                if self.phase == Phase::Transcribing {
                    self.phase = Phase::Idle;
                    notice(&mut out, error, false);
                }
            }
            Input::IdleOver { timer } => {
                if timer == self.timer && self.phase == Phase::Idle {
                    self.release(&mut out);
                }
            }
        }
        out
    }

    fn click(&mut self, out: &mut Vec<Do>) {
        match self.phase {
            Phase::Idle => {
                out.push(Do::ClearNotice);
                if self.allowed {
                    self.start(out);
                } else {
                    self.phase = Phase::Asking;
                }
            }
            Phase::Recording => self.stop(out),
            _ => {}
        }
    }

    fn open_mic(&mut self, out: &mut Vec<Do>) {
        self.want_mic = false;
        self.phase = Phase::Starting;
        out.push(Do::Silence);
        out.push(Do::OpenMic);
    }

    fn start(&mut self, out: &mut Vec<Do>) {
        self.phase = Phase::Starting;
        if !self.settings.live {
            if self.settings.model_path.trim().is_empty() {
                self.phase = Phase::Idle;
                notice(out, "Set up speech in Preferences → Voice input first.".into(), true);
                return;
            }
            self.device = self.settings.device.clone();
            out.push(Do::Validate(self.settings.runtime_request(&self.device)));
            return;
        }
        if let Some(problem) = self.settings.live_setup_problem() {
            self.phase = Phase::Idle;
            notice(out, problem.into(), true);
            return;
        }
        self.timer += 1;
        self.stop_asked = false;
        self.pending.clear();
        self.open_raw.clear();
        self.open_shown.clear();
        self.inserted.clear();
        self.want_mic = true;
        match &self.session {
            None => self.arm(out),
            // Still being started: `armed` carries on.
            Some(session) if session.id.is_none() => {}
            // Phonon and Quantum Speech take the microphone at once and hold
            // the audio; R2T2 waits for its model.
            Some(session) if self.settings.revises() || session.ready => self.open_mic(out),
            Some(_) => self.phase = Phase::Loading,
        }
    }

    fn arm(&mut self, out: &mut Vec<Do>) {
        self.session = Some(Session::default());
        self.early.clear();
        out.push(Do::Arm(self.settings.stream_config()));
    }

    fn validated(&mut self, answer: Result<Value, String>, out: &mut Vec<Do>) {
        if self.phase != Phase::Starting {
            return;
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                self.phase = Phase::Idle;
                notice(out, error, true);
                return;
            }
        };
        let ready = answer["ready"].as_bool().unwrap_or(false);
        let no_gpu = !answer["gpuAvailable"].as_bool().unwrap_or(false);
        if !ready && self.device == "gpu" && no_gpu {
            self.device = "auto".into();
            self.settings.device = "auto".into();
            out.push(Do::Validate(self.settings.runtime_request("auto")));
        } else if !ready {
            self.phase = Phase::Idle;
            let message = answer["message"].as_str().unwrap_or("Speech is not ready.");
            notice(out, message.into(), true);
        } else {
            self.recorded.clear();
            self.open_mic(out);
        }
    }

    fn armed(&mut self, answer: Result<String, String>, words: &mut dyn MessageBox, out: &mut Vec<Do>) {
        let waiting = self.session.as_ref().is_some_and(|s| s.id.is_none());
        match answer {
            // Let go while it was starting.
            Ok(id) if !waiting => out.push(Do::Cancel(id)),
            Ok(id) => {
                if let Some(session) = &mut self.session {
                    session.id = Some(id);
                }
                if self.want_mic {
                    if self.settings.revises() {
                        self.open_mic(out);
                    } else {
                        self.phase = Phase::Loading;
                    }
                } else if !self.settings.revises() {
                    self.idle(out);
                }
                for event in std::mem::take(&mut self.early) {
                    self.stream(event, words, out);
                }
            }
            Err(error) if waiting => {
                self.session = None;
                self.early.clear();
                let wanted = std::mem::take(&mut self.want_mic);
                if wanted {
                    self.phase = Phase::Idle;
                    notice(out, error, false);
                }
            }
            Err(_) => {}
        }
    }

    fn flush(&mut self, out: &mut Vec<Do>) {
        let Some(session) = &self.session else { return };
        if let (true, Some(id)) = (session.ready && !self.pending.is_empty(), &session.id) {
            out.push(Do::Write { session: id.clone(), audio: audio::to_base64(&self.pending) });
            self.pending.clear();
        }
    }

    fn audio(&mut self, block: Vec<f32>, out: &mut Vec<Do>) {
        if self.phase != Phase::Recording || block.is_empty() {
            return;
        }
        if !self.settings.live {
            self.recorded.extend(block);
        } else if self.settings.revises() {
            self.pending.extend(block);
            self.flush(out);
        } else if let Some(id) = self.session.as_ref().and_then(|s| s.id.clone()) {
            out.push(Do::Write { session: id, audio: audio::to_base64(&block) });
        }
    }

    fn stop(&mut self, out: &mut Vec<Do>) {
        out.push(Do::CloseMic);
        if !self.settings.live {
            let recorded = std::mem::take(&mut self.recorded);
            if recorded.len() < SHORTEST {
                self.phase = Phase::Idle;
                notice(out, "Recording was too short.".into(), true);
                return;
            }
            self.phase = Phase::Transcribing;
            out.push(Do::ClearNotice);
            out.push(Do::Transcribe(self.settings.transcribe_request(audio::to_base64(&recorded))));
            return;
        }
        let Some((id, ready)) = self.session.as_ref().and_then(|s| Some((s.id.clone()?, s.ready))) else {
            self.phase = Phase::Idle;
            return;
        };
        self.phase = Phase::Transcribing;
        if self.settings.revises() {
            // Before the model is ready: the held audio goes first, then the stop.
            if !ready {
                self.stop_asked = true;
                return;
            }
            self.flush(out);
        }
        out.push(Do::Stop(id));
    }

    fn idle(&mut self, out: &mut Vec<Do>) {
        self.timer += 1;
        // 0 keeps it loaded.
        if self.settings.idle_seconds > 0 {
            out.push(Do::Idle { seconds: self.settings.idle_seconds as u64, timer: self.timer });
        }
    }

    fn stream(&mut self, event: StreamEvent, words: &mut dyn MessageBox, out: &mut Vec<Do>) {
        let Some(session) = &mut self.session else { return };
        match &session.id {
            None => {
                self.early.push(event);
                return;
            }
            Some(id) if *id != event.session => return,
            Some(_) => {}
        }
        match event.kind {
            StreamKind::Ready => {
                session.ready = true;
                session.heard = true;
                if self.settings.revises() {
                    self.flush(out);
                    if std::mem::take(&mut self.stop_asked) {
                        if let Some(id) = self.session.as_ref().and_then(|s| s.id.clone()) {
                            out.push(Do::Stop(id));
                        }
                    }
                } else if self.phase == Phase::Loading {
                    self.open_mic(out);
                }
            }
            StreamKind::Words => {
                self.inserted.push_str(&event.text);
                if !event.text.is_empty() {
                    words.append(&event.text);
                }
            }
            StreamKind::Revise => {
                self.open_raw = if self.settings.live_engine == "phonon" {
                    merge_open_sentence(&self.open_raw, &event.text)
                } else {
                    event.text
                };
                if !self.open_raw.is_empty() || !self.open_shown.is_empty() {
                    self.open_shown = words.replace(&self.open_shown, &self.open_raw);
                }
            }
            StreamKind::Commit => {
                if !event.text.is_empty() || !self.open_shown.is_empty() {
                    words.replace(&self.open_shown, &event.text);
                }
                self.open_raw.clear();
                self.open_shown.clear();
            }
            StreamKind::Final => self.finished(&event.text, words, out),
            StreamKind::Error => {
                session.failed = true;
                notice(out, event.text, false);
                if self.phase == Phase::Transcribing {
                    self.phase = Phase::Idle;
                }
            }
        }
    }

    /// The program is done, after a stop or on its own.
    fn finished(&mut self, text: &str, words: &mut dyn MessageBox, out: &mut Vec<Do>) {
        let Some(session) = self.session.take() else { return };
        let recording = self.phase == Phase::Recording;
        self.pending.clear();
        self.stop_asked = false;
        self.want_mic = false;
        if self.settings.revises() {
            // Every finished sentence is committed; an open one stays as shown.
            self.open_raw.clear();
            self.open_shown.clear();
            if recording {
                out.push(Do::CloseMic);
                if !session.failed {
                    notice(
                        out,
                        "Live dictation stopped unexpectedly. Check Preferences → Voice input.".into(),
                        false,
                    );
                }
            }
            self.phase = Phase::Idle;
            if session.heard && !session.failed && self.settings.keep_loaded {
                self.arm(out);
            }
            return;
        }
        // The held-back words land here: add only what is not there yet. If the
        // model rewrote earlier text, adding nothing beats saying it twice.
        match text.strip_prefix(self.inserted.as_str()) {
            Some(rest) if !rest.is_empty() => words.append(rest),
            _ => {}
        }
        self.inserted.clear();
        if recording {
            out.push(Do::CloseMic);
        }
        self.phase = Phase::Idle;
        // Load the next one now, so the following click is instant.
        if session.heard && !session.failed {
            self.arm(out);
        }
    }
}

fn notice(out: &mut Vec<Do>, text: String, warning: bool) {
    out.push(Do::Notice(Notice { text, warning }));
}

#[cfg(test)]
mod tests;
