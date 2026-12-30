//! Notice when the window's main thread stops answering, and write it down.
//!
//! On 2026-11-04 at 09:58 Windows closed Aurora as "stopped interacting with
//! Windows" (Application log, event 1002). The engine had logged a healthy
//! turn up to 38 s before and nothing after, and the window logs nothing of
//! its own, so the freeze left no trace of what it was (an earlier one on
//! 2026-10-15 did the same). This thread asks the main thread, the one that
//! runs the window's message loop, to run an empty task every second. A task
//! that waits 2 s or more is a freeze in progress: it is logged as a
//! `main_thread` line at 2, 10, 30 and 60 s and every minute after, and once
//! more when the main thread answers again. A freeze that never ends still
//! leaves those lines, which a stall the window reports only after it ends
//! (`useStallReport`) cannot.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::logging;

/// How often the main thread is asked.
const PING_EVERY: Duration = Duration::from_secs(1);
/// How often a pending ask is checked.
const POLL: Duration = Duration::from_millis(100);
/// A gap this long between two checks means this thread itself was not
/// running (the computer slept), not that the main thread was stuck.
const SUSPENDED_GAP: Duration = Duration::from_secs(2);

/// The point (ms) at which a still-unanswered ask should be logged, if one is
/// due: 2, 10, 30 and 60 s, then each whole minute. `None` before 2 s and when
/// the last line already covered it. Pure, for tests.
pub fn due_milestone(elapsed_ms: u64, last_logged_ms: Option<u64>) -> Option<u64> {
    const STEPS: [u64; 4] = [2_000, 10_000, 30_000, 60_000];
    let due = if elapsed_ms < STEPS[0] {
        return None;
    } else if elapsed_ms >= 60_000 {
        elapsed_ms / 60_000 * 60_000
    } else {
        STEPS.iter().rev().copied().find(|&step| elapsed_ms >= step)?
    };
    match last_logged_ms {
        Some(last) if last >= due => None,
        _ => Some(due),
    }
}

/// At or above this share of memory in use the PC itself is the freeze.
const SHORT_OF_MEMORY_PERCENT: u64 = 90;

/// How short the PC is on memory, for a `main_thread` line.
///
/// Five of the seven freezes logged on 2026-12-04 were the PC running out of
/// memory under a build the agent had started (a Python job with one worker
/// per core), which stalls every program, Aurora with it. Nothing in the log
/// said so; it took reading the conversation to find out. With this on the
/// line, a freeze with memory to spare is Aurora's own to explain, and one
/// without is not. Read on the watch's own thread, never the window's.
fn memory_note() -> String {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    memory_words(
        system.total_memory(),
        system.available_memory(),
        system.total_swap(),
        system.free_swap(),
    )
}

/// [`memory_note`]'s wording, from byte counts. Pure, for tests.
fn memory_words(total: u64, available: u64, swap_total: u64, swap_free: u64) -> String {
    if total == 0 {
        return "PC memory: could not be read".to_string();
    }
    let gb = |bytes: u64| bytes as f64 / 1_073_741_824.0;
    let in_use = 100 - (available.min(total) * 100 / total);
    let mut words = format!(
        "PC memory {in_use}% in use, {:.1} GB of {:.1} GB free",
        gb(available),
        gb(total)
    );
    if swap_total > 0 {
        words.push_str(&format!(
            ", page file {:.1} GB of {:.1} GB free",
            gb(swap_free),
            gb(swap_total)
        ));
    }
    if in_use >= SHORT_OF_MEMORY_PERCENT {
        words.push_str(" (the PC is short of memory, which stalls every program, not only Aurora)");
    }
    words
}

/// Start the watch. Runs for the life of the app.
pub fn start(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("main-thread-watch".into())
        .spawn(move || loop {
            std::thread::sleep(PING_EVERY);
            let answered = Arc::new(AtomicBool::new(false));
            let flag = answered.clone();
            if app
                .run_on_main_thread(move || flag.store(true, Ordering::Release))
                .is_err()
            {
                // The event loop is gone: the app is closing.
                return;
            }
            let mut sent = Instant::now();
            let mut last_check = sent;
            let mut logged: Option<u64> = None;
            while !answered.load(Ordering::Acquire) {
                std::thread::sleep(POLL);
                let now = Instant::now();
                if now.duration_since(last_check) >= SUSPENDED_GAP {
                    // Woken from sleep: start counting again from here.
                    sent = now;
                    logged = None;
                }
                last_check = now;
                let elapsed = now.duration_since(sent).as_millis() as u64;
                if let Some(mark) = due_milestone(elapsed, logged) {
                    logging::log_warn(
                        "main_thread",
                        &format!(
                            "the window's main thread has not answered for {} s (the window cannot draw or take input) · {}",
                            mark / 1000,
                            memory_note()
                        ),
                    );
                    logged = Some(mark);
                }
            }
            if logged.is_some() {
                logging::log_warn(
                    "main_thread",
                    &format!(
                        "the window's main thread answered again after {} ms",
                        sent.elapsed().as_millis()
                    ),
                );
            }
        });
    if let Err(err) = spawned {
        logging::log_error(
            "main_thread",
            &format!("could not start the main-thread watch, freezes will not be logged: {err}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{due_milestone, memory_words};

    const GB: u64 = 1_073_741_824;

    #[test]
    fn a_pc_out_of_memory_is_named_as_the_cause() {
        // 2026-12-04, right after the freezes: 4.1 GB of 31.8 GB free was the
        // reading once the build had ended; during it there was far less.
        let words = memory_words(32 * GB, GB, 16 * GB, GB / 2);
        assert!(words.starts_with("PC memory 97% in use, 1.0 GB of 32.0 GB free"), "{words}");
        assert!(words.contains("page file 0.5 GB of 16.0 GB free"), "{words}");
        assert!(words.contains("short of memory"), "{words}");
    }

    #[test]
    fn memory_to_spare_carries_no_such_claim() {
        let words = memory_words(32 * GB, 14 * GB, 0, 0);
        assert_eq!(words, "PC memory 57% in use, 14.0 GB of 32.0 GB free");
        assert_eq!(memory_words(0, 0, 0, 0), "PC memory: could not be read");
    }

    #[test]
    fn nothing_before_two_seconds() {
        assert_eq!(due_milestone(0, None), None);
        assert_eq!(due_milestone(1_999, None), None);
    }

    #[test]
    fn logs_each_milestone_once() {
        assert_eq!(due_milestone(2_000, None), Some(2_000));
        assert_eq!(due_milestone(2_100, Some(2_000)), None);
        assert_eq!(due_milestone(9_999, Some(2_000)), None);
        assert_eq!(due_milestone(10_000, Some(2_000)), Some(10_000));
        assert_eq!(due_milestone(30_050, Some(10_000)), Some(30_000));
        assert_eq!(due_milestone(60_000, Some(30_000)), Some(60_000));
        assert_eq!(due_milestone(119_000, Some(60_000)), None);
        assert_eq!(due_milestone(120_000, Some(60_000)), Some(120_000));
    }

    #[test]
    fn a_late_first_check_logs_the_milestone_reached() {
        // The poll can land well past a mark; it logs the latest one due.
        assert_eq!(due_milestone(12_000, None), Some(10_000));
    }
}
