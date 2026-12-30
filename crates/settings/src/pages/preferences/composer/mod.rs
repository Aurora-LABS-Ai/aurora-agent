//! Preferences → Composer: where the model picker sits, voice input, read
//! aloud, prompt refine, the composer assists, typing help and starter rows.
//!
//! Today's window keeps the typing and starter row switches in its own browser
//! storage, out of this window's reach, so this window keeps its own copy
//! under the same names: what was chosen there does not carry over.

mod check;
mod hear;
mod refine;
mod typing;
mod voice;

use std::cell::RefCell;
use std::rc::Rc;

use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::json;

use super::Preferences;
use crate::pages::model_options;
use crate::block::{setting, Block};
use crate::commands::{self, RefineValidation};
use crate::controls::{self, BoundField, BoundNumber, BoundSelect, Pick};
use crate::store::{Loc, Store, READ_ALOUD_PREFS, REFINE_PREFS, THEME_PREFS};

const TAB: &str = "composer";

const PICKER_POSITION: Loc = Loc::Pref(THEME_PREFS, "modelSelectorPosition");

const SPEECH_ON: Loc = Loc::App("speechEnabled");
const SPEECH_MODE: Loc = Loc::App("speechMode");
const RUNTIME: Loc = Loc::App("speechRuntimePath");
const BATCH_MODEL: Loc = Loc::App("speechModelPath");
const FAMILY: Loc = Loc::App("speechBackend");
const THREADS: Loc = Loc::App("speechThreads");
const LANGUAGE: Loc = Loc::App("speechLanguage");
const DEVICE: Loc = Loc::App("speechDevicePreference");

fn live(field: &'static str) -> Loc {
    Loc::Part("speechLive", vec![field])
}

const READ_ON: Loc = Loc::Pref(READ_ALOUD_PREFS, "enabled");
const VOICE_FOLDER: Loc = Loc::Pref(READ_ALOUD_PREFS, "voiceFolder");
const VOICE: Loc = Loc::Pref(READ_ALOUD_PREFS, "voice");
const SPEED: Loc = Loc::Pref(READ_ALOUD_PREFS, "speed");

const REFINE_ON: Loc = Loc::Pref(REFINE_PREFS, "enabled");
const REFINE_MODEL: Loc = Loc::Pref(REFINE_PREFS, "refineModel");
pub(super) const LLAMA_DIR: Loc = Loc::Pref(REFINE_PREFS, "llamaDir");
pub(super) const GGUF: Loc = Loc::Pref(REFINE_PREFS, "modelPath");
const CHAT_FORMAT: Loc = Loc::Pref(REFINE_PREFS, "chatFormat");
const REFINE_DEVICE: Loc = Loc::Pref(REFINE_PREFS, "device");
const POLISH: Loc = Loc::Pref(REFINE_PREFS, "dictationCleanupEnabled");
const SUGGEST: Loc = Loc::Pref(REFINE_PREFS, "replySuggestionsEnabled");
const SUGGEST_MODEL: Loc = Loc::Pref(REFINE_PREFS, "replySuggestModel");

pub(super) const CHAT_FORMATS: [(&str, &str); 5] = [
    ("auto", "Auto (detect from model)"),
    ("model-template", "Model's own template"),
    ("chatml", "ChatML"),
    ("chatml-no-think", "ChatML, skip thinking"),
    ("raw", "Raw completion"),
];

pub(super) const CHAT_FORMAT_HINT: &str = "Change it only if the answers come back garbled.";

pub(super) fn chat_format(saved: &str) -> &'static str {
    CHAT_FORMATS
        .iter()
        .map(|(value, _)| *value)
        .find(|value| *value == saved)
        .unwrap_or("auto")
}

pub(super) fn choices(options: &[(&'static str, &'static str)]) -> Vec<ui::Choice> {
    options
        .iter()
        .map(|(value, label)| ui::Choice::new(*value, *label))
        .collect()
}

const ENGINES: [(&str, &str, &str); 3] = [
    ("phonon", "Phonon-2", "English · CrispASR"),
    ("quantum", "Quantum Speech", "processor"),
    ("r2t2", "Confucius4-R2T2", "audio.cpp"),
];

const QUANTUM_LANGUAGES: [(&str, &str); 7] = [
    ("en", "English"),
    ("bn", "Bangla"),
    ("hi", "Hindi"),
    ("ur", "Urdu"),
    ("mr", "Marathi"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
];

const LANGUAGES: [(&str, &str); 7] = [
    ("auto", "Auto"),
    ("en", "English"),
    ("zh", "Chinese"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("ja", "Japanese"),
];

const FAMILIES: [(&str, &str); 8] = [
    ("auto", "Auto"),
    ("qwen3", "Qwen3 ASR"),
    ("whisper", "Whisper"),
    ("parakeet", "Parakeet"),
    ("canary", "Canary"),
    ("canary-ctc", "Canary CTC"),
    ("fastconformer-ctc", "FastConformer CTC"),
    ("wav2vec2", "Wav2Vec2"),
];

fn engine(store: &Store) -> &'static str {
    match store.text(&live("engine")).as_str() {
        "r2t2" => "r2t2",
        "quantum" => "quantum",
        _ => "phonon",
    }
}

/// Which program's choice of device `speechLive.backend` stands for.
fn live_device(backend: &str) -> &'static str {
    match backend {
        "cuda" => "gpu",
        "cpu" => "cpu",
        _ => "auto",
    }
}

fn or<'a>(saved: &'a str, fallback: &'a str) -> &'a str {
    if saved.is_empty() {
        fallback
    } else {
        saved
    }
}

/// "heart" → "Heart".
fn voice_name(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What Kokoro's own voices are; any other file is shown by its name alone.
fn voice_about(name: &str) -> &'static str {
    match name {
        "heart" | "bella" | "sarah" => "American woman",
        "nicole" => "American woman, whispering",
        "michael" | "fenrir" | "puck" => "American man",
        "emma" => "British woman",
        "george" => "British man",
        _ => "",
    }
}

fn refine_paths_set(store: &Store) -> bool {
    !store.text(&LLAMA_DIR).trim().is_empty() && !store.text(&GGUF).trim().is_empty()
}

fn number(
    store: &Entity<Store>,
    loc: Loc,
    fallback: i64,
    (low, high): (i64, i64),
    // How many saved units make one shown unit.
    unit: i64,
    window: &mut Window,
    cx: &mut Context<Preferences>,
) -> BoundNumber {
    let read = loc.clone();
    BoundNumber::new(
        store,
        move |s| {
            let saved = s.number(&read, (fallback * unit) as f64).round() as i64;
            (saved / unit).to_string()
        },
        move |typed| (loc.clone(), json!(typed.clamp(low, high) * unit)),
        window,
        cx,
    )
}

fn fixed_select(
    store: &Entity<Store>,
    loc: Loc,
    options: Vec<ui::Choice>,
    fallback: &'static str,
    window: &mut Window,
    cx: &mut Context<Preferences>,
) -> BoundSelect {
    let (read, write) = (loc.clone(), loc);
    BoundSelect::new(
        store,
        false,
        move |s| {
            let saved = s.text(&read);
            (options.clone(), or(&saved, fallback).to_string())
        },
        move |value| vec![(write.clone(), json!(value))],
        window,
        cx,
    )
}

fn model_select(
    store: &Entity<Store>,
    loc: Loc,
    window: &mut Window,
    cx: &mut Context<Preferences>,
) -> BoundSelect {
    let (read, write) = (loc.clone(), loc);
    BoundSelect::new(
        store,
        true,
        move |s| {
            let chosen = s.text(&read);
            (
                model_options(s, "Local model", "llama.cpp", &chosen),
                chosen,
            )
        },
        move |value| vec![(write.clone(), json!(value))],
        window,
        cx,
    )
}

pub(super) struct Composer {
    fields: Vec<BoundField>,
    numbers: Vec<BoundNumber>,
    selects: Vec<BoundSelect>,
    checked: Option<Result<RefineValidation, String>>,
    checking: bool,
    speech_check: check::Check,
    voice_check: check::Check,
    /// The voices of the folder last checked, which the picker lists.
    voices: Rc<RefCell<Vec<String>>>,
    voice: BoundSelect,
    hear: hear::Hear,
}

// Indexes into `fields`, `numbers` and `selects`, in the order they are made.
const F_RUNTIME: usize = 0;
const F_PHONON: usize = 1;
const F_QUANTUM: usize = 2;
const F_PROGRAM: usize = 3;
const F_LIVE_MODEL: usize = 4;
const F_CUDA: usize = 5;
const F_BATCH_MODEL: usize = 6;
const F_READ_RUNTIME: usize = 7;
const F_VOICE_FOLDER: usize = 8;
const F_LLAMA: usize = 9;
const F_GGUF: usize = 10;
const N_THREADS: usize = 0;
const N_HOLD: usize = 1;
const N_CHUNK: usize = 2;
const N_IDLE: usize = 3;
const S_ENGINE: usize = 0;
const S_QUANTUM_LANGUAGE: usize = 1;
const S_LANGUAGE: usize = 2;
const S_FAMILY: usize = 3;
const S_FORMAT: usize = 4;
const S_REFINE_MODEL: usize = 5;
const S_SUGGEST_MODEL: usize = 6;
const S_STARTER_MODEL: usize = 7;

impl Composer {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Preferences>) -> Self {
        let fields = [
            (RUNTIME, "…\\crispasr"),
            (live("phononModelPath"), "…\\phonon2-q8_0.gguf"),
            (live("quantumFolder"), "…\\speech-models"),
            (live("runtimePath"), "…\\bin\\audiocpp_cli.exe"),
            (live("modelPath"), "…\\r2t2-q8_0.gguf"),
            (live("libraryPath"), "…\\CUDA\\v13.2\\bin\\x64"),
            (BATCH_MODEL, "…\\model.gguf"),
            (RUNTIME, "…\\crispasr"),
            (VOICE_FOLDER, "…\\kokoro"),
            (LLAMA_DIR, "E:\\llama-bin\\llama-bXXXX-bin-win-cuda-x64"),
            (GGUF, "…\\qwen2.5-0.5b-instruct.gguf"),
        ]
        .map(|(loc, placeholder)| BoundField::new(store, loc, placeholder, false, window, cx))
        .into();
        let numbers = vec![
            number(store, THREADS, 4, (1, 32), 1, window, cx),
            number(store, live("holdBack"), 2, (1, 16), 1, window, cx),
            number(store, live("chunkMs"), 320, (80, 2000), 1, window, cx),
            number(store, live("idleSeconds"), 5, (0, 1440), 60, window, cx),
        ];
        let engines = ENGINES
            .iter()
            .map(|(value, label, meta)| ui::Choice::new(*value, *label).meta(*meta))
            .collect();
        let selects = vec![
            fixed_select(store, live("engine"), engines, "phonon", window, cx),
            fixed_select(
                store,
                live("quantumLanguage"),
                choices(&QUANTUM_LANGUAGES),
                "en",
                window,
                cx,
            ),
            fixed_select(store, LANGUAGE, choices(&LANGUAGES), "auto", window, cx),
            fixed_select(store, FAMILY, choices(&FAMILIES), "auto", window, cx),
            fixed_select(store, CHAT_FORMAT, choices(&CHAT_FORMATS), "auto", window, cx),
            model_select(store, REFINE_MODEL, window, cx),
            model_select(store, SUGGEST_MODEL, window, cx),
            typing::starter_model_select(store, window, cx),
        ];
        let voices = Rc::new(RefCell::new(Vec::<String>::new()));
        let listed = voices.clone();
        let voice = BoundSelect::new(
            store,
            false,
            move |s| {
                let choices = listed
                    .borrow()
                    .iter()
                    .map(|name| ui::Choice::new(name.clone(), voice_name(name)).meta(voice_about(name)))
                    .collect();
                let saved = s.text(&VOICE);
                (choices, or(&saved, "heart").to_string())
            },
            |value| vec![(VOICE, json!(value))],
            window,
            cx,
        );
        Self {
            fields,
            numbers,
            selects,
            checked: None,
            checking: false,
            speech_check: Default::default(),
            voice_check: Default::default(),
            voices,
            voice,
            hear: Default::default(),
        }
    }

    fn check_mut(&mut self, about: check::About) -> &mut check::Check {
        match about {
            check::About::Speech => &mut self.speech_check,
            check::About::Voice => &mut self.voice_check,
        }
    }

    fn set_voices(&self, voices: Vec<String>) {
        *self.voices.borrow_mut() = voices;
    }

    pub fn sync(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) {
        for field in &self.fields {
            field.sync(store, window, cx);
        }
        for number in &self.numbers {
            number.sync(store, window, cx);
        }
        for select in &mut self.selects {
            select.sync(store, window, cx);
        }
        self.voice.sync(store, window, cx);
    }

    fn validate(&mut self, store: &Entity<Store>, cx: &mut Context<Preferences>) {
        let s = store.read(cx);
        let host = s.host.clone();
        let device = or(&s.text(&REFINE_DEVICE), "gpu").to_string();
        let format = chat_format(&s.text(&CHAT_FORMAT));
        let (dir, model) = (s.text(&LLAMA_DIR), s.text(&GGUF));
        self.checking = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let found = commands::validate_refine(&*host, &dir, &model, &device, format).await;
            let _ = this.update(cx, |this: &mut Preferences, cx| {
                this.composer.checking = false;
                this.composer.checked = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    fn path(
        &self,
        store: &Entity<Store>,
        field: usize,
        id: &'static str,
        pick: Pick,
        title: &'static str,
        loc: Loc,
        disabled: bool,
        cx: &App,
    ) -> Div {
        controls::path_row(
            &self.fields[field],
            controls::browse(store, id, pick, title, loc, cx),
            disabled,
            cx,
        )
    }

    pub fn blocks(
        &mut self,
        store: &Entity<Store>,
        cx: &mut Context<Preferences>,
    ) -> Vec<Block> {
        let s = store.read(cx);
        if !s.loaded() {
            return Vec::new();
        }
        let mut blocks = Vec::new();
        if s.prefs_loaded() {
            blocks.push(self.controls_block(store, cx));
        }
        blocks.push(self.voice_block(store, cx));
        if store.read(cx).prefs_loaded() {
            blocks.push(self.read_aloud_block(store, cx));
            blocks.push(self.refine_block(store, cx));
            blocks.push(self.assists_block(store, cx));
            blocks.push(self.typing_block(store, cx));
            blocks.push(self.starters_block(store, cx));
        }
        blocks
    }

    fn controls_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let at = or(&s.text(&PICKER_POSITION), "bottom").to_string();
        let problem = s.failure(&[PICKER_POSITION]);
        Block::new("Controls")
            .tab(TAB)
            .row(
                setting("Model selector position")
                    .words("composer picker")
                    .control(controls::choice(
                        store,
                        "picker-position",
                        "Model selector position",
                        &[("top", "Top"), ("bottom", "Bottom")],
                        &at,
                        locked.is_some(),
                        |v| vec![(PICKER_POSITION, json!(v))],
                    ))
                    .locked(locked)
                    .problem(problem),
                cx,
            )
    }
}
