//! Read aloud: the agent's words as speech, with Kokoro.
//!
//! The window decides what is said and plays it
//! (`src/apps/agent/services/speech/read-aloud.ts`); this turns one sentence at
//! a time into sound. Kokoro runs in the user's own CrispASR, the program the
//! "On stop" and Phonon dictation already use, started as a server so the
//! model is loaded once. Aurora ships neither the program nor the voice.
//!
//! ## The voice folder
//!
//! ```text
//! kokoro/
//!   kokoro-82m-f16.gguf      the model (any .gguf directly in the folder)
//!   voices/heart.gguf …      one file per voice
//!   espeak/                  optional: espeak-ng.dll and espeak-ng-data
//! ```
//!
//! CrispASR needs eSpeak NG to turn words into sounds. The folder's own copy
//! wins; otherwise one installed in Windows is used.
//!
//! Measured 2026-12-22 (RTX 4070 Ti SUPER, f16): up in about 1.7 s with the
//! first sentence said unheard, then 0.4 s for 3 s of speech. A sentence comes
//! back whole; the model does not play while it generates.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use process_wrap::tokio::{ChildWrapper, CommandWrap};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// Longest wait for the program to listen.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// One sentence takes under a second; this only bounds a program that hangs.
const SPEAK_TIMEOUT: Duration = Duration::from_secs(60);
/// Quiet time after which the model leaves the graphics card.
const IDLE: Duration = Duration::from_secs(600);

/// Where the user keeps the program and the voice. Settings › Read aloud.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudConfig {
    /// `crispasr` itself, or the folder holding it. Shared with dictation.
    pub runtime_path: String,
    /// The folder described above.
    pub voice_folder: String,
}

/// What a setup check found.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadAloudValidation {
    pub ready: bool,
    pub message: String,
    /// The voices in the folder, by name.
    pub voices: Vec<String>,
}

/// Everything found on disk for a config.
struct Setup {
    program: PathBuf,
    model: PathBuf,
    voices_dir: PathBuf,
    voices: Vec<String>,
    espeak: Option<PathBuf>,
}

fn gguf_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        })
        .collect();
    files.sort();
    files
}

/// The folder holding the eSpeak NG library and its data.
fn espeak_folder(voice_folder: &Path) -> Option<PathBuf> {
    let mut places = vec![voice_folder.join("espeak")];
    if let Some(programs) = std::env::var_os("ProgramFiles") {
        places.push(PathBuf::from(programs).join("eSpeak NG"));
    }
    places
        .into_iter()
        .find(|place| place.join("espeak-ng-data").is_dir())
}

fn find_setup(config: &ReadAloudConfig) -> Result<Setup, String> {
    let program = crate::speech_stream::crispasr_executable(&config.runtime_path)
        .ok_or("Select the folder that contains crispasr.exe.")?;
    let folder = config.voice_folder.trim();
    if folder.is_empty() {
        return Err("Select the folder that holds the Kokoro model and its voices.".into());
    }
    let folder = PathBuf::from(folder);
    let model = gguf_files(&folder).into_iter().next().ok_or(
        "That folder has no Kokoro model. It needs the .gguf file, like kokoro-82m-f16.gguf.",
    )?;
    let voices_dir = folder.join("voices");
    let voices: Vec<String> = gguf_files(&voices_dir)
        .iter()
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect();
    if voices.is_empty() {
        return Err("The Kokoro folder has no voices. Put the voice files (.gguf) in a folder named voices inside it.".into());
    }
    let espeak = espeak_folder(&folder);
    if cfg!(target_os = "windows") && espeak.is_none() {
        return Err("Kokoro needs eSpeak NG to pronounce words. Install it, or put espeak-ng.dll and espeak-ng-data in a folder named espeak inside the Kokoro folder.".into());
    }
    Ok(Setup {
        program,
        model,
        voices_dir,
        voices,
        espeak,
    })
}

/// Check the setup without starting anything.
pub fn validate(config: &ReadAloudConfig) -> ReadAloudValidation {
    match find_setup(config) {
        Ok(setup) => ReadAloudValidation {
            ready: true,
            message: "Kokoro is ready.".into(),
            voices: setup.voices,
        },
        Err(message) => ReadAloudValidation {
            ready: false,
            message,
            voices: Vec::new(),
        },
    }
}

/// The running program with the model loaded.
struct Kokoro {
    config: ReadAloudConfig,
    child: Box<dyn ChildWrapper>,
    client: reqwest::Client,
    address: String,
    voices: Vec<String>,
    last_used: Instant,
}

/// Why a sentence was not said.
enum Failure {
    /// The program went away. Worth one more try with a new one.
    Gone(String),
    /// It answered, and the answer was no.
    Refused(String),
}

impl Failure {
    fn into_message(self) -> String {
        match self {
            Failure::Gone(message) | Failure::Refused(message) => message,
        }
    }
}

impl Kokoro {
    async fn start(config: &ReadAloudConfig) -> Result<Self, String> {
        let setup = find_setup(config)?;
        // Free now; the program binds it a moment later.
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|error| format!("No free port for the voice program: {error}"))?
            .port();
        let first_voice = format!("{}.gguf", setup.voices[0]);

        let mut wrapped = CommandWrap::with_new(&setup.program, |command| {
            command
                .args(["--server", "--backend", "kokoro", "-m"])
                .arg(&setup.model)
                .args([
                    "--voice",
                    &first_voice,
                    "--voice-dir",
                    ".",
                    "-l",
                    "en",
                    "--port",
                ])
                .arg(port.to_string())
                // It takes a voice by file name only, so it runs in their folder.
                .current_dir(&setup.voices_dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            if let Some(espeak) = &setup.espeak {
                let mut paths = vec![espeak.clone()];
                paths.extend(std::env::split_paths(
                    &std::env::var_os("PATH").unwrap_or_default(),
                ));
                if let Ok(joined) = std::env::join_paths(paths) {
                    command.env("PATH", joined);
                }
                command.env("CRISPASR_ESPEAK_DATA_PATH", espeak.join("espeak-ng-data"));
            }
        });
        // The job ends the program with Aurora, however Aurora ends.
        #[cfg(windows)]
        {
            use windows_pw::Win32::System::Threading::CREATE_NO_WINDOW;
            wrapped
                .wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW))
                .wrap(process_wrap::tokio::JobObject);
        }
        #[cfg(unix)]
        {
            wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
        }
        wrapped.wrap(process_wrap::tokio::KillOnDrop);
        let child = wrapped
            .spawn()
            .map_err(|error| format!("Could not start CrispASR: {error}"))?;

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(SPEAK_TIMEOUT)
            .build()
            .map_err(|error| format!("Could not talk to the voice program: {error}"))?;
        let mut kokoro = Self {
            config: config.clone(),
            child,
            client,
            address: format!("http://127.0.0.1:{port}"),
            voices: setup.voices,
            last_used: Instant::now(),
        };
        kokoro.wait_until_listening().await?;
        // The first sentence prepares the card and takes seconds; said unheard.
        let voice = kokoro.voices[0].clone();
        kokoro
            .say("Hello there.", &voice, 1.0)
            .await
            .map_err(Failure::into_message)?;
        Ok(kokoro)
    }

    async fn wait_until_listening(&mut self) -> Result<(), String> {
        let end = Instant::now() + START_TIMEOUT;
        while Instant::now() < end {
            if !self.is_running() {
                return Err("CrispASR closed while loading Kokoro. Check that this CrispASR is 0.8.53 or newer and that the model file is whole.".into());
            }
            if self
                .client
                .get(format!("{}/health", self.address))
                .send()
                .await
                .is_ok()
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err("Kokoro took too long to load.".into())
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn say(&mut self, text: &str, voice: &str, speed: f32) -> Result<Vec<u8>, Failure> {
        let body = serde_json::json!({
            "input": text,
            "voice": format!("{voice}.gguf"),
            "speed": speed,
            "response_format": "pcm",
        });
        let gone = |error: reqwest::Error| {
            Failure::Gone(format!("The voice program stopped answering: {error}"))
        };
        let reply = self
            .client
            .post(format!("{}/v1/audio/speech", self.address))
            .json(&body)
            .send()
            .await
            .map_err(gone)?;
        let status = reply.status();
        let sound = reply.bytes().await.map_err(gone)?;
        self.last_used = Instant::now();
        if !status.is_success() {
            let said: String = String::from_utf8_lossy(&sound).chars().take(300).collect();
            return Err(Failure::Refused(format!(
                "Kokoro answered with error {status}: {said}"
            )));
        }
        if sound.is_empty() {
            return Err(Failure::Refused(
                "Kokoro made no sound for that sentence.".into(),
            ));
        }
        Ok(sound.to_vec())
    }
}

/// One program for the whole app, used by one sentence at a time.
fn running() -> &'static Mutex<Option<Kokoro>> {
    static RUNNING: OnceLock<Mutex<Option<Kokoro>>> = OnceLock::new();
    RUNNING.get_or_init(|| Mutex::new(None))
}

/// `text` as 16-bit little-endian mono samples, 24,000 a second (Kokoro's own
/// rate, which `speech-player.ts` plays at). Starts the program when it is not
/// running, or runs with another setup.
pub async fn speak(
    config: &ReadAloudConfig,
    text: &str,
    voice: &str,
    speed: f32,
) -> Result<Vec<u8>, String> {
    let speed = if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let mut slot = running().lock().await;
    let usable = slot
        .as_mut()
        .is_some_and(|kokoro| kokoro.config == *config && kokoro.is_running());
    if !usable {
        *slot = None;
        *slot = Some(Kokoro::start(config).await?);
    }
    let kokoro = slot.as_mut().ok_or("Kokoro is not running.")?;
    if !kokoro.voices.iter().any(|name| name == voice) {
        return Err(format!(
            "There is no voice named \"{voice}\" in the Kokoro folder."
        ));
    }
    let sound = match kokoro.say(text, voice, speed).await {
        Err(Failure::Gone(reason)) => {
            crate::logging::log_warn("read_aloud", &format!("{reason}; starting Kokoro again"));
            *slot = None;
            let kokoro = slot.insert(Kokoro::start(config).await?);
            kokoro.say(text, voice, speed).await
        }
        answer => answer,
    };
    drop(slot);
    tokio::spawn(release_when_idle());
    sound.map_err(Failure::into_message)
}

/// Runs after every sentence; only the one after the last finds it idle.
async fn release_when_idle() {
    tokio::time::sleep(IDLE).await;
    let mut slot = running().lock().await;
    if slot
        .as_ref()
        .is_some_and(|kokoro| kokoro.last_used.elapsed() >= IDLE)
    {
        *slot = None;
    }
}

/// End the program and give the graphics card back.
pub async fn release() {
    *running().lock().await = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        dir
    }

    fn check(files: &[&str]) -> ReadAloudValidation {
        let dir = folder(files);
        validate(&ReadAloudConfig {
            runtime_path: dir.path().to_string_lossy().into(),
            voice_folder: dir.path().join("kokoro").to_string_lossy().into(),
        })
    }

    #[test]
    fn a_whole_folder_is_ready_and_names_its_voices() {
        let found = check(&[
            "crispasr.exe",
            "crispasr",
            "kokoro/kokoro-82m-f16.gguf",
            "kokoro/voices/heart.gguf",
            "kokoro/voices/bella.gguf",
            "kokoro/voices/notes.txt",
            "kokoro/espeak/espeak-ng-data/phontab",
        ]);
        assert!(found.ready, "{}", found.message);
        assert_eq!(found.voices, ["bella", "heart"]);
    }

    #[test]
    fn each_missing_part_is_named() {
        assert!(check(&["kokoro/a.gguf"]).message.contains("crispasr.exe"));
        assert!(
            check(&["crispasr.exe", "crispasr", "kokoro/voices/heart.gguf"])
                .message
                .contains("no Kokoro model")
        );
        assert!(check(&["crispasr.exe", "crispasr", "kokoro/a.gguf"])
            .message
            .contains("no voices"));
    }
}
