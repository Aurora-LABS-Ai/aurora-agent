//! A background command that ends wakes its chat, by today's rule
//! (`useBackgroundProcessWatch.ts`, `useIdleProcessReport.ts`):
//!
//! - while the chat's reply runs, the ending goes into it;
//! - an idle chat is woken if the agent asked (`wake: true`), or, when it did
//!   not say, if the run ended within five minutes of the last reply;
//! - `wake: false`, or later than that: it goes in with the next message;
//! - never while the person is writing (words or pictures in the box), and only
//!   an open chat, in the middle or beside: another one waits until it is opened;
//! - older than 30 minutes and not asked for: it rides along instead.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use aurora_engine_link::{Attachments, EngineLink};
use aurora_host::Host as _;
use gpui_kit::Context;
use serde_json::Value;

use crate::{app_log, notices::Notice, shell::Shell};

pub mod agents;

const WAKE_WINDOW: Duration = Duration::from_secs(5 * 60); // theme-exempt: the wake rule, not motion
const MAX_AGE: Duration = Duration::from_secs(30 * 60); // theme-exempt: the wake rule, not motion
const LOOK_EVERY: Duration = Duration::from_secs(2); // theme-exempt: how often a waiting ending is retried

/// An ending waiting to start a turn.
pub struct Parked {
    summary: String,
    detail: String,
    at: Instant,
    /// The agent asked to be woken: no age limit.
    asked: bool,
}

#[derive(Default)]
pub struct Wakes {
    /// Chat → when its last reply ended.
    pub turn_ended: HashMap<String, Instant>,
    /// Chat → what will wake it.
    parked: HashMap<String, Parked>,
    /// Text given to a running reply → the agent's choice, for when the reply
    /// ended before reading it.
    queued: HashMap<String, Option<bool>>,
    watching: bool,
    /// Sub-agent reports waiting for their chat (`agents.rs`).
    agents: aurora_engine_link::Reports,
}

/// Wake now, or ride with the next message. `since` is how long after the last
/// reply the run ended; `None` when no reply has ended in this window.
pub fn wakes(choice: Option<bool>, since: Option<Duration>) -> bool {
    choice.unwrap_or_else(|| since.is_some_and(|since| since <= WAKE_WINDOW))
}

/// The line the chat shows and the words the model reads, for a listed
/// background run that ended.
fn report(ended: &Value) -> Option<(String, String, String)> {
    let chat = ended["threadId"].as_str().filter(|c| !c.is_empty())?;
    let id = ended["processId"].as_str().filter(|i| !i.is_empty())?;
    // Every foreground command ends on the same event; only listed runs count.
    // A run the person stopped is told by the Stop itself.
    if ended["background"] != true || ended["outcome"] == "stopped" {
        return None;
    }
    let name = ended["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("a background process");
    let exit = ended["exitCode"].as_i64();
    let verb = if exit.is_some_and(|code| code != 0) {
        "Failed"
    } else {
        "Finished"
    };
    let code = exit.map_or_else(String::new, |code| format!(" · exit {code}"));
    let summary = format!("{verb} {name}{code}");
    let mut detail = format!("The background process \"{name}\" (id {id}) has ended");
    if let Some(code) = exit {
        detail.push_str(&format!(" with exit code {code}"));
    }
    detail.push_str(". Nothing more will arrive from it.");
    if let Some(file) = ended["outputFile"].as_str() {
        detail.push_str(&format!(
            " Everything it printed is in {file}; read it with shell_read_output."
        ));
    }
    Some((chat.to_string(), summary, detail))
}

impl Shell {
    pub fn follow_endings(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let ended = link.events("shell-process-ended");
        cx.spawn(async move |this, cx| {
            while let Ok(event) = ended.recv().await {
                if this.update(cx, |this, cx| this.ended(&event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let left = link.events("agent_process_report_leftover");
        cx.spawn(async move |this, cx| {
            while let Ok(event) = left.recv().await {
                if this.update(cx, |this, cx| this.left_over(&event, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn ended(&mut self, event: &Value, cx: &mut Context<Self>) {
        let Some((chat, summary, detail)) = report(event) else {
            return;
        };
        let choice = event["wake"].as_bool();
        // A sub-agent's queue is read at its next step.
        if chat.starts_with("agent_") || self.running.contains_key(&chat) {
            self.wakes.queued.insert(detail.clone(), choice);
            self.tell_chat(chat, Notice { summary, detail }, cx);
            return;
        }
        self.idle_ending(chat, summary, detail, choice, cx);
    }

    /// The reply ended before it read the ending.
    fn left_over(&mut self, event: &Value, cx: &mut Context<Self>) {
        let word = |key: &str| event[key].as_str().unwrap_or_default().to_string();
        let (chat, summary, detail) = (word("threadId"), word("summary"), word("detail"));
        if chat.is_empty() || detail.is_empty() {
            return;
        }
        let choice = self.wakes.queued.remove(&detail).flatten();
        self.idle_ending(chat, summary, detail, choice, cx);
    }

    fn idle_ending(
        &mut self,
        chat: String,
        summary: String,
        detail: String,
        choice: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let since = self.wakes.turn_ended.get(&chat).map(Instant::elapsed);
        if !wakes(choice, since) {
            self.tell_chat(chat, Notice { summary, detail }, cx);
            return;
        }
        let asked = choice == Some(true);
        match self.wakes.parked.get_mut(&chat) {
            Some(parked) => {
                parked.summary = format!("{} · {summary}", parked.summary);
                parked.detail = format!("{}\n\n{detail}", parked.detail);
                parked.asked |= asked;
            }
            None => {
                let at = Instant::now();
                self.wakes
                    .parked
                    .insert(chat, Parked { summary, detail, at, asked });
            }
        }
        self.wake_if_free(cx);
        self.watch_parked(cx);
    }

    /// Look again while something waits: the box emptying is not an event.
    fn watch_parked(&mut self, cx: &mut Context<Self>) {
        if self.wakes.watching || (self.wakes.parked.is_empty() && self.wakes.agents.is_empty()) {
            return;
        }
        self.wakes.watching = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LOOK_EVERY).await;
            let more = this.update(cx, |this, cx| {
                this.wake_if_free(cx);
                this.wake_agents(cx);
                this.wakes.watching =
                    !this.wakes.parked.is_empty() || !this.wakes.agents.is_empty();
                this.wakes.watching
            });
            if !matches!(more, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// The person is sending: what was waiting to wake this chat goes into
    /// their turn instead (today's `sendRideAlong`). If that turn ends before
    /// reading it, it still wakes.
    pub fn ride_parked(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(Parked { summary, detail, .. }) = self.wakes.parked.remove(chat) else {
            return;
        };
        self.wakes.queued.insert(detail.clone(), Some(true));
        self.tell_chat(chat.to_string(), Notice { summary, detail }, cx);
    }

    /// Start a turn in every open chat, in the middle or beside, that has an
    /// ending waiting and nothing in the way.
    pub fn wake_if_free(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<String> = self.wakes.parked.keys().cloned().collect();
        for chat in waiting {
            self.wake_one(chat, cx);
        }
    }

    fn wake_one(&mut self, chat: String, cx: &mut Context<Self>) {
        let (Some(link), Some((seat, model, root))) = (self.engine.link(), self.seat(&chat, cx))
        else {
            return;
        };
        // The person goes first.
        if !seat.free() {
            return;
        }
        let middle = self.selected.as_ref() == Some(&chat);
        let composer = if middle {
            self.composer.clone()
        } else {
            let Some(side) = self.beside(&chat, cx) else {
                return;
            };
            side.read(cx).composer.clone()
        };
        let Some(parked) = self.wakes.parked.remove(&chat) else {
            return;
        };
        let Parked { summary, detail, .. } = parked;
        if !parked.asked && parked.at.elapsed() > MAX_AGE {
            self.tell_chat(chat, Notice { summary, detail }, cx);
            return;
        }
        link.set_turn_values(&chat, composer.read(cx).turn_values(cx));
        self.tell_open_files(&link, &chat, cx);
        self.set_waking(&chat, middle, true, cx);
        self.turn_models.insert(chat.clone(), model.clone());
        cx.spawn(async move |this, cx| {
            let attached = Attachments {
                report: Some(summary.clone()),
                ..Attachments::default()
            };
            let sent = if root.is_empty() {
                link.send_aurora(&chat, &detail, &model, attached).await
            } else {
                link.send_with(&root, &chat, &detail, &model, attached).await
            };
            let _ = this.update(cx, |this, cx| {
                this.set_waking(&chat, middle, false, cx);
                if let Err(error) = sent {
                    app_log::warn(&format!("a chat was not woken: {error:#}"));
                    // Still news: with the next message.
                    this.tell_chat(chat, Notice { summary, detail }, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn todays_rule() {
        let minutes = |m: u64| Some(Duration::from_secs(m * 60));
        assert!(wakes(Some(true), None));
        assert!(wakes(Some(true), minutes(40)));
        assert!(!wakes(Some(false), minutes(0)));
        assert!(wakes(None, minutes(4)));
        assert!(!wakes(None, minutes(6)));
        assert!(!wakes(None, None), "no reply ended here: it rides");
    }

    #[test]
    fn only_a_listed_run_that_ended_by_itself_is_told() {
        let run = json!({"threadId": "c", "processId": "p", "background": true,
            "exitCode": 1, "name": "pnpm test", "outputFile": "o.log"});
        let (chat, summary, detail) = report(&run).expect("told");
        assert_eq!((chat.as_str(), summary.as_str()), ("c", "Failed pnpm test · exit 1"));
        assert!(detail.contains("o.log") && detail.contains("exit code 1"));
        for (key, value) in [("background", json!(false)), ("outcome", json!("stopped")), ("threadId", json!(""))] {
            let mut other = run.clone();
            other[key] = value;
            assert!(report(&other).is_none(), "{key}");
        }
    }
}
