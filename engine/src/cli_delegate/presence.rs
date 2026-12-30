//! Is Aurora running?
//!
//! `aurora agent` needs the answer before it dispatches: if the app is up, the
//! task will be claimed in milliseconds; if it is not, the CLI has to start it
//! first, and should say so rather than leaving the user watching a file that
//! nothing is writing.
//!
//! The mechanism is a named system primitive held for the app's lifetime — a
//! mutex on Windows, an abstract socket on Linux, an `flock` on macOS, all
//! behind `single-instance`. The running app takes it at startup with
//! [`hold`]; a CLI process asks about it with [`aurora_is_running`].
//!
//! ## Why not a pid file
//!
//! A pid file has to answer "is this pid still alive, and is it *Aurora*, or
//! did the OS recycle the number onto something else?" — and it has to survive
//! a crash that leaves the file behind. The kernel already answers all of that
//! for a named primitive: it is released when the holding process dies,
//! however it dies. There is no stale state to reason about.
//!
//! ## What this does not tell you
//!
//! Only that the *process* is up. Not that the Agent Window is open, and not
//! that it is scoped to the right project. Those are the window's business,
//! and a dispatched task is addressed to a workspace rather than to a window
//! precisely so it does not need to know.

use single_instance::SingleInstance;

/// Name of the primitive Aurora holds while it runs.
///
/// Versioned so a future change to what the guard *means* cannot be
/// misread by an older build still checking the old name.
const PRESENCE_KEY: &str = "aurora-ide-v1";

/// The name in use: [`PRESENCE_KEY`], or `AURORA_PRESENCE_KEY` when a test or
/// a run on made-up data gives its own, so that it can never be mistaken for,
/// or stand in the way of, the person's Aurora.
fn key() -> String {
    std::env::var("AURORA_PRESENCE_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .unwrap_or_else(|| PRESENCE_KEY.to_string())
}

/// Take the presence guard. Called once by the app at startup.
///
/// The returned value must be kept alive for as long as the app runs —
/// dropping it releases the primitive and every CLI check immediately starts
/// reporting that Aurora is not running.
///
/// `None` means the guard could not be created at all (an OS refusing the
/// name). That is not fatal for the app: the only consequence is that
/// `aurora agent` may launch a second instance it did not need to, which is
/// visibly wrong but not destructive — where refusing to boot over it would
/// be.
///
/// A returned guard does **not** prove this process owns the name.
/// `SingleInstance::new` reports "already taken" as a successful construction
/// holding no handle, distinguishable only through `is_single()`. That is the
/// right behaviour here — if another Aurora already advertises presence, this
/// one has nothing to add and must not fail over it — but it means the value
/// is a presence *participant*, not a lock, and nothing should treat it as
/// mutual exclusion.
#[must_use]
pub fn hold() -> Option<SingleInstance> {
    SingleInstance::new(&key()).ok()
}

/// The native window's own name. It holds this one all the time, not
/// [`PRESENCE_KEY`]: a desktop app starting up waits 3 s for the window of
/// whoever holds that (`launch_guard`), and can never find the native one.
fn native_key() -> String {
    format!("{}-native", key())
}

/// Take the native window's name. As [`hold`], the guard only owns it when
/// `is_single()`.
#[must_use]
pub fn hold_native() -> Option<SingleInstance> {
    SingleInstance::new(&native_key()).ok()
}

fn taken(name: &str) -> bool {
    match SingleInstance::new(name) {
        Ok(instance) => !instance.is_single(),
        Err(_) => true,
    }
}

/// Whether an Aurora process is currently running.
///
/// Checking is non-destructive: this acquires the primitive if it is free and
/// releases it again on return, so asking never prevents the app from starting
/// afterwards.
#[must_use]
pub fn aurora_is_running() -> bool {
    // Asking takes a free name and lets it go at once. A name that exists but
    // cannot be opened reads as running: the cost of a wrong `true` is a task
    // that waits and then times out with a clear message, while a wrong
    // `false` launches a duplicate Aurora on top of a healthy one.
    taken(&key()) || taken(&native_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole presence lifecycle, as **one** test.
    ///
    /// Deliberately not split. The guard is a process-global OS primitive, and
    /// `cargo test` runs tests on parallel threads — two tests each taking and
    /// releasing this name would interleave, and one would observe the other's
    /// release as its own. That is not a hypothetical: splitting these is
    /// exactly what made this suite fail intermittently.
    #[test]
    fn presence_lifecycle() {
        // A real Aurora running on this machine owns the name already, so the
        // suite cannot take it and the assertions below would be measuring the
        // developer's desktop rather than the code.
        if aurora_is_running() {
            return;
        }

        // Checking must not consume the name: two reads in a row agree, and
        // the app can still take it afterwards.
        assert!(!aurora_is_running());
        assert!(!aurora_is_running());

        let guard = hold().expect("the name was free, so it must be holdable");
        assert!(
            guard.is_single(),
            "hold() must actually own the name, not return a hollow guard"
        );
        assert!(
            aurora_is_running(),
            "a held guard must read as `running` from a checker"
        );
        // Repeated checks while held must not release it.
        assert!(aurora_is_running());

        drop(guard);
        assert!(
            !aurora_is_running(),
            "releasing the guard must read as `not running`"
        );
    }
}
