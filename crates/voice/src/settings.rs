//! What Preferences → Voice input and Read aloud saved, read from the engine's
//! `get_app_settings` and `client_prefs_get`.

use serde_json::{json, Map, Value};

/// Today's key for the read-aloud preference.
pub const READ_ALOUD_PREFS: &str = "aurora-agent-window-read-aloud";

fn text(map: &Value, key: &str) -> String {
    map[key].as_str().unwrap_or_default().to_string()
}

fn or(value: String, fallback: &str) -> String {
    if value.is_empty() {
        fallback.to_string()
    } else {
        value
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeechSettings {
    /// The microphone button is shown.
    pub enabled: bool,
    /// Words appear while talking ("As I speak"), not after stopping.
    pub live: bool,
    pub runtime_path: String,
    pub model_path: String,
    pub engine: String,
    pub backend: String,
    pub device: String,
    pub threads: i64,
    pub language: String,
    pub live_engine: String,
    pub phonon_model: String,
    pub quantum_folder: String,
    pub quantum_language: String,
    pub keep_loaded: bool,
    pub r2t2_program: String,
    pub r2t2_model: String,
    pub library_path: String,
    pub live_backend: String,
    pub chunk_ms: i64,
    pub hold_back: i64,
    pub idle_seconds: i64,
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self::from_app(&Map::new())
    }
}

impl SpeechSettings {
    pub fn from_app(app: &Map<String, Value>) -> Self {
        let app = Value::Object(app.clone());
        let live = &app["speechLive"];
        let number = |value: &Value, fallback: i64, min: i64, max: i64| {
            value.as_f64().map_or(fallback, |n| (n.round() as i64).clamp(min, max))
        };
        let live_engine = match live["engine"].as_str() {
            Some("r2t2") => "r2t2",
            Some("quantum") => "quantum",
            _ => "phonon",
        };
        Self {
            enabled: app["speechEnabled"].as_bool().unwrap_or(false),
            live: app["speechMode"].as_str() == Some("live"),
            runtime_path: text(&app, "speechRuntimePath"),
            model_path: text(&app, "speechModelPath"),
            engine: or(text(&app, "speechEngine"), "crispasr-gguf"),
            backend: or(text(&app, "speechBackend"), "auto"),
            device: or(text(&app, "speechDevicePreference"), "auto"),
            threads: number(&app["speechThreads"], 4, 1, 32),
            language: or(text(&app, "speechLanguage"), "auto"),
            live_engine: live_engine.to_string(),
            phonon_model: text(live, "phononModelPath"),
            quantum_folder: text(live, "quantumFolder"),
            quantum_language: or(text(live, "quantumLanguage"), "en"),
            keep_loaded: live["keepLoaded"].as_bool().unwrap_or(true),
            r2t2_program: text(live, "runtimePath"),
            r2t2_model: text(live, "modelPath"),
            library_path: text(live, "libraryPath"),
            live_backend: or(text(live, "backend"), "auto"),
            chunk_ms: number(&live["chunkMs"], 320, 80, 2000),
            hold_back: number(&live["holdBack"], 2, 1, 16),
            idle_seconds: number(&live["idleSeconds"], 300, 0, 86_400),
        }
    }

    /// Phonon and Quantum Speech give the whole open sentence again on every
    /// step; R2T2 only ever adds words.
    pub fn revises(&self) -> bool {
        self.live && self.live_engine != "r2t2"
    }

    /// The `request` of `speech_validate_config`.
    pub fn runtime_request(&self, device: &str) -> Value {
        json!({
            "backend": self.backend,
            "devicePreference": device,
            "engine": self.engine,
            "modelPath": self.model_path,
            "nThreads": self.threads,
            "runtimePath": self.runtime_path,
        })
    }

    /// The `request` of `speech_transcribe_pcm`.
    pub fn transcribe_request(&self, audio: String) -> Value {
        let mut request = self.runtime_request(&self.device);
        request["audioPcmBase64"] = audio.into();
        request["language"] = self.language.clone().into();
        request
    }

    /// The `config` of `speech_stream_arm` (today's `toStreamConfig`).
    pub fn stream_config(&self) -> Value {
        let (runtime, model, backend) = match self.live_engine.as_str() {
            "phonon" => (&self.runtime_path, &self.phonon_model, self.live_backend.as_str()),
            "quantum" => (&self.library_path, &self.quantum_folder, "cpu"),
            _ => (&self.r2t2_program, &self.r2t2_model, self.live_backend.as_str()),
        };
        let mut config = json!({
            "engine": self.live_engine,
            "runtimePath": if self.live_engine == "quantum" { "" } else { runtime.as_str() },
            "modelPath": model,
            "backend": backend,
            "chunkMs": self.chunk_ms,
            "unfixedTokens": self.hold_back,
        });
        if self.live_engine == "quantum" {
            config["language"] = self.quantum_language.clone().into();
        }
        if self.live_engine == "r2t2" {
            if let Some(name) = language_name(&self.language) {
                config["language"] = name.into();
            }
            if !self.library_path.is_empty() {
                config["libraryPath"] = self.library_path.clone().into();
            }
        }
        config
    }

    /// What is missing before live dictation can start, in today's words.
    pub fn live_setup_problem(&self) -> Option<&'static str> {
        let blank = |value: &str| value.trim().is_empty();
        match self.live_engine.as_str() {
            "phonon" if blank(&self.runtime_path) || blank(&self.phonon_model) => {
                Some("Set up Phonon-2 in Preferences → Voice input first.")
            }
            "quantum" if blank(&self.quantum_folder) => {
                Some("Set up Quantum Speech in Preferences → Voice input first.")
            }
            "r2t2" if blank(&self.r2t2_program) || blank(&self.r2t2_model) => {
                Some("Set up live dictation in Preferences → Voice input first.")
            }
            _ => None,
        }
    }
}

/// The R2T2 model wants a language name; an unknown code is left out so it
/// detects the language itself.
fn language_name(code: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 30] = [
        ("ar", "Arabic"), ("cs", "Czech"), ("da", "Danish"), ("de", "German"),
        ("el", "Greek"), ("en", "English"), ("es", "Spanish"), ("fa", "Persian"),
        ("fi", "Finnish"), ("fil", "Filipino"), ("fr", "French"), ("hi", "Hindi"),
        ("hu", "Hungarian"), ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"),
        ("ko", "Korean"), ("mk", "Macedonian"), ("ms", "Malay"), ("nl", "Dutch"),
        ("pl", "Polish"), ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"),
        ("sv", "Swedish"), ("th", "Thai"), ("tr", "Turkish"), ("vi", "Vietnamese"),
        ("yue", "Cantonese"), ("zh", "Chinese"),
    ];
    let code = code.trim().to_lowercase();
    NAMES.iter().find(|(c, _)| *c == code).map(|(_, name)| *name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadAloudSettings {
    pub enabled: bool,
    pub voice_folder: String,
    pub voice: String,
    pub speed: f64,
    /// Kokoro runs on the CrispASR dictation uses.
    pub runtime_path: String,
}

impl ReadAloudSettings {
    /// `saved` is today's stored preference, a JSON text with a `state` part.
    pub fn from_saved(saved: Option<&str>, speech: &SpeechSettings) -> Self {
        let state = saved
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .map_or(Value::Null, |value| value["state"].clone());
        Self {
            enabled: state["enabled"].as_bool().unwrap_or(false),
            voice_folder: text(&state, "voiceFolder"),
            voice: or(text(&state, "voice"), "heart"),
            speed: state["speed"].as_f64().unwrap_or(1.0),
            runtime_path: speech.runtime_path.clone(),
        }
    }

    /// The arguments of `read_aloud_speak` for one sentence.
    pub fn speak_args(&self, text: &str) -> Value {
        json!({
            "config": { "runtimePath": self.runtime_path, "voiceFolder": self.voice_folder },
            "text": text,
            "voice": self.voice,
            "speed": self.speed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn phonon_takes_the_on_stop_runtime_and_its_own_model() {
        let s = SpeechSettings::from_app(&app(json!({
            "speechEnabled": true, "speechMode": "live", "speechRuntimePath": "C:/made-up/crisp",
            "speechLive": { "phononModelPath": "C:/made-up/p.gguf", "chunkMs": 9 },
        })));
        assert!(s.revises());
        assert_eq!(s.live_setup_problem(), None);
        let config = s.stream_config();
        assert_eq!(config["engine"], "phonon");
        assert_eq!(config["runtimePath"], "C:/made-up/crisp");
        assert_eq!(config["chunkMs"], 80);
        assert!(config.get("language").is_none());
    }

    #[test]
    fn r2t2_names_the_language_and_quantum_takes_only_its_folder() {
        let mut s = SpeechSettings::from_app(&app(json!({
            "speechLanguage": "hi", "speechMode": "live",
            "speechLive": { "engine": "r2t2", "quantumFolder": "C:/made-up/q" },
        })));
        assert_eq!(s.stream_config()["language"], "Hindi");
        assert!(!s.revises());
        assert!(s.live_setup_problem().is_some());
        s.live_engine = "quantum".into();
        let config = s.stream_config();
        assert_eq!((config["runtimePath"].as_str(), config["backend"].as_str()), (Some(""), Some("cpu")));
        assert_eq!(config["language"], "en");
    }

    #[test]
    fn read_aloud_is_off_until_saved_on() {
        let speech = SpeechSettings::default();
        assert!(!ReadAloudSettings::from_saved(None, &speech).enabled);
        let saved = r#"{"state":{"enabled":true,"voice":"","speed":1.2},"version":0}"#;
        let s = ReadAloudSettings::from_saved(Some(saved), &speech);
        assert!(s.enabled);
        assert_eq!((s.voice.as_str(), s.speed), ("heart", 1.2));
    }
}
