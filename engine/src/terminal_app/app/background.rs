//! A background command ended: telling the agent.
//!
//! The agent is promised this. `shell_notify` answers "Aurora will start a
//! turn for you when it ends", and a command moved to the background says
//! the agent will be told. In the desktop app the window keeps the promise
//! (`useBackgroundProcessWatch.ts`, `useIdleProcessReport.ts`); the terminal
//! had nothing in its place, so the agent waited for a wake-up that never
//! came (Alvan's build of 1.0.70, 2026-12-11). These are the window's rules:
//!
//! - **A turn is running in that chat:** the ending is handed to it, and the
//!   agent reads it after its current step. If the turn ends first, the
//!   engine hands it back and it is treated as below.
//! - **The chat is idle:** it starts a turn ("wakes" the agent) when the
//!   agent asked for that with `shell_notify`, or, when it made no choice,
//!   when the command ended within five minutes of the turn. Otherwise it
//!   waits and goes in with the next message.
//! - **The person goes first.** With words in the message box nothing is
//!   started; the ending goes in with the message they send.
//! - A command that was stopped is not reported: whoever stopped it knows.
//!
//! The words the model reads are the window's, letter for letter: the same
//! chat may be continued in either.

use std::time::{Duration, Instant};

use crate::terminal_app::engine::ProcessEnded;

use super::{App, Screen};

/// How long after a turn ends an ending the agent made no choice about still
/// wakes it (the window's `WAKE_WINDOW_MS`). Inside it the agent's last words
/// are probably about this command and the person is probably still here.
const WAKE_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How old a parked ending may be and still start a turn, unless the agent
/// asked to be woken (the window's `IDLE_REPORT_MAX_AGE_MS`).
const NEWS_FOR: Duration = Duration::from_secs(30 * 60);

/// An ending waiting to be told to its chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The one line the transcript draws: "Finished pnpm test · exit 0".
    pub summary: String,
    /// What the model reads: the id, the exit code, where the output is.
    pub detail: String,
    ended_at: Instant,
    /// It starts a turn when its chat is idle; `false`: it goes in with the
    /// next message.
    wakes: bool,
    /// The agent asked to be woken for it: no age limit.
    watched: bool,
}

/// Whether an ending starts a turn in an idle chat. `choice` is the agent's
/// `shell_notify` answer; `since_turn` how long ago the chat's last turn
/// ended, `None` when this screen never saw one end.
pub(super) fn wakes(choice: Option<bool>, since_turn: Option<Duration>) -> bool {
    match choice {
        Some(choice) => choice,
        None => since_turn.is_some_and(|since| since <= WAKE_WITHIN),
    }
}

/// The two texts of an ending: the transcript's line, and what the model
/// reads. The window's wording (`reportEnding`).
pub(super) fn texts(ended: &ProcessEnded) -> (String, String) {
    let name = ended.name.as_deref().map(str::trim).filter(|name| !name.is_empty()).unwrap_or("a background process");
    // "Failed" and "Finished" are not the same event, and the exit code is
    // the only thing that knows which one happened.
    let verb = if ended.exit_code.is_some_and(|code| code != 0) { "Failed" } else { "Finished" };
    let code = ended.exit_code.map(|code| format!(" · exit {code}")).unwrap_or_default();
    let summary = format!("{verb} {name}{code}");
    let detail = format!(
        "The background process \"{name}\" (id {}) has ended{}. Nothing more will arrive from it.{}",
        ended.process_id,
        ended.exit_code.map(|code| format!(" with exit code {code}")).unwrap_or_default(),
        ended.output_file.as_deref().map(|file| format!(" Everything it printed is in {file}; read it with shell_read_output.")).unwrap_or_default(),
    );
    (summary, detail)
}

impl App {
    /// The engine said a command ended.
    pub(super) fn process_ended(&mut self, ended: ProcessEnded) {
        // Every ordinary command ends on this event too; only one left
        // running in the background is news. A stop is somebody's decision.
        if !ended.background || ended.stopped {
            return;
        }
        // Told to the chat that started it, and only to it.
        let Some(thread) = ended.thread_id.clone() else { return };
        let (summary, detail) = texts(&ended);
        let on_screen = self.thread_id.as_deref() == Some(thread.as_str());
        if on_screen && self.running().is_some() {
            self.hand_to_turn(&thread, Report { summary, detail, ended_at: Instant::now(), wakes: false, watched: ended.wake == Some(true) }, ended.wake);
            return;
        }
        let since_turn = self.turn_ended.filter(|_| on_screen).map(|at| at.elapsed());
        let report = Report { summary, detail, ended_at: Instant::now(), wakes: wakes(ended.wake, since_turn), watched: ended.wake == Some(true) };
        self.reports.entry(thread).or_default().push(report);
    }

    /// Hand `report` to the turn running in `thread`. `choice` is kept for
    /// the case the turn ends without reading it.
    fn hand_to_turn(&mut self, thread: &str, report: Report, choice: Option<bool>) {
        let handed = match &self.link {
            Some(link) => link.queue_process_report(thread, &report.summary, &report.detail),
            None => Err("no engine".to_string()),
        };
        match handed {
            Ok(()) => {
                self.handed.insert(report.detail.clone(), choice);
            }
            // Not lost: it waits for the chat's next turn.
            Err(_) => self.reports.entry(thread.to_string()).or_default().push(report),
        }
    }

    /// A turn ended without reading an ending handed to it. It ended while
    /// the turn was still running, so it is inside the wake window by
    /// definition; only the agent's own "do not wake me" (or a note that was
    /// already waiting for the next message) keeps it waiting.
    pub(super) fn report_left_over(&mut self, thread: String, summary: String, detail: String) {
        let choice = self.handed.remove(&detail).flatten();
        let report = Report { summary: if summary.is_empty() { detail.clone() } else { summary }, detail, ended_at: Instant::now(), wakes: choice != Some(false), watched: choice == Some(true) };
        self.reports.entry(thread).or_default().push(report);
    }

    /// A turn starts in `thread`: every ending waiting for that chat goes
    /// into it, to be read at its first step. One that would have woken the
    /// agent still does if this turn ends without reading it.
    pub(super) fn reports_ride_along(&mut self, thread: &str) {
        for report in self.reports.remove(thread).unwrap_or_default() {
            let choice = if report.watched { Some(true) } else { Some(report.wakes) };
            self.hand_to_turn(thread, report, choice);
        }
    }

    /// With the chat idle and the person not writing, start a turn for the
    /// endings that wake the agent: all of them as one turn, in the order
    /// they happened. Called every frame; it does nothing most of them.
    pub(super) fn wake_for_reports(&mut self) {
        let Some(thread) = self.thread_id.clone() else { return };
        if self.screen != Screen::Chat || self.running().is_some() || self.link.is_none() || self.outbox.is_some() || !self.composer.is_empty() {
            return;
        }
        let Some(parked) = self.reports.get_mut(&thread) else { return };
        // Too old to start a turn for, unless the agent asked: it stays, and
        // goes in with the next message.
        for report in parked.iter_mut().filter(|report| report.wakes && !report.watched) {
            report.wakes = report.ended_at.elapsed() <= NEWS_FOR;
        }
        if !parked.iter().any(|report| report.wakes) {
            return;
        }
        let (waking, waiting): (Vec<Report>, Vec<Report>) = std::mem::take(parked).into_iter().partition(|report| report.wakes);
        *parked = waiting;
        let summary = waking.iter().map(|report| report.summary.as_str()).collect::<Vec<_>>().join(" · ");
        let detail = waking.iter().map(|report| report.detail.as_str()).collect::<Vec<_>>().join("\n\n");
        self.send(detail, summary.clone(), 0, Some(summary));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(wake: Option<bool>) -> ProcessEnded {
        ProcessEnded {
            process_id: "bg-1".into(),
            exit_code: Some(0),
            thread_id: Some("th-1".into()),
            wake,
            background: true,
            stopped: false,
            name: Some("Build installer 1.0.70".into()),
            output_file: Some("C:/logs/bg-1.log".into()),
        }
    }

    #[test]
    fn the_agents_choice_decides_and_with_none_the_clock_does() {
        assert!(wakes(Some(true), None), "asked to be woken: however late");
        assert!(!wakes(Some(false), Some(Duration::from_secs(1))), "asked not to be: never");
        assert!(wakes(None, Some(Duration::from_secs(4 * 60))));
        assert!(!wakes(None, Some(Duration::from_secs(6 * 60))), "the person has moved on");
        assert!(!wakes(None, None), "a turn this screen never saw end is long ago");
    }

    /// The window's wording, letter for letter: the model must read the same
    /// in a chat continued from the app.
    #[test]
    fn the_texts_are_the_windows() {
        let (summary, detail) = texts(&ended(None));
        assert_eq!(summary, "Finished Build installer 1.0.70 · exit 0");
        assert_eq!(
            detail,
            "The background process \"Build installer 1.0.70\" (id bg-1) has ended with exit code 0. Nothing more will arrive from it. Everything it printed is in C:/logs/bg-1.log; read it with shell_read_output."
        );
        let mut failed = ended(None);
        failed.exit_code = Some(1);
        failed.name = None;
        failed.output_file = None;
        let (summary, detail) = texts(&failed);
        assert_eq!(summary, "Failed a background process · exit 1");
        assert_eq!(detail, "The background process \"a background process\" (id bg-1) has ended with exit code 1. Nothing more will arrive from it.");
    }

    fn idle_chat() -> App {
        let mut app = App::for_tests();
        app.set_chat_for_tests("th-1", "Build it");
        app.screen = Screen::Chat;
        app
    }

    #[test]
    fn an_ordinary_command_a_stopped_one_and_another_chats_are_not_this_chats_news() {
        let mut app = idle_chat();
        let mut ordinary = ended(Some(true));
        ordinary.background = false;
        app.process_ended(ordinary);
        let mut stopped = ended(Some(true));
        stopped.stopped = true;
        app.process_ended(stopped);
        assert!(app.reports.is_empty());

        let mut other = ended(Some(true));
        other.thread_id = Some("th-9".into());
        app.process_ended(other);
        assert_eq!(app.reports.keys().collect::<Vec<_>>(), ["th-9"], "kept for its own chat");
    }

    #[test]
    fn an_ending_the_agent_asked_about_waits_to_wake_it_and_the_person_goes_first() {
        let mut app = idle_chat();
        app.process_ended(ended(Some(true)));
        let parked = &app.reports["th-1"];
        assert!(parked[0].wakes && parked[0].watched);
        // No engine in this test, so nothing is started; with one, the next
        // frame would. With words in the box it must not be.
        app.composer.insert("wait, also");
        app.wake_for_reports();
        assert_eq!(app.reports["th-1"].len(), 1, "still waiting: the person is writing");
    }

    #[test]
    fn with_no_choice_made_it_wakes_only_soon_after_the_turn() {
        let mut app = idle_chat();
        app.process_ended(ended(None));
        assert!(!app.reports["th-1"][0].wakes, "this screen saw no turn end: it goes in with the next message");

        let mut app = idle_chat();
        app.turn_ended = Some(Instant::now());
        app.process_ended(ended(None));
        assert!(app.reports["th-1"][0].wakes, "the turn ended a moment ago");
    }

    #[test]
    fn what_a_turn_ended_without_reading_comes_back_and_still_wakes() {
        let mut app = idle_chat();
        app.handed.insert("detail".into(), None);
        app.report_left_over("th-1".into(), "Finished x · exit 0".into(), "detail".into());
        assert!(app.reports["th-1"][0].wakes);
        app.handed.insert("quiet".into(), Some(false));
        app.report_left_over("th-1".into(), "Finished y".into(), "quiet".into());
        assert!(!app.reports["th-1"][1].wakes, "the agent said not to wake it");
        assert!(app.handed.is_empty());
    }
}
