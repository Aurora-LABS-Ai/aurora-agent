//! What the window does with the saved settings and with a running turn's
//! events: reading the settings, the live status line and its clock, and the
//! moments that are announced (`notify/`).

use std::time::Duration;

use aurora_chat_model::ChatEvent;
use chrono::Utc;
use gpui_kit::Context;

use crate::{
    app_log,
    guarded_host::Guarded,
    live::{self, Activity},
    saved::{self, LiveStatus},
    shell::Shell,
};

impl Shell {
    /// Read the saved settings again (they change only in today's window).
    pub fn read_saved(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::reading(link, self.options.log_commands);
        self.read_shortcut(host.clone(), cx);
        // The files already open in the side panel, too.
        if let Some(editors) = aurora_editor::Editors::shared(cx) {
            editors.update(cx, |editors, cx| editors.read_auto_save(cx));
        }
        cx.spawn(async move |this, cx| {
            let saved = saved::read(host.as_ref()).await;
            let pack = saved.as_ref().ok().map(|(_, pack)| pack.clone());
            // The imported icon packs are read once, and again only when the
            // chosen one is not among them (today's window imported it since).
            let wanted = cx.update(|cx| {
                pack.as_deref().is_some_and(|pack| {
                    let listed = cx
                        .try_global::<aurora_ui::IconPackList>()
                        .map(|list| list.0.iter().any(|(id, _)| id.as_ref() == pack));
                    match listed {
                        None => true,
                        Some(found) => !found && !matches!(pack, "" | "material" | "vscode"),
                    }
                })
            });
            if wanted {
                match saved::icon_packs(host.as_ref()).await {
                    Ok(Some(text)) => cx.update(|cx| aurora_ui::set_custom_icon_packs(text, cx)),
                    // None imported: an empty list, so it is not asked for again.
                    Ok(None) => cx.update(|cx| aurora_ui::set_custom_icon_packs("[]".into(), cx)),
                    Err(error) => {
                        app_log::warn(&format!("the imported icon packs were not read: {error}"))
                    }
                }
            }
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| match saved {
                Ok((saved, pack)) => {
                    aurora_ui::set_icon_pack(&pack, cx);
                    aurora_ui::set_tool_icons(saved.tool_icons.id(), cx);
                    // Every chat view, the sub-agents' too.
                    aurora_transcript::use_saved_options(saved.transcript, cx);
                    if this.saved != saved {
                        this.saved = saved;
                        this.composer.update(cx, |composer, cx| {
                            composer.set_model_at_top(saved.model_at_top, cx)
                        });
                        this.transcript
                            .update(cx, |view, cx| view.set_options(saved.transcript, cx));
                        cx.notify();
                    }
                }
                Err(error) => app_log::warn(&format!("the saved settings were not read: {error}")),
            });
        })
        .detach();
    }

    /// Keep each running turn's activity, and announce the ones that end.
    pub fn follow_turn(&mut self, chat: &str, event: &ChatEvent, cx: &mut Context<Self>) {
        match event {
            ChatEvent::TurnStarted { started_at, .. } => {
                self.activities.insert(
                    chat.to_string(),
                    Activity {
                        started_ms: *started_at,
                        doing: None,
                    },
                );
                self.read_saved(cx);
                self.tick_while_running(cx);
            }
            ChatEvent::TurnFinished { turn_id, .. } => {
                self.activities.remove(chat);
                // Stopped by the person: they are here, nothing to tell.
                if !self.stopped.remove(turn_id) {
                    self.note_ended(chat, false, cx);
                    self.announce_later(true, cx);
                }
            }
            ChatEvent::TurnFailed { .. } => {
                self.activities.remove(chat);
                self.note_ended(chat, true, cx);
                self.announce_later(true, cx);
            }
            _ => {
                if let Some(activity) = self.activities.get_mut(chat) {
                    activity.follow(event);
                }
            }
        }
    }

    /// Announcing needs the window, which an event does not carry.
    pub fn announce_later(&mut self, finished: bool, cx: &mut Context<Self>) {
        let window = self.window;
        cx.spawn(async move |this, cx| {
            // Fails only once the window is gone.
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.announce(finished, this.side_chats.mini_in_front(cx), window)
                })
            });
        })
        .detach();
    }

    /// The clock moves once a second while something runs.
    fn tick_while_running(&mut self, cx: &mut Context<Self>) {
        if self.tick.is_some() {
            return;
        }
        self.tick = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await; // theme-exempt: a clock, not motion
            let going = this.update(cx, |this, cx| {
                cx.notify();
                let going = !this.activities.is_empty();
                if !going {
                    this.tick = None;
                }
                going
            });
            if !matches!(going, Ok(true)) {
                break;
            }
        }));
    }

    /// The open chat's live line, when it is to be shown in `place`.
    pub fn live_line(&self, place: LiveStatus, cx: &gpui_kit::App) -> Option<String> {
        if self.saved.live_status != place {
            return None;
        }
        let chat = self.selected.as_ref()?;
        let activity = self.activities.get(chat)?;
        let step = self.checklist.as_ref().and_then(|list| {
            let list = list.read(cx);
            list.running().then(|| list.title()).flatten()
        });
        // The running card's own words ("Deleting notes.txt"), except while a
        // model call is being tried again.
        let mut activity = activity.clone();
        let retrying = activity.doing.as_deref().is_some_and(|d| d.starts_with("Retrying"));
        if let Some(doing) = self.transcript.read(cx).now_doing().filter(|_| !retrying) {
            activity.doing = Some(doing);
        }
        live::line(step, &activity, Utc::now().timestamp_millis())
    }
}
