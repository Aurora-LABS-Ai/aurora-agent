//! Lines the window adds to a log: warnings and what a crash leaves behind.
//! The engine writes `aurora.log`; a sample run has nothing to do with it, so
//! it writes beside the native window's own settings.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::look;

static SAMPLE: AtomicBool = AtomicBool::new(false);

/// Call first thing.
pub fn use_sample_log(sample: bool) {
    SAMPLE.store(sample, Ordering::Relaxed);
}

/// A warning, on the console and in the log.
pub fn warn(message: &str) {
    eprintln!("aurora-window: {message}");
    // Cut short: an error from outside can carry a whole request back.
    append("WARN", &message.chars().take(200).collect::<String>());
}

pub fn append(level: &str, words: &str) {
    let line = format!(
        "[{}] [{level}] [native-window] {words}\n",
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
    let Some(path) = file() else {
        return;
    };
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        eprintln!("aurora-window: the log was not written: {error}");
    }
}

fn file() -> Option<PathBuf> {
    let sample = SAMPLE.load(Ordering::Relaxed);
    let folder = if sample {
        look::folder()?
    } else {
        // Where the engine writes it too: a run on other data (`--data`) leaves
        // nothing in the person's own log.
        aurora_host::places::data_folder()?.join("logs")
    };
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder.join(if sample { "crash.log" } else { "aurora.log" }))
}
