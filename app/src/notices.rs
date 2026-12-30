//! Telling a chat what happened outside its turn: a background run the person
//! stopped, a terminal of the agent's that ended. A running turn gets the note
//! at its next tool call; an idle chat gets it when its next turn starts. It
//! never starts a turn (`useBackgroundProcessWatch.ts`,
//! `useAgentTerminalWatch.ts`).

use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_panels::chips::Run;
use gpui_kit::Context;
use serde_json::{json, Value};

use crate::{app_log, shell::Shell};

/// The row in the chat, and what the model reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub summary: String,
    pub detail: String,
}

pub fn stopped_run(run: &Run) -> Notice {
    let log = run.output_file.as_ref().map_or(String::new(), |file| {
        format!("; its log ends with a line recording the stop: {file}")
    });
    Notice {
        summary: format!("Stopped {}", run.title),
        detail: format!(
            "The user stopped the background process \"{}\" (id {}, `{}`). It is no longer \
             running{log}. This was the user's decision: do not restart it, and do not treat \
             the stop as a failure to fix, unless they ask.",
            run.title, run.process_id, run.command
        ),
    }
}

/// The engine's `terminal-exited` event, as the chat that owns it and its note.
pub fn ended_terminal(event: &Value) -> Option<(String, Notice)> {
    let owner = event["ownerThread"].as_str()?.to_string();
    let title = event["title"].as_str().unwrap_or("Terminal");
    let id = event["id"].as_u64()?;
    let code = event["exitCode"].as_i64().unwrap_or(-1);
    let notice = if event["endedBy"] == "user" {
        Notice {
            summary: format!("Closed {title} · by you"),
            detail: format!(
                "The user closed your terminal \"{title}\" (id {id}) from the Terminal panel. \
                 This was deliberate, not a crash: exit code {code} comes from the close, and the \
                 terminal's output closed with it, so there is nothing to read. Do not start it \
                 again unless the user asks; carry on without it."
            ),
        }
    } else {
        let verb = if code == 0 { "Finished" } else { "Failed" };
        Notice {
            summary: format!("{verb} {title} · exit {code}"),
            detail: format!(
                "Your terminal \"{title}\" (id {id}) has exited with code {code}. Read what it \
                 printed with terminal {{\"id\": \"{id}\"}}."
            ),
        }
    };
    Some((owner, notice))
}

impl Shell {
    /// A model call being tried again: today's "retrying (2 of 6)" line.
    pub fn follow_retries(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let events = link.events("native_retrying");
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let number = |key: &str| event[key].as_u64().unwrap_or(0) as u32;
                let (attempt, max) = (number("attempt"), number("maxAttempts"));
                let reason = event["reason"].as_str().unwrap_or_default().to_string();
                let chat = event["chatId"].as_str().map(str::to_string);
                let shown = this.update(cx, |this, cx| {
                    // The status line says so too; the next thing of the
                    // reply takes its place.
                    let activity = chat.as_ref().and_then(|c| this.activities.get_mut(c));
                    if let Some(activity) = activity {
                        // The same count as the line in the reply and today's
                        // (`ReconnectCard.tsx`): the try about to be made.
                        activity.doing = Some(format!("Retrying ({} of {max})", (attempt + 1).min(max)));
                        cx.notify();
                    }
                    if this.selected == chat {
                        this.transcript
                            .update(cx, |view, cx| view.retrying(attempt, max, &reason, cx));
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn follow_terminal_endings(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        let events = link.events("terminal-exited");
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let Some((chat, notice)) = ended_terminal(&event) else {
                    continue;
                };
                // As today: an idle chat is not told; reading the id answers it.
                if this
                    .update(cx, |this, cx| {
                        if this.running.contains_key(&chat) {
                            this.queue_notice(chat, notice, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Now if the chat's turn is running, else when its next one starts.
    pub fn tell_chat(&mut self, chat: String, notice: Notice, cx: &mut Context<Self>) {
        if self.running.contains_key(&chat) {
            self.queue_notice(chat, notice, cx);
        } else {
            self.waiting_notices.entry(chat).or_default().push(notice);
        }
    }

    /// A turn started: hand over what was waiting for it.
    pub fn hand_over_notices(&mut self, chat: &str, cx: &mut Context<Self>) {
        for notice in self.waiting_notices.remove(chat).unwrap_or_default() {
            self.queue_notice(chat.to_string(), notice, cx);
        }
    }

    fn queue_notice(&mut self, chat: String, notice: Notice, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        cx.spawn(async move |_, _| {
            let args = json!({
                "threadId": chat,
                "text": notice.detail,
                "displayText": notice.summary,
                "origin": "process",
            });
            if let Err(error) = link.call("agent_enqueue_message", args).await {
                app_log::warn(&format!("the chat was not told \"{}\": {error}", notice.summary));
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_the_person_closed_is_not_a_failure() {
        let event = json!({"id": 3, "title": "dev", "exitCode": 1, "ownerThread": "c1", "endedBy": "user"});
        let (chat, notice) = ended_terminal(&event).expect("owned");
        assert_eq!(chat, "c1");
        assert_eq!(notice.summary, "Closed dev · by you");
        assert!(notice.detail.contains("not a crash"));
    }

    #[test]
    fn a_terminal_that_ended_says_how() {
        let event = json!({"id": 4, "title": "build", "exitCode": 2, "ownerThread": "c1"});
        assert_eq!(ended_terminal(&event).expect("owned").1.summary, "Failed build · exit 2");
        assert_eq!(ended_terminal(&json!({"id": 4})), None, "nobody's terminal");
    }
}
