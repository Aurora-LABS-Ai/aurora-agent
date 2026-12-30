//! One copy a day of the settings database and `mcp.json`, in
//! `<data folder>\backups\settings\<day>\`, the last few days kept.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use chrono::NaiveDate;
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};

/// Days of copies kept, today's among them.
const KEPT: usize = 5;

/// Where the settings are and where their copies go.
#[derive(Clone, Debug)]
pub struct Places {
    pub database: PathBuf,
    pub backups: PathBuf,
}

impl Places {
    /// Under a data folder laid out as the engine lays it out.
    pub fn under(data_root: &Path) -> Self {
        Self {
            database: data_root.join("data").join("aurora.db"),
            backups: data_root.join("backups").join("settings"),
        }
    }

    /// This run's data folder: the one named for it, else the person's own.
    pub fn here() -> Option<Self> {
        Some(Self::under(&aurora_host::places::data_folder()?))
    }

    /// Make `day`'s copy, unless it is there. It appears whole or not at all.
    pub(crate) fn copy(&self, day: NaiveDate, mcp: &Path) -> Result<PathBuf, String> {
        // The window has a gate per host, and they share the folder being made.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        let done = self.backups.join(day.format("%Y-%m-%d").to_string());
        if done.is_dir() {
            return Ok(done);
        }
        let making = self.backups.join("making");
        // Left by a copy that failed part way; it is only ever ours.
        if making.exists() {
            fs::remove_dir_all(&making).map_err(said("clear the last try"))?;
        }
        fs::create_dir_all(&making).map_err(said("make the backup folder"))?;

        // Read only: the source is never written by the copy.
        let from = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(said("open the settings database"))?;
        let mut to = Connection::open(making.join("aurora.db")).map_err(said("start the copy"))?;
        Backup::new(&from, &mut to)
            .and_then(|backup| backup.run_to_completion(256, Duration::from_millis(5), None))
            .map_err(said("copy the settings database"))?;
        drop(to);
        if mcp.exists() {
            fs::copy(mcp, making.join("mcp.json")).map_err(said("copy mcp.json"))?;
        }
        fs::rename(&making, &done).map_err(said("finish the copy"))?;
        self.prune();
        Ok(done)
    }

    /// Keep the newest [`KEPT`] days. Only folders named as a day are ours to
    /// remove; one that will not go stays, and tomorrow tries again.
    fn prune(&self) {
        let Ok(entries) = fs::read_dir(&self.backups) else { return };
        let mut days: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| NaiveDate::parse_from_str(&e.file_name().to_string_lossy(), "%Y-%m-%d").is_ok())
            .map(|e| e.path())
            .collect();
        days.sort();
        let old = days.len().saturating_sub(KEPT);
        for day in days.into_iter().take(old) {
            let _ = fs::remove_dir_all(day);
        }
    }
}

fn said<E: std::fmt::Display>(doing: &'static str) -> impl Fn(E) -> String {
    move |error| format!("could not {doing}: {error}")
}
