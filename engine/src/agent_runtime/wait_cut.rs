//! Cutting a waiting tool call short.
//!
//! Some calls do no work of their own: they wait. `shell_read_output` waits up
//! to two minutes for new lines, `browser_wait_for` up to 30 s for a page,
//! `terminal` up to 15 s for a command to settle, `get_task_output` up to 10 s
//! for a sub-agent. While one waits, the turn is frozen, and a message the
//! person sends sits in the queue until the call returns, because messages are
//! delivered between calls (Alvan's screenshot, 2026-11-14: two reads of 54 s
//! and 56 s in a row on a phone-listener run).
//!
//! Each waiting call registers here under its conversation and call id. Two
//! things end the wait at once, and the call then returns what it has so far
//! with a line saying why it stopped:
//!
//! - a message from a person (typed in the window, or sent by another agent)
//!   is queued for that conversation: every wait in it ends ([`cut_thread`]);
//! - the person presses "Stop waiting" on the call's card ([`cut_call`]).
//!
//! Nothing is cancelled: the process, page or sub-agent being waited on keeps
//! going. Only the waiting stops.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use tokio_util::sync::CancellationToken;

/// Why a wait was cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutReason {
    /// A person's message is waiting to be read.
    Message,
    /// The person pressed "Stop waiting".
    Button,
}

impl CutReason {
    fn code(self) -> u8 {
        match self {
            Self::Message => 1,
            Self::Button => 2,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Message),
            2 => Some(Self::Button),
            _ => None,
        }
    }

    /// The sentence the model reads in the call's result.
    pub fn note(self) -> &'static str {
        match self {
            Self::Message => {
                "Stopped waiting early because the user sent a message; it is delivered right \
                 after this result. What is above is everything so far, and whatever is being \
                 waited on is still going. Read the message before waiting again."
            }
            Self::Button => {
                "Stopped waiting early because the user pressed Stop waiting. What is above is \
                 everything so far, and whatever is being waited on is still going. Do not start \
                 the same wait again straight away: carry on with other work, or say where things \
                 stand."
            }
        }
    }
}

struct Entry {
    call_id: String,
    token: CancellationToken,
    reason: Arc<AtomicU8>,
}

static WAITS: LazyLock<Mutex<HashMap<String, Vec<Entry>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A registered wait. Dropping it unregisters the wait.
pub struct WaitHandle {
    thread_id: String,
    call_id: String,
    token: CancellationToken,
    reason: Arc<AtomicU8>,
}

impl WaitHandle {
    /// Resolves when the wait is cut short. Never resolves otherwise.
    pub async fn cut(&self) {
        self.token.cancelled().await;
    }

    /// For a wait running off the async runtime (a blocking loop).
    pub fn is_cut(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Why it was cut, once it was.
    pub fn reason(&self) -> Option<CutReason> {
        CutReason::from_code(self.reason.load(Ordering::SeqCst))
    }

    /// A handle that is cut by nothing, for a call that does not wait.
    pub fn never() -> Self {
        Self {
            thread_id: String::new(),
            call_id: String::new(),
            token: CancellationToken::new(),
            reason: Arc::new(AtomicU8::new(0)),
        }
    }
}

impl Drop for WaitHandle {
    fn drop(&mut self) {
        if self.thread_id.is_empty() {
            return;
        }
        let Ok(mut waits) = WAITS.lock() else { return };
        if let Some(entries) = waits.get_mut(&self.thread_id) {
            entries.retain(|e| !(e.call_id == self.call_id && Arc::ptr_eq(&e.reason, &self.reason)));
            if entries.is_empty() {
                waits.remove(&self.thread_id);
            }
        }
    }
}

/// Register a wait for `call_id` in `thread_id`. Keep the handle alive for as
/// long as the call waits.
pub fn register(thread_id: &str, call_id: &str) -> WaitHandle {
    let token = CancellationToken::new();
    let reason = Arc::new(AtomicU8::new(0));
    if let Ok(mut waits) = WAITS.lock() {
        waits.entry(thread_id.to_string()).or_default().push(Entry {
            call_id: call_id.to_string(),
            token: token.clone(),
            reason: reason.clone(),
        });
    }
    WaitHandle { thread_id: thread_id.to_string(), call_id: call_id.to_string(), token, reason }
}

fn cut(entry: &Entry, why: CutReason) {
    // The first reason wins: a button press after a message changes nothing.
    let _ = entry.reason.compare_exchange(0, why.code(), Ordering::SeqCst, Ordering::SeqCst);
    entry.token.cancel();
}

/// End every wait in a conversation. Returns how many were waiting.
pub fn cut_thread(thread_id: &str, why: CutReason) -> usize {
    let Ok(waits) = WAITS.lock() else { return 0 };
    waits.get(thread_id).map_or(0, |entries| {
        entries.iter().for_each(|e| cut(e, why));
        entries.len()
    })
}

/// End the wait of one call. `false` when that call is not waiting (it has
/// already returned, or it never waited).
pub fn cut_call(thread_id: &str, call_id: &str) -> bool {
    let Ok(waits) = WAITS.lock() else { return false };
    let Some(entries) = waits.get(thread_id) else { return false };
    let mut found = false;
    for entry in entries.iter().filter(|e| e.call_id == call_id) {
        cut(entry, CutReason::Button);
        found = true;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(name: &str) -> String {
        format!("{name}-{}", uuid::Uuid::new_v4())
    }

    #[tokio::test]
    async fn a_message_ends_every_wait_in_its_conversation_only() {
        let (thread, other) = (unique("t"), unique("o"));
        let a = register(&thread, "a");
        let b = register(&thread, "b");
        let c = register(&other, "c");
        assert_eq!(cut_thread(&thread, CutReason::Message), 2);
        a.cut().await;
        b.cut().await;
        assert_eq!(a.reason(), Some(CutReason::Message));
        assert!(!c.is_cut(), "another conversation's wait goes on");
        assert_eq!(c.reason(), None);
    }

    #[test]
    fn the_button_ends_one_call_and_says_so() {
        let thread = unique("t");
        let a = register(&thread, "a");
        let b = register(&thread, "b");
        assert!(cut_call(&thread, "a"));
        assert!(a.is_cut());
        assert_eq!(a.reason(), Some(CutReason::Button));
        assert!(!b.is_cut());
        assert!(!cut_call(&thread, "missing"));
    }

    #[test]
    fn the_first_reason_is_kept() {
        let thread = unique("t");
        let a = register(&thread, "a");
        cut_thread(&thread, CutReason::Message);
        cut_call(&thread, "a");
        assert_eq!(a.reason(), Some(CutReason::Message));
    }

    #[test]
    fn a_finished_wait_cannot_be_cut() {
        let thread = unique("t");
        drop(register(&thread, "a"));
        assert!(!cut_call(&thread, "a"));
        assert_eq!(cut_thread(&thread, CutReason::Message), 0);
    }
}
