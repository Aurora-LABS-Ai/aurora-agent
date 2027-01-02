//! How long reading the chat lists took, said once.
//!
//! When the window starts it asks for the list of every project at the same
//! moment. Each of them waits for the others, so each timed by itself was
//! "slow": 1,191 of the 1,207 warnings in one log were this line, over starts
//! that were done in about a second (2027-01-02). Lists that are read at the
//! same time are timed together, from the first one's start to the last one's
//! end.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What one list may take by itself.
const ONE: Duration = Duration::from_millis(300);
/// What each further list read with it may add. 114 projects, some asked for
/// twice, took 0.6 to 1.2 s.
const EACH: Duration = Duration::from_millis(10);

struct Together {
    running: usize,
    since: Option<Instant>,
    lists: u32,
    chats: usize,
}

/// Lists that were read at the same time and took too long.
#[derive(Debug, PartialEq)]
struct Slow {
    lists: u32,
    chats: usize,
    took: Duration,
}

impl Together {
    const fn new() -> Self {
        Self { running: 0, since: None, lists: 0, chats: 0 }
    }

    fn begin(&mut self, now: Instant) {
        self.running += 1;
        self.since.get_or_insert(now);
    }

    /// One list is read. With the last one running: whether they were slow.
    fn end(&mut self, chats: usize, now: Instant) -> Option<Slow> {
        self.running = self.running.saturating_sub(1);
        self.lists += 1;
        self.chats += chats;
        if self.running > 0 {
            return None;
        }
        let Self { since, lists, chats, .. } = std::mem::replace(self, Self::new());
        let took = now.duration_since(since?);
        (took > ONE + EACH * (lists - 1)).then_some(Slow { lists, chats, took })
    }
}

static NOW: Mutex<Together> = Mutex::new(Together::new());

/// Reads one list, `count` says how many chats it holds.
pub(super) fn timed<T>(read: impl FnOnce() -> T, count: impl FnOnce(&T) -> usize) -> T {
    let together = || NOW.lock().unwrap_or_else(PoisonError::into_inner);
    together().begin(Instant::now());
    let list = read();
    let slow = together().end(count(&list), Instant::now());
    if let Some(Slow { lists, chats, took }) = slow {
        crate::logging::log_warn(
            "threads.list",
            &format!("reading {lists} chat list(s) with {chats} chats took {} ms", took.as_millis()),
        );
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(starts: &[u64], ends: &[u64]) -> Vec<Option<Slow>> {
        let zero = Instant::now();
        let at = |ms: &u64| zero + Duration::from_millis(*ms);
        let mut together = Together::new();
        starts.iter().for_each(|ms| together.begin(at(ms)));
        ends.iter().map(|ms| together.end(10, at(ms))).collect()
    }

    #[test]
    fn a_start_with_many_projects_is_no_warning() {
        let ends: Vec<u64> = (0..170).map(|n| 300 + n * 5).collect();
        assert!(read(&[0; 170], &ends).iter().all(Option::is_none), "done in 1.2 s");
    }

    #[test]
    fn what_is_really_slow_is_said_once() {
        let ends: Vec<u64> = (0..170).map(|n| 300 + n * 30).collect();
        let said: Vec<Slow> = read(&[0; 170], &ends).into_iter().flatten().collect();
        assert_eq!(said, [Slow { lists: 170, chats: 1_700, took: Duration::from_millis(5_370) }]);
        // One list by itself, as before.
        assert!(read(&[0], &[301])[0].is_some());
        assert!(read(&[0], &[300])[0].is_none());
    }

    #[test]
    fn the_next_lists_are_timed_from_their_own_start() {
        let zero = Instant::now();
        let at = |ms| zero + Duration::from_millis(ms);
        let mut together = Together::new();
        together.begin(at(0));
        assert_eq!(together.end(1, at(100)), None);
        together.begin(at(60_000));
        assert_eq!(together.end(1, at(60_100)), None, "the minute between is nobody's");
    }
}
