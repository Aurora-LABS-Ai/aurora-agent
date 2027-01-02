//! "Open in side panel": a second chat beside the first, live, with its own
//! message box. It is the chat view itself (the same `TranscriptView`,
//! `Composer` and prompt cards), not a smaller copy of it. What the window
//! holds one of (the engine, which chats are running, the chat list) is asked
//! of the shell; what belongs to one chat is kept here. Sending and retrying
//! (`asks.rs`) are `send.rs`'s, with this chat in the place of the open one.

mod asks;
mod mini;
#[cfg(test)]
pub(crate) mod mini_tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item, PromptEvent, Transcript};
use aurora_composer::{Ask, Composer, ComposerEvent, ContextRing};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::Models;
use aurora_panels::{Dock, Mark};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_transcript::{McpServer, PromptAnswer, PromptDock, TranscriptView};
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    app_log, chat_open::item_id, command::Dismiss, guarded_host::Guarded, pick::ChatPick,
    saved::LiveStatus, shell::Shell,
};

/// The side chats made so far, one for each chat: what was typed and where it
/// was scrolled stay while another tab is in front.
#[derive(Clone, Default)]
pub struct SideChats {
    made: Rc<RefCell<HashMap<String, Entity<SideChat>>>>,
    /// The MCP servers as last read, for a chat opened after they were.
    mcp: Rc<RefCell<Vec<McpServer>>>,
    /// The chat in the small window that stays on top.
    mini: Rc<RefCell<Option<mini::Open>>>,
}

impl SideChats {
    fn all(&self) -> Vec<Entity<SideChat>> {
        self.made.borrow().values().cloned().chain(self.small()).collect()
    }

    pub fn get(&self, chat: &str) -> Option<Entity<SideChat>> {
        self.made.borrow().get(chat).cloned()
    }

    /// The window's MCP list, so a lane beside names its server too.
    pub fn set_mcp(&self, servers: &[McpServer], cx: &mut App) {
        *self.mcp.borrow_mut() = servers.to_vec();
        for chat in self.all() {
            let view = chat.read(cx).transcript.clone();
            view.update(cx, |view, cx| view.set_mcp_servers(servers.to_vec(), cx));
        }
    }

    /// Hand one of the engine's events to the side chat it is about.
    pub fn hear(&self, event: &ChatEvent, cx: &mut App) {
        let (ChatEvent::TurnStarted { chat_id, .. }
        | ChatEvent::TurnFinished { chat_id, .. }
        | ChatEvent::TurnFailed { chat_id, .. }
        | ChatEvent::ItemUpsert { chat_id, .. }
        | ChatEvent::TextDelta { chat_id, .. }
        | ChatEvent::ArgsDelta { chat_id, .. }
        | ChatEvent::OutputDelta { chat_id, .. }) = event;
        for chat in self.get(chat_id).into_iter().chain(self.in_mini(chat_id, cx)) {
            chat.update(cx, |chat, cx| chat.apply(event, cx));
        }
    }

    /// Approvals and questions; each card shows only its own chat's.
    pub fn prompt(&self, event: &PromptEvent, cx: &mut App) {
        for chat in self.all() {
            let prompts = chat.read(cx).prompts.clone();
            prompts.update(cx, |dock, cx| dock.apply(event, cx));
        }
    }

    /// The side chat of `chat`, made the first time it is drawn.
    pub fn view(
        &self,
        chat: &str,
        shell: &WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<SideChat>> {
        if let Some(made) = self.get(chat) {
            return Some(made);
        }
        let shell = shell.upgrade()?;
        let parts = shell.read(cx).side_parts(chat)?;
        let id = chat.to_string();
        let made = cx.new(|cx| SideChat::new(shell, id, parts, false, window, cx));
        let servers = self.mcp.borrow().clone();
        let view = made.read(cx).transcript.clone();
        view.update(cx, |view, cx| view.set_mcp_servers(servers, cx));
        self.made.borrow_mut().insert(chat.to_string(), made.clone());
        Some(made)
    }
}

/// The panel's tab: the side chat, once there is what it needs to be made. It
/// is made while drawing, when the window can be read.
pub struct Beside {
    chats: SideChats,
    chat: String,
    shell: WeakEntity<Shell>,
}

impl SideChats {
    pub fn beside(&self, chat: String, shell: WeakEntity<Shell>) -> Beside {
        Beside {
            chats: self.clone(),
            chat,
            shell,
        }
    }
}

impl Render for Beside {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(view) = self.chats.view(&self.chat, &self.shell, window, cx) {
            return div().size_full().child(view);
        }
        // The engine or the chat list is still being read, or the chat was
        // deleted. The next draw of the window asks again.
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_role(Role::Help, cx)
            .text_color(t.color.text_muted)
            .child("This chat is not in the list.")
    }
}

/// What a side chat needs of the window when it is made.
pub struct Parts {
    link: EngineLink,
    models: Arc<Models>,
    root: String,
    log: bool,
}

impl Shell {
    /// `None` while the engine is not up, or for a chat that is not listed.
    pub fn side_parts(&self, chat: &str) -> Option<Parts> {
        Some(Parts {
            link: self.engine.link()?,
            models: self.models.clone()?,
            root: self.rail.find(chat)?.0.root.clone(),
            log: self.options.log_commands,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Read {
    Loading,
    Read,
    /// The chat is not on disk any more.
    Gone,
}

pub struct SideChat {
    shell: Entity<Shell>,
    link: EngineLink,
    models: Arc<Models>,
    id: String,
    /// Empty for an Aurora Chat.
    root: String,
    /// In the small window (`mini.rs`): the panel's tab and the saved open
    /// cards are not its own.
    small: bool,
    pub transcript: Entity<TranscriptView>,
    pub composer: Entity<Composer>,
    pub prompts: Entity<PromptDock>,
    ring: Option<Entity<ContextRing>>,
    pick: ChatPick,
    read: Read,
    /// Listed in the chat list: a row that was there and went was removed.
    listed: bool,
    /// Nothing said in it yet.
    empty: bool,
    /// The ids of every item on screen, for Retry to hold the file against.
    shown: Vec<String>,
    sending: bool,
    running: bool,
    /// The model of the turn in flight.
    turn_model: Option<String>,
    failed: bool,
    /// A reply ended while the tab was not drawn.
    unread: bool,
    error: Option<SharedString>,
    /// Words that could not be sent, to put back in the box.
    unsent: Option<String>,
    drawn: bool,
    _subscriptions: Vec<Subscription>,
}

impl SideChat {
    fn new(
        shell: Entity<Shell>,
        id: String,
        parts: Parts,
        small: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Parts { link, models, root, log } = parts;
        let host: Arc<dyn Host> = Guarded::open(link.clone(), log);
        let reading: Arc<dyn Host> = Guarded::reading(link.clone(), log);
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        transcript.update(cx, |view, cx| {
            view.offer_background(true, cx);
            view.offer_stop_waiting(true, cx);
            view.offer_retry(aurora_engine_link::retry_offered(), cx);
            view.offer_canvas(true, cx);
            view.draw_canvases(reading, cx);
        });
        if !root.is_empty() {
            // File links of this chat's replies are its own project's.
            let shell = shell.downgrade();
            let open = move |path: std::path::PathBuf, window: &mut Window, cx: &mut App| {
                let shell = shell.clone();
                // A link is followed from inside whatever shows it.
                window.defer(cx, move |window, cx| {
                    let show = |window: &mut Window, cx: &mut App| {
                        shell.update(cx, |shell, cx| shell.open_linked_file(&path, window, cx))
                    };
                    // Files open in the big window: from the small one it comes back.
                    let done = if small {
                        shell.read_with(cx, |shell, _| shell.window).and_then(|big| {
                            big.update(cx, |_, window, cx| {
                                window.activate_window();
                                show(window, cx)
                            })?
                        })
                    } else {
                        show(window, cx)
                    };
                    if let Err(error) = done {
                        app_log::warn(&format!("the linked file was not opened: {error}"));
                    }
                });
            };
            aurora_transcript::set_chat_link_project(cx, &id, root.clone().into(), open);
        }
        if let Some(folder) = crate::look::folder().filter(|_| !small) {
            // Its own list of open cards: two views writing one would lose some.
            transcript.update(cx, |view, _| view.remember_in(&folder.join("side")));
        }
        let composer = cx.new(|cx| Composer::new(window, cx));
        if !small {
            // The small window writes in a line of its own, not in this box.
            crate::selected::offer(&transcript, &composer, cx);
        }
        let ring = composer.update(cx, |composer, cx| {
            composer.set_models(models.clone(), host.clone(), window, cx);
            composer.accept_queued(host.clone(), cx);
            composer.accept_pictures(cx);
            composer.offer_turn_values(crate::look::folder(), cx);
            composer.set_chat_surface(root.is_empty(), cx);
            composer.set_commands(host.clone(), cx);
            composer.set_project(host.clone(), Some(root.clone()).filter(|r| !r.is_empty()), cx);
            composer.set_chat(Some(id.clone()), None, None, cx);
            // This panel opens a chat that exists: its kind is fixed.
            composer.set_deep_here(shell.read(cx).deep_here(&id), cx);
            composer.set_model_at_top(shell.read(cx).saved.model_at_top, cx);
            composer.context_ring(models.clone(), host.clone(), cx)
        });
        let me = cx.weak_entity();
        composer.update(cx, |composer, cx| {
            composer.on_ask(
                move |ask, window, cx| {
                    let me = me.clone();
                    // The box calls this while it is being updated, and the
                    // command reads the box.
                    window.defer(cx, move |_, cx| {
                        let done = me.update(cx, |chat, cx| match ask {
                            Ask::Compact => chat.compact(cx),
                            Ask::Suggest => chat.suggest(cx),
                        });
                        if let Err(error) = done {
                            app_log::warn(&format!("the command was not run: {error}"));
                        }
                    });
                },
                cx,
            );
        });
        let prompts = cx.new(|cx| PromptDock::new(window, cx));
        // Asked before this view was made, and still waiting.
        let waiting = shell.read(cx).prompts.read(cx).open_prompts();
        prompts.update(cx, |dock, cx| {
            dock.follow(transcript.clone());
            dock.set_chat(Some(&id), cx);
            for event in &waiting {
                dock.apply(event, cx);
            }
        });
        let subscriptions = vec![
            cx.subscribe(&composer, |this, _, event, cx| match event {
                ComposerEvent::Send(text) => this.send(text.clone(), cx),
                ComposerEvent::Stop => this.stop(cx),
                ComposerEvent::Waiting => crate::waiting::show(&this.composer, &this.transcript, cx),
            }),
            cx.subscribe(&transcript, |this, _, event, cx| this.asked(event, cx)),
            cx.subscribe(&prompts, |this, _, answer: &PromptAnswer, cx| {
                this.answer(answer.clone(), cx)
            }),
            cx.observe(&shell, |this, _, cx| this.follow_shell(cx)),
        ];
        let listed = shell.read(cx).rail.find(&id).is_some();
        let mut chat = Self {
            shell,
            link,
            models,
            id,
            root,
            small,
            transcript,
            composer,
            prompts,
            ring,
            pick: ChatPick::default(),
            read: Read::Loading,
            listed,
            empty: true,
            shown: Vec::new(),
            sending: false,
            running: false,
            turn_model: None,
            failed: false,
            unread: false,
            error: None,
            unsent: None,
            drawn: false,
            _subscriptions: subscriptions,
        };
        chat.load(cx);
        chat.follow_shell(cx);
        chat
    }

    /// Read the saved model and the chat itself.
    fn load(&mut self, cx: &mut Context<Self>) {
        let (link, root, id) = (self.link.clone(), self.root.clone(), self.id.clone());
        let written = self
            .shell
            .read(cx)
            .rail
            .find(&id)
            .is_some_and(|(_, chat)| !chat.updated_at.is_empty());
        cx.spawn(async move |this, cx| {
            let saved = link.call("thread_load", serde_json::json!({ "threadId": id })).await;
            let opened = if written {
                Some(link.open_chat(&root, &id).await)
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                match saved {
                    Ok(saved) => {
                        let model = saved["model"]
                            .as_str()
                            .map(str::to_string)
                            .or_else(|| this.models.draft_model(&id));
                        let plan = saved["execution_mode"].as_str().map(|mode| mode == "plan");
                        this.pick.read(model, plan);
                        this.show_pick(cx);
                    }
                    Err(error) => this.fail(format!("The chat's model could not be read. {error}"), cx),
                }
                match opened {
                    Some(Ok(transcript)) => this.show(transcript, cx),
                    Some(Err(error)) => {
                        app_log::warn(&format!("a side chat could not be read: {error:#}"));
                        this.read = Read::Gone;
                    }
                    None => this.read = Read::Read,
                }
                this.follow_shell(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn show_pick(&mut self, cx: &mut Context<Self>) {
        let (model, plan) = self.pick.show(None);
        let id = Some(self.id.clone());
        self.composer
            .update(cx, |composer, cx| composer.set_chat(id, model, plan, cx));
    }

    fn show(&mut self, transcript: Transcript, cx: &mut Context<Self>) {
        self.read = Read::Read;
        self.empty = transcript.items.is_empty();
        self.shown = transcript.items.iter().map(item_id).collect();
        let running = self.shell.read(cx).running.contains_key(&self.id);
        self.transcript.update(cx, |view, cx| {
            view.show(transcript, cx);
            view.set_running(running, cx);
        });
        self.show_chips(cx);
    }

    fn show_chips(&mut self, cx: &mut Context<Self>) {
        let chips = self
            .link
            .chips_of(&self.id)
            .into_iter()
            .map(|(item, chips)| {
                let chips = chips
                    .into_iter()
                    .map(|pill| aurora_transcript::Chip {
                        kind: pill.kind,
                        title: pill.title,
                        marker: pill.marker,
                        hint: pill.hint,
                    })
                    .collect();
                (item, chips)
            })
            .collect();
        self.transcript.update(cx, |view, cx| view.set_chips(chips, cx));
    }

    fn apply(&mut self, event: &ChatEvent, cx: &mut Context<Self>) {
        match event {
            ChatEvent::TurnStarted { .. } => self.failed = false,
            ChatEvent::TurnFinished { .. } | ChatEvent::TurnFailed { .. } => {
                self.failed = matches!(event, ChatEvent::TurnFailed { .. });
                self.unread = !self.drawn;
            }
            ChatEvent::ItemUpsert { item, .. } => {
                self.empty = false;
                self.read = Read::Read;
                let id = item_id(item);
                if !self.shown.contains(&id) {
                    self.shown.push(id);
                }
                if matches!(item, Item::User { .. }) {
                    self.show_chips(cx);
                }
            }
            _ => {}
        }
        self.transcript.update(cx, |view, cx| view.apply(event, cx));
        cx.notify();
    }

    /// The shell changed: whether this chat runs, its name, whether it is
    /// still listed. The panel's tab is told.
    fn follow_shell(&mut self, cx: &mut Context<Self>) {
        let shell = self.shell.read(cx);
        let running = shell.running.contains_key(&self.id);
        let title = shell.rail.find(&self.id).map(|(_, chat)| chat.title.clone());
        let saved_top = shell.saved.model_at_top;
        let dock = shell.dock.clone().filter(|_| !self.small);
        if title.is_some() {
            self.listed = true;
        } else if self.listed && self.read != Read::Gone {
            // Removed from the list: deleted, or archived. Read it to tell.
            self.listed = false;
            self.load(cx);
        }
        let changed = running != self.running;
        self.running = running;
        let ready = self.ready(cx);
        self.composer.update(cx, |composer, cx| {
            composer.set_state(ready, running, cx);
            composer.set_model_at_top(saved_top, cx);
        });
        if let Some(dock) = dock {
            self.mark(&dock, title, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn mark(&self, dock: &Entity<Dock>, title: Option<String>, cx: &mut Context<Self>) {
        let mark = if self.running {
            Some(Mark::Running)
        } else if self.unread && self.failed {
            Some(Mark::Failed)
        } else if self.unread {
            Some(Mark::Done)
        } else {
            None
        };
        let (dock, id) = (dock.clone(), self.id.clone());
        // The panel may be the one drawing right now.
        cx.defer(move |cx| {
            dock.update(cx, |dock, cx| {
                dock.set_chat_mark(&id, mark, cx);
                if let Some(title) = title {
                    dock.set_chat_title(&id, &title, cx);
                }
            });
        });
    }

    fn ready(&self, cx: &App) -> bool {
        self.pick.is_known() && !self.sending && self.read != Read::Gone && self.why_not_send(cx).is_none()
    }

    fn why_not_send(&self, cx: &App) -> Option<&'static str> {
        if !self.pick.is_known() {
            return None;
        }
        let button = self.composer.read(cx).model(cx);
        self.models.read(|s| s.loaded.then(|| s.send_problem(&button)).flatten())
    }

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        app_log::warn(&message);
        self.error = Some(message.into());
        cx.notify();
    }

    fn set_sending(&mut self, sending: bool, cx: &mut Context<Self>) {
        self.sending = sending;
        self.follow_shell(cx);
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let shell = self.shell.read(cx);
        let title = shell
            .rail
            .find(&self.id)
            .map(|(_, chat)| chat.title.clone())
            .unwrap_or_default();
        // As the main title: what the running turn is doing, when that is
        // where live status goes.
        let doing = shell
            .activities
            .get(&self.id)
            .filter(|_| self.running && shell.saved.live_status == LiveStatus::Title)
            .and_then(|activity| activity.doing.clone());
        let words: SharedString = doing.unwrap_or(title).into();
        let t = theme::get(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s3)
            .h(t.control.lg.height)
            .child(div().flex_none().map(|mark| {
                if self.running {
                    mark.child(Spinner::new().small().color(t.color.accent))
                } else {
                    mark.child(
                        ui::icon(ui::Name::Chat)
                            .size(theme::icon::SM)
                            .text_color(t.color.text_muted),
                    )
                }
            }))
            .child(
                div()
                    .id("side-chat-title")
                    .debug_selector(|| "side-chat-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(Role::Strong, cx)
                    .when(!words.is_empty(), |line| line.tooltip(ui::tooltip(words.clone())))
                    .child(words),
            )
            .children(self.ring.clone())
    }

    /// Why there is no transcript to show.
    fn note(&self, words: &'static str, cx: &App) -> Div {
        let t = theme::get(cx);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space.s2)
            .text_role(Role::Help, cx)
            .text_color(t.color.text_muted)
            .child(words)
    }
}

impl Render for SideChat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(text) = self.unsent.take() {
            let id = self.id.clone();
            self.composer.update(cx, |composer, cx| {
                if !composer.send_failed(&id, window, cx) {
                    composer.set_text(&text, window, cx);
                }
            });
        }
        // Watching it is reading it: the list's dot and the tab's mark go.
        self.drawn = true;
        if self.unread && !self.running {
            self.unread = false;
            self.follow_shell(cx);
        }
        let (shell, id) = (self.shell.clone(), self.id.clone());
        if self.shell.read(cx).unseen.contains(&id) {
            cx.defer(move |cx| {
                shell.update(cx, |shell, cx| {
                    shell.unseen.remove(&id);
                    cx.notify();
                })
            });
        }
        // Not drawn until the next frame says so again.
        cx.on_next_frame(window, |this, _, _| this.drawn = false);
        let header = self.header(cx);
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let body = match self.read {
            Read::Loading => self.note("Loading…", cx),
            Read::Gone => self.note("This chat no longer exists.", cx),
            Read::Read if self.empty && !self.running => self.note("No messages yet.", cx),
            Read::Read => div().flex_1().min_h_0().min_w_0().child(self.transcript.clone()),
        };
        div()
            .debug_selector(|| "side-chat".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(color.conversation)
            // Escape here never reaches the chat in the middle.
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                this.composer
                    .update(cx, |composer, cx| composer.dismiss_floating(window, cx));
                this.prompts.update(cx, |dock, cx| dock.escape(cx));
            }))
            .child(header)
            .child(body)
            .when(self.read != Read::Gone, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .items_center()
                        .gap(space.s2)
                        .p(space.s2)
                        .children(self.error.clone().map(|error| {
                            div()
                                .debug_selector(|| "side-chat-error".into())
                                .w_full()
                                .max_w(theme::COLUMN_WIDTH)
                                .text_role(Role::Help, cx)
                                .text_color(color.text_muted)
                                .child(error)
                        }))
                        .child(
                            div()
                                .id("side-prompts")
                                .w_full()
                                .min_h_0()
                                .flex_shrink(1.0)
                                .overflow_y_scroll()
                                .child(self.prompts.clone()),
                        )
                        .child(
                            // The box stops growing at the column's width: in a
                            // wider panel it stays under the replies.
                            div()
                                .flex()
                                .flex_none()
                                .flex_col()
                                .items_center()
                                .w_full()
                                .child(self.composer.clone()),
                        ),
                )
            })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use aurora_panels::Kind;
    use gpui_kit::component::Root;
    use gpui_kit::{size, AppContext as _, Entity, TestAppContext, VisualTestContext};

    use crate::{command, options::Options, shell::Shell};

    #[gpui_kit::test]
    fn a_chat_opens_beside_the_open_one_in_its_own_tab(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            command::bind_keys(cx);
            aurora_editor::init(cx);
            aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let options = Options { sample: true, ..Options::default() };
            let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
            made = Some(shell.clone());
            Root::new(shell, window, cx)
        });
        cx.run_until_parked();
        let shell = made.expect("made");
        let open = shell.read_with(cx, |shell, _| shell.selected.clone());
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_in_side_panel("s2", window, cx);
                shell.open_in_side_panel("s2", window, cx);
            })
        });
        cx.run_until_parked();
        shell.read_with(cx, |shell, cx| {
            let dock = shell.dock.as_ref().expect("the panel").read(cx);
            let chats: Vec<&str> = dock
                .tabs()
                .filter(|(_, tab)| tab.kind == Kind::Chat)
                .map(|(_, tab)| tab.key.as_str())
                .collect();
            assert_eq!(chats, ["s2"], "one tab, however often it is asked for");
            assert!(dock.is_open());
            assert_eq!(shell.selected, open, "the chat in the middle stays");
        });
    }

    /// The box keeps the middle of the panel, under the replies, also when the
    /// panel is wider than the box gets.
    ///
    /// Run from `wake/agents_tests.rs`, with a chat open beside: a sample window
    /// has no engine, and draws no side chat without one.
    pub(crate) fn the_message_box_keeps_the_middle(cx: &mut VisualTestContext, shell: &Entity<Shell>) {
        let before = cx.update(|window, _| window.viewport_size());
        for (share, wide) in [(aurora_theme::DOCK_MIN_SHARE, false), (0.5, true)] {
            shell.update(cx, |shell, cx| {
                shell.dock.as_ref().expect("the panel").update(cx, |dock, cx| dock.set_width_share(share, cx));
                cx.notify();
            });
            // The resize draws the panel as it is now.
            cx.simulate_resize(size(aurora_theme::COLUMN_WIDTH * 3., aurora_theme::WINDOW_HEIGHT));
            cx.run_until_parked();
            let panel = cx.debug_bounds("side-chat").expect("the chat in the panel");
            // The panel is drawn after the middle, so this is its box.
            let boxed = cx.debug_bounds("composer-box").expect("its message box");
            assert_eq!(panel.size.width > aurora_theme::COLUMN_WIDTH, wide, "{panel:?}");
            assert!(boxed.left() >= panel.left(), "not the panel's box: {boxed:?} in {panel:?}");
            assert!(boxed.size.width <= aurora_theme::COLUMN_WIDTH, "{boxed:?}");
            let off = (boxed.center().x - panel.center().x).abs();
            assert!(off <= aurora_theme::stroke::HAIRLINE, "{off:?} off the middle: {boxed:?} in {panel:?}");
        }
        cx.simulate_resize(before);
        cx.run_until_parked();
    }
}
