//! When the native window may save, and what.
//!
//! Today's Aurora keeps its settings in memory and writes them back, so two
//! windows saving at once would undo each other. A save therefore goes through
//! only while today's Aurora is not running (asked again for every save), only
//! for a named command, and only after a copy of the settings database and
//! `mcp.json` has been made that day.

mod accounts;
mod backup;
mod windows;
mod writes;

pub use windows::other_aurora_window;

pub use accounts::ACCOUNT_WRITES;
pub use backup::Places;
pub use writes::WRITES;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use aurora_host::{async_trait, Host};
use chrono::{Local, NaiveDate};
use serde_json::Value;

/// Said by the page's band, and by a save, while today's Aurora runs.
pub const CLOSE_THE_OTHER: &str = "Close the other Aurora to change settings here.";
/// A command that is neither a read the window named nor one of [`WRITES`].
pub const REFUSED: &str = "This is switched off in this window.";

/// The name today's Aurora holds while its window program runs
/// (`engine/src/cli_delegate/presence.rs`; the `aurora mcp` and `aurora
/// agent` helpers only ask for it, they never hold it).
const PRESENCE_KEY: &str = "aurora-ide-v1";

/// Set while this program holds that name itself: the native window does so
/// while a task sent from outside is running in it
/// (`cli_delegate/outside.rs`).
static NAME_IS_OURS: AtomicBool = AtomicBool::new(false);

/// The native window took the name, or let it go.
pub fn name_is_ours(yes: bool) {
    NAME_IS_OURS.store(yes, Ordering::SeqCst);
}

/// Whether today's Aurora is running. Asking takes the name for an instant and
/// lets it go. "Cannot tell" counts as running: nothing is saved.
///
/// While this program holds the name, the name says nothing: today's Aurora
/// started after it holds nothing. It is then known by its windows.
pub fn today_is_running() -> bool {
    if NAME_IS_OURS.load(Ordering::SeqCst) {
        return other_aurora_window();
    }
    match single_instance::SingleInstance::new(PRESENCE_KEY) {
        Ok(instance) => !instance.is_single(),
        Err(_) => true,
    }
}

type Running = Arc<dyn Fn() -> bool + Send + Sync>;
type Today = Arc<dyn Fn() -> NaiveDate + Send + Sync>;

/// What happens to a command that is not one of [`WRITES`].
enum Others {
    /// A page that only shows and saves: what it reads passes, the rest is
    /// refused.
    Only(&'static [&'static str]),
    /// A host that also sends and runs things (the message box's): the rest
    /// passes to the host inside, whose own list says what that may be.
    Pass,
}

/// A [`Host`] the Settings, Providers and Plugins pages, or the message box,
/// can save through.
pub struct SaveGate {
    inner: Arc<dyn Host>,
    others: Others,
    places: Places,
    running: Running,
    today: Today,
    /// The day a copy was last made, so it is made once.
    copied: Mutex<Option<NaiveDate>>,
}

impl SaveGate {
    /// For a page: `reads` pass, [`WRITES`] pass when saving is allowed,
    /// everything else is refused.
    pub fn new(inner: Arc<dyn Host>, reads: &'static [&'static str], places: Places) -> Self {
        Self::with(inner, Others::Only(reads), places)
    }

    /// Around a host that sends: [`WRITES`] are held to the same rules, every
    /// other command goes to `inner` as it is. `inner` must be a list of its
    /// own of what may run.
    pub fn beside(inner: Arc<dyn Host>, places: Places) -> Self {
        Self::with(inner, Others::Pass, places)
    }

    fn with(inner: Arc<dyn Host>, others: Others, places: Places) -> Self {
        Self {
            inner,
            others,
            places,
            running: Arc::new(today_is_running),
            today: Arc::new(|| Local::now().date_naive()),
            copied: Mutex::new(None),
        }
    }

    /// For tests: who says whether today's Aurora runs, and what day it is.
    #[doc(hidden)]
    pub fn with_clock(
        mut self,
        running: impl Fn() -> bool + Send + Sync + 'static,
        today: impl Fn() -> NaiveDate + Send + Sync + 'static,
    ) -> Self {
        self.running = Arc::new(running);
        self.today = Arc::new(today);
        self
    }

    /// Why the pages cannot save at this moment, for their band.
    pub fn why_not(&self) -> Option<&'static str> {
        (self.running)().then_some(CLOSE_THE_OTHER)
    }

    /// Everything that must hold before one write goes through.
    async fn allow(&self) -> Result<(), String> {
        let today = (self.today)();
        let copied = *self.copied.lock().unwrap_or_else(|p| p.into_inner()) == Some(today);
        if !copied {
            let mcp = self.inner.call("mcp_get_config_path", Value::Null).await?;
            let mcp = mcp.as_str().ok_or("Nothing was saved: the MCP file's place is not known.")?;
            self.places
                .copy(today, mcp.as_ref())
                .map_err(|error| {
                    format!("Nothing was saved: the copy made before the first change of the day failed: {error}")
                })?;
            *self.copied.lock().unwrap_or_else(|p| p.into_inner()) = Some(today);
        }
        // Last, so it is as close to the write as it can be.
        match self.why_not() {
            Some(why) => Err(why.to_string()),
            None => Ok(()),
        }
    }
}

#[async_trait]
impl Host for SaveGate {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        let account = ACCOUNT_WRITES.contains(&command);
        if account && matches!(self.others, Others::Only(_)) {
            return Err(REFUSED.to_string());
        }
        if account || WRITES.contains(&command) {
            // Before the copy: a refusal should not need the disk.
            if let Some(why) = self.why_not() {
                return Err(why.to_string());
            }
            self.allow().await?;
        } else if matches!(self.others, Others::Only(reads) if !reads.contains(&command)) {
            return Err(REFUSED.to_string());
        }
        self.inner.call(command, args).await
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.inner.events(name)
    }
}

#[cfg(test)]
mod tests;
