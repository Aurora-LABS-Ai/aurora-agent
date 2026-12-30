//! Voice for the window: the engine's speech functions under the command names
//! of the desktop build (`engine/src/commands/speech*.rs`, `read_aloud.rs`).
//!
//! Nothing here runs on its own: a program is started only by a call, and the
//! message box calls only after the person pressed the microphone or switched
//! read aloud on. [`shutdown`] ends every one of them when the window closes.
//!
//! Uses only `aurora_lib` and the crates the engine already has, so
//! `tests/speech_commands.rs` can compile it on its own.

use aurora_lib::native::{self, Events};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};

/// One argument by name, as whatever the function it goes to takes.
macro_rules! argument {
    ($args:expr, $name:literal) => {
        serde_json::from_value($args[$name].clone())
            .map_err(|error| format!("`{}` is not right: {error}", $name))?
    };
}

macro_rules! answer {
    ($value:expr) => {
        serde_json::to_value($value).map_err(|error| error.to_string())
    };
}

/// May start the person's speech program.
pub const STARTS: &[&str] = &[
    "speech_validate_config",
    "speech_transcribe_pcm",
    "speech_stream_validate",
    "speech_stream_arm",
    "read_aloud_speak",
];
/// Feeds a program that is already running.
pub const FEEDS: &[&str] = &["speech_stream_write"];
/// Ends a recording or a program.
pub const ENDS: &[&str] =
    &["speech_stream_stop", "speech_stream_cancel", "speech_stream_shutdown", "read_aloud_release"];
/// Only looks at files.
pub const READS: &[&str] = &["read_aloud_validate"];

pub fn handles(command: &str) -> bool {
    [STARTS, FEEDS, ENDS, READS].iter().any(|list| list.contains(&command))
}

/// Run one of the commands. Call it on the engine's runtime: a dictation
/// program's words are read on tasks started here and sent as `events`.
pub async fn run(command: &str, args: Value, events: Events) -> Result<Value, String> {
    match command {
        "speech_validate_config" => {
            answer!(native::speech_validate(&argument!(args, "request")).await)
        }
        "speech_transcribe_pcm" => {
            answer!(native::speech_transcribe(argument!(args, "request")).await?)
        }
        "speech_stream_validate" => {
            answer!(native::speech_stream_validate(&argument!(args, "config")).await)
        }
        "speech_stream_arm" => {
            answer!(native::speech_arm(events, argument!(args, "config")).await?)
        }
        "speech_stream_write" => {
            let id: String = argument!(args, "sessionId");
            let pcm = STANDARD
                .decode(args["pcmBase64"].as_str().unwrap_or_default())
                .map_err(|error| format!("The captured audio could not be read: {error}"))?;
            if pcm.len() % 4 != 0 {
                return Err("The captured audio is not whole 32-bit samples.".to_string());
            }
            if !pcm.is_empty() {
                native::speech_write(&id, &pcm).await?;
            }
            Ok(Value::Null)
        }
        "speech_stream_stop" => {
            let id: String = argument!(args, "sessionId");
            native::speech_stop(&id).await?;
            Ok(Value::Null)
        }
        "speech_stream_cancel" => {
            let id: String = argument!(args, "sessionId");
            native::speech_cancel(&id).await?;
            Ok(Value::Null)
        }
        "speech_stream_shutdown" => {
            native::speech_shutdown().await;
            Ok(Value::Null)
        }
        "read_aloud_validate" => {
            let config = argument!(args, "config");
            let checked = tokio::task::spawn_blocking(move || native::read_aloud_validate(&config))
                .await
                .map_err(|error| format!("The check did not finish: {error}"))?;
            answer!(checked)
        }
        // The samples as base64: the window has no raw answers.
        "read_aloud_speak" => {
            let config = argument!(args, "config");
            let text: String = argument!(args, "text");
            let voice: String = argument!(args, "voice");
            let speed: f32 = argument!(args, "speed");
            let pcm = native::read_aloud_speak(&config, &text, &voice, speed).await?;
            Ok(json!({ "pcm": STANDARD.encode(pcm) }))
        }
        "read_aloud_release" => {
            native::read_aloud_release().await;
            Ok(Value::Null)
        }
        _ => Err(format!("`{command}` is not a speech command.")),
    }
}

/// The window closes: no speech program is left behind.
pub async fn shutdown() {
    native::speech_shutdown().await;
    // A sentence still loading Kokoro holds it for up to its start time: do not
    // hold the close for that. Its job object ends it with the process.
    let wait = std::time::Duration::from_secs(2);
    if tokio::time::timeout(wait, native::read_aloud_release()).await.is_err() {
        native::log_warn("native-window", "read aloud was still loading at close");
    }
}
