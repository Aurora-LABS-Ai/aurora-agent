//! The Quantum Speech engine: Aurora's own dictation program, on the processor.
//!
//! The program is `crates/quantum-speech`, copied from Agent Studio and shipped
//! beside `aurora.exe` like ripgrep (`pnpm speech:build` builds it). It is
//! opt-in and Aurora ships no language files: the user puts them in one folder
//! and picks a language in Preferences › Voice input.
//!
//! A language file is named for the languages it holds, `en-ru-uk.tzf`, so the
//! picked language says which file to open ([`model_for`]).

mod gate;
mod listen;

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::BufReader;
use tokio::process::Command;

pub use listen::{listen, Update};

use super::{base_command, StreamConfig, StreamValidation};

/// Loading takes about 0.2 s; this only bounds a program that hangs.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

/// The language file in `folder` that holds `language`, a code such as `en`.
/// With several, the first by name.
pub fn model_for(folder: &str, language: &str) -> Option<PathBuf> {
    let folder = folder.trim();
    let language = language.trim();
    if folder.is_empty() || language.is_empty() {
        return None;
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && holds(path, language))
        .collect();
    files.sort();
    files.into_iter().next()
}

fn holds(path: &Path, language: &str) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("tzf"))
        && path
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.split('-').any(|code| code.eq_ignore_ascii_case(language)))
}

/// Half the processor's threads, at most six: enough to read the open sentence
/// several times a second while the rest of the machine keeps its share.
fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    (all / 2).clamp(1, 6)
}

/// The program is compiled for AVX2 and FMA and would die on its first
/// instruction without them.
#[cfg(target_arch = "x86_64")]
fn processor_can_run_it() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

#[cfg(not(target_arch = "x86_64"))]
fn processor_can_run_it() -> bool {
    false
}

/// The program and the language file, or what is missing in words for the user.
fn locate(config: &StreamConfig) -> Result<(PathBuf, PathBuf, String), StreamValidation> {
    let missing = |runtime_ok: bool, message: &str| StreamValidation {
        ready: false,
        runtime_ok,
        model_ok: false,
        executable_path: None,
        missing_libraries: Vec::new(),
        message: message.to_string(),
    };
    if !processor_can_run_it() {
        return Err(missing(
            false,
            "Quantum Speech needs a processor with AVX2, found in most PCs since 2013. Pick another model.",
        ));
    }
    let Some(program) = crate::sidecar::quantum_speech() else {
        return Err(missing(
            false,
            "Quantum Speech is missing from this copy of Aurora. Reinstall Aurora, or run `pnpm speech:build` when building it yourself.",
        ));
    };
    if config.model_path.trim().is_empty() {
        return Err(missing(true, "Select the folder that holds your language files (.tzf)."));
    }
    let language = config.language.clone().unwrap_or_default();
    match model_for(&config.model_path, &language) {
        Some(model) => Ok((program, model, language)),
        None => Err(missing(
            true,
            &format!(
                "No language file for \"{language}\" in that folder. Its name must contain the \
                 language code, like {language}.tzf, and it must be unzipped."
            ),
        )),
    }
}

/// The command for a recording, ready to spawn.
pub fn command(config: &StreamConfig) -> Result<Command, String> {
    let (program, model, language) = locate(config).map_err(|problem| problem.message)?;
    let mut command = base_command(&program, None);
    command.arg(model).arg(language).arg(threads().to_string());
    // It reports its problems on stdout; an unread pipe could fill up.
    command.stderr(std::process::Stdio::null());
    Ok(command)
}

/// Check the setup by loading the language file for real. That takes a fraction
/// of a second and is the only way to know the program can read this one.
pub async fn validate(config: &StreamConfig) -> StreamValidation {
    let (_, model, _) = match locate(config) {
        Ok(found) => found,
        Err(problem) => return problem,
    };
    let loaded = tokio::time::timeout(CHECK_TIMEOUT, load_once(config))
        .await
        .unwrap_or_else(|_| Err("The speech program did not answer.".to_string()));
    let name = model.file_name().unwrap_or_default().to_string_lossy();
    StreamValidation {
        ready: loaded.is_ok(),
        runtime_ok: true,
        model_ok: loaded.is_ok(),
        executable_path: Some(model.to_string_lossy().to_string()),
        missing_libraries: Vec::new(),
        message: match loaded {
            Ok(()) => "Live dictation is ready.".to_string(),
            Err(reason) => format!("{name} could not be used. {reason}"),
        },
    }
}

async fn load_once(config: &StreamConfig) -> Result<(), String> {
    let mut child = command(config)?
        .spawn()
        .map_err(|error| format!("Could not start the speech program: {error}"))?;
    let output = child
        .stdout
        .take()
        .ok_or_else(|| "The speech program produced no output.".to_string())?;
    // `kill_on_drop` ends the program when `child` goes out of scope.
    listen::wait_until_ready(BufReader::new(output)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picked_language_finds_its_file() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["en-ru-uk.tzf", "hi-mr-ur.tzf", "bn.tzf", "bn.tzf.gz", "silero_vad.onnx"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let folder = dir.path().to_string_lossy().to_string();
        let found = |language: &str| {
            model_for(&folder, language).map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        };
        assert_eq!(found("en").as_deref(), Some("en-ru-uk.tzf"));
        assert_eq!(found("ur").as_deref(), Some("hi-mr-ur.tzf"));
        assert_eq!(found("bn").as_deref(), Some("bn.tzf"));
        // A code must match whole: "r" is not Russian, and there is no French.
        assert_eq!(found("r"), None);
        assert_eq!(found("fr"), None);
        assert_eq!(found(""), None);
        assert_eq!(model_for("", "en"), None);
        assert_eq!(model_for("Z:/nope", "en"), None);
    }
}
