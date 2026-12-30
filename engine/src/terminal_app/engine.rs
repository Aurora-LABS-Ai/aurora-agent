//! The terminal app's own engine.
//!
//! The terminal is native, like the desktop window (Alvan, 2026-12-10): it
//! starts the engine inside this process (`start_engine`, the function the
//! window and `aurora serve` call) and talks to it directly. No local web
//! address, no second program. The engine's events arrive through an
//! [`EventSink`] that puts them on a channel the screen reads; a turn is sent
//! with the same call the `agent_engine_turn` command makes: the chat, the
//! words and the mode, nothing else (the engine builds the prompt, the tools
//! and the model itself).
//!
//! The desktop app may be open at the same time with an engine of its own.
//! Chats are files on disk, so both see them; the engine keeps one chat from
//! running in two programs at once and reads a chat again when the other
//! program added to it (`agent_runtime::host::run_lock`,
//! `AgentRegistry::refresh_if_changed_on_disk`).
//!
//! Starting opens the database and the usage ledger, so it runs on its own
//! thread ([`Starting`]); the engine's work runs on its own runtime. The
//! screen's loop only reads what arrives on a channel, so drawing never waits.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::agent_runtime::host::{start_engine, AgentRegistry, EngineHost, EngineTurn, HostEmitter};
use crate::agent_runtime::ipc::AgentExecutionMode;
use crate::host_events::{EventSink, Events};

use super::transcript::Turn;

/// What the engine says, in the order it said it.
#[derive(Debug, Clone, PartialEq)]
pub enum FromEngine {
    /// One step of a running turn (`agent_event`): its `turn_id` and event.
    Event { turn_id: String, event: Value },
    Finished { turn_id: String },
    Failed { turn_id: String, error: String },
    /// A chat's checklist changed (`agent_todo_write`): the whole list, as
    /// the engine's `TodoList::to_event_payload` shapes it.
    Checklist { thread_id: String, todos: Value },
    /// A command ended (`shell-process-ended`). Every command says so, also
    /// the ordinary ones; `background` marks the ones the agent or the user
    /// left running, which are the ones to tell the agent about.
    ProcessEnded(ProcessEnded),
    /// A background command's ending was handed to a turn that then ended
    /// without reading it (`agent_process_report_leftover`).
    ReportLeftover { thread_id: String, summary: String, detail: String },
    /// The project's chats, newest first, or why they could not be read.
    Chats(Result<Vec<ChatRow>, String>),
    /// A saved chat, read for the screen.
    Opened(Result<Opened, String>),
}

/// The engine's `process::streams::ProcessEnded`, as far as the screen
/// needs it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProcessEnded {
    pub process_id: String,
    pub exit_code: Option<i64>,
    /// The chat that started it.
    pub thread_id: Option<String>,
    /// The agent's `shell_notify` choice; `None` when it made none.
    pub wake: Option<bool>,
    pub background: bool,
    /// It was stopped (by the user, the agent, a time limit, the turn
    /// ending) and did not end by itself.
    pub stopped: bool,
    pub name: Option<String>,
    pub output_file: Option<String>,
}

/// One of the project's chats, for the list.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRow {
    pub id: String,
    pub title: String,
    /// RFC 3339, as the chat's sidecar keeps it.
    pub updated_at: String,
    pub pinned: bool,
}

/// A saved chat as the screen shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub thread_id: String,
    pub title: String,
    /// Agent or Plan, when the chat recorded one.
    pub mode: Option<AgentExecutionMode>,
    /// The model the chat is on (`provider:key`), when it recorded one.
    pub model: Option<String>,
    pub turns: Vec<Turn>,
    /// Its checklist, as [`FromEngine::Checklist`] carries one.
    pub checklist: Value,
}

/// One turn to send.
#[derive(Debug, Clone)]
pub struct Send {
    pub thread_id: String,
    pub turn_id: String,
    pub message: String,
    pub mode: AgentExecutionMode,
    pub workspace: String,
    /// The model picked in the terminal for this chat (`provider:key`).
    /// `None`: the chat's own model, or Settings' for a new chat.
    pub model: Option<String>,
    /// For a turn a background command's ending starts: its one line for the
    /// transcript. `message` is then what the model reads.
    pub process_report: Option<String>,
}

/// How long quitting waits for a stopped turn to save before the process
/// goes. A turn journals every message as it happens, so what a slower stop
/// would lose is only its closing save.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The engine's events, handed to the screen. Only the three turn channels
/// are drawn today; the rest (thread lists, MCP servers, usage) have no place
/// on screen yet and are dropped here.
struct ScreenSink {
    out: Sender<FromEngine>,
}

impl EventSink for ScreenSink {
    fn emit_value(&self, event: &str, payload: Value) {
        // What every real sink does first (the LED strips follow the turn).
        crate::host_events::observe(event, &payload);
        if let Some(message) = read_event(event, &payload) {
            // The screen has closed when this fails; nothing to tell.
            let _ = self.out.send(message);
        }
    }
}

/// The running engine and the screen's line to it.
pub struct Link {
    /// `None` only while [`Drop`] shuts it down.
    runtime: Option<tokio::runtime::Runtime>,
    registry: Arc<AgentRegistry>,
    events: Events,
    out: Sender<FromEngine>,
    pub inbox: Receiver<FromEngine>,
}

impl Link {
    /// Start the engine in this process. Blocks while the database opens;
    /// call it through [`Starting`].
    fn start() -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("aurora-engine")
            .build()
            .map_err(|e| format!("Aurora could not start its engine: {e}"))?;
        let db = crate::db::Database::init().map_err(|e| {
            format!("Aurora could not open its database at {}: {e}", crate::paths::db_file().display())
        })?;
        let db: Arc<dyn crate::db::DatabaseAccess> = Arc::new(Mutex::new(db));
        let (out, inbox) = mpsc::channel();
        let events: Events = Arc::new(ScreenSink { out: out.clone() });
        // Inside the runtime: parts of the engine start background work as
        // they come up and expect one to be current.
        let engine = {
            let _inside = runtime.enter();
            start_engine(EngineHost { db, events: events.clone(), browser: None })
                .map_err(|e| format!("Aurora could not start its engine: {e:#}"))?
        };
        // Tells this start apart from the desktop app's in aurora.log.
        crate::logging::log_info("terminal", "the terminal app started its own engine");
        Ok(Self { runtime: Some(runtime), registry: engine.registry, events, out, inbox })
    }

    /// Send one turn. Its steps arrive on [`Self::inbox`]; a refusal before it
    /// starts arrives there as [`FromEngine::Failed`].
    pub fn send(&self, turn: Send) {
        let Some(runtime) = &self.runtime else { return };
        let (registry, out) = (self.registry.clone(), self.out.clone());
        let emitter = Arc::new(HostEmitter::new(self.events.clone()));
        let turn_id = turn.turn_id.clone();
        let request = EngineTurn {
            thread_id: turn.thread_id,
            message: turn.message,
            mode: Some(turn.mode),
            workspace: Some(turn.workspace),
            client: Some("terminal".to_string()),
            turn_id: Some(turn.turn_id),
            model: turn.model,
            process_report: turn.process_report,
            // The terminal wakes nothing for a sub-agent here.
            agent_report: None,
            // The terminal has no `/` pills or page picks.
            explicit_skill_keys: Vec::new(),
            attached_rule_files: Vec::new(),
            attached_selected_elements: Vec::new(),
            attached_prompt_chips: Vec::new(),
            context: None,
            // It saves a choice on the model row, as the window does.
            values: Default::default(),
            // Project chats only here.
            deep_research: false,
            // Outside work is run by a window, not the terminal.
            cli_task_id: None,
        };
        runtime.spawn(async move {
            // A turn that ran and failed has already said so as an event; the
            // screen ends a turn once, so this second word changes nothing.
            // One refused before it started says it only here.
            if let Err(error) = crate::host_commands::agent::engine_turn(registry, emitter, request).await {
                let _ = out.send(FromEngine::Failed { turn_id, error });
            }
        });
    }

    /// Stop a running turn (Esc).
    pub fn cancel(&self, turn_id: &str) {
        self.registry.cancel(turn_id);
    }

    /// Move the running command of tool call `call_id` to the background:
    /// the window's "Run in background" button. The command's id in the
    /// engine's list of running commands is its tool call's id.
    pub fn to_background(&self, call_id: &str) -> Result<(), String> {
        crate::process::streams::detach_command_stream(Some(&self.events), call_id.to_string()).map(|_| ())
    }

    /// Hand a message to the turn running in `thread_id`: the agent reads it
    /// after its current step (the window's "send while it works"). Words
    /// already waiting are joined with these.
    pub fn queue(&self, thread_id: &str, text: String) -> Result<(), String> {
        crate::host_commands::agent::enqueue_message(&self.registry, thread_id, text, None, None, None, None)
            .map(|_| ())
    }

    /// Hand a background command's ending to `thread_id`'s turn: the agent
    /// reads `detail` after its current step, and the transcript gets the one
    /// line `summary`. If the turn ends first, the engine hands it back
    /// ([`FromEngine::ReportLeftover`]).
    pub fn queue_process_report(&self, thread_id: &str, summary: &str, detail: &str) -> Result<(), String> {
        crate::host_commands::agent::enqueue_message(&self.registry, thread_id, detail.to_string(), Some(summary.to_string()), None, Some("process"), None)
            .map(|_| ())
    }

    /// Take back a message the turn ended without reading, so it can be sent
    /// as the next message instead. `None` when the turn read it.
    pub fn take_unread(&self, thread_id: &str) -> Option<String> {
        use crate::agent_runtime::types::InjectedOrigin;
        let text = self.registry.waiting_person_text(thread_id)?;
        self.registry.withdraw_queued(thread_id, |message| message.origin == InjectedOrigin::User);
        Some(text)
    }

    /// Read this project's chats; they arrive as [`FromEngine::Chats`].
    /// Archived chats and ones with no message are left out, pinned ones
    /// come first, as in the window's list.
    pub fn list_chats(&self, workspace: String) {
        let Some(runtime) = &self.runtime else { return };
        let (registry, out) = (self.registry.clone(), self.out.clone());
        runtime.spawn_blocking(move || {
            let rows = registry
                .store_for_workspace(Some(&workspace))
                .and_then(|store| store.list_summaries())
                .map(|mut chats| {
                    chats.retain(|chat| chat.archived_at.is_none() && chat.message_count > 0);
                    // Stable: each group keeps the store's newest-first order.
                    chats.sort_by_key(|chat| !chat.pinned);
                    chats
                        .into_iter()
                        .map(|chat| ChatRow { id: chat.id, title: chat.title, updated_at: chat.updated_at, pinned: chat.pinned })
                        .collect()
                })
                .map_err(|error| format!("Aurora could not read this project's chats: {error}"));
            let _ = out.send(FromEngine::Chats(rows));
        });
    }

    /// Read a saved chat for the screen; it arrives as [`FromEngine::Opened`].
    /// Read from disk, like the window opening a chat, so turns another
    /// Aurora added are in it.
    pub fn open_chat(&self, thread_id: String) {
        let Some(runtime) = &self.runtime else { return };
        let (registry, events, out) = (self.registry.clone(), self.events.clone(), self.out.clone());
        runtime.spawn(async move {
            // The checklist the app's header reads, by the same command. A
            // list that cannot be read is no list; the chat still opens.
            let checklist = crate::tools::shell_editor_todo::todo_commands::todo_list_for_thread(thread_id.clone())
                .await
                .unwrap_or(Value::Null);
            let opened = crate::host_commands::threads::thread_load(thread_id, &registry, &events)
                .await
                .and_then(|state| state.ok_or_else(|| "That chat is no longer on disk.".to_string()))
                .map(|state| Opened {
                    turns: super::transcript::from_saved(&state.messages),
                    thread_id: state.id,
                    title: state.title,
                    mode: state.execution_mode,
                    model: state.model,
                    checklist,
                })
                .map_err(|error| format!("Aurora could not open that chat: {error}"));
            let _ = out.send(FromEngine::Opened(opened));
        });
    }
}

impl Drop for Link {
    /// Quitting with a turn running stops it the way Esc does and gives it a
    /// moment to save, then lets the process go. Commands the agent moved to
    /// the background keep running, as they do when the desktop app closes.
    fn drop(&mut self) {
        let Some(runtime) = self.runtime.take() else { return };
        let running = self.registry.active_conversation_turns();
        for turn in &running {
            self.registry.cancel(&turn.turn_id);
        }
        if !running.is_empty() {
            let registry = self.registry.clone();
            runtime.block_on(async move {
                let idle = async {
                    for turn in &running {
                        registry.wait_thread_idle(&turn.thread_id).await;
                    }
                };
                if tokio::time::timeout(STOP_WAIT, idle).await.is_err() {
                    crate::logging::log_warn(
                        "terminal",
                        "a stopped turn was still saving when the terminal app closed",
                    );
                }
            });
        }
        // Not a plain drop: that waits for every blocking task, however long.
        runtime.shutdown_timeout(Duration::from_secs(1));
    }
}

/// The engine coming up on its own thread, so the first screen is not held
/// back by the database opening.
pub struct Starting {
    result: Receiver<Result<Link, String>>,
}

impl Starting {
    pub fn begin() -> Self {
        let (tx, result) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("aurora-engine-start".into()).spawn({
            let tx = tx.clone();
            move || {
                let _ = tx.send(Link::start());
            }
        });
        if let Err(error) = spawned {
            let _ = tx.send(Err(format!("Aurora could not start its engine: {error}")));
        }
        Self { result }
    }

    /// `None` while it is still starting; then the engine, or why it did not
    /// start.
    pub fn poll(&mut self) -> Option<Result<Link, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("Aurora's engine stopped while starting. aurora.log has the reason.".to_string()))
            }
        }
    }
}

/// One engine event as what the screen needs; `None` for the ones it does
/// not draw.
fn read_event(event: &str, payload: &Value) -> Option<FromEngine> {
    match event {
        "agent_event" => Some(FromEngine::Event {
            turn_id: payload["turn_id"].as_str()?.to_string(),
            event: payload["event"].clone(),
        }),
        "agent_turn_complete" => Some(FromEngine::Finished { turn_id: payload["turn_id"].as_str()?.to_string() }),
        "agent_turn_error" => Some(FromEngine::Failed {
            turn_id: payload["turnId"].as_str().or_else(|| payload["turn_id"].as_str())?.to_string(),
            error: payload["error"].as_str().unwrap_or("the turn failed").to_string(),
        }),
        "agent_todo_write" => Some(FromEngine::Checklist {
            thread_id: payload["threadId"].as_str()?.to_string(),
            todos: payload["todos"].clone(),
        }),
        "shell-process-ended" => {
            let text = |key: &str| payload[key].as_str().map(str::to_string);
            Some(FromEngine::ProcessEnded(ProcessEnded {
                process_id: text("processId")?,
                exit_code: payload["exitCode"].as_i64(),
                thread_id: text("threadId"),
                wake: payload["wake"].as_bool(),
                background: payload["background"].as_bool().unwrap_or(false),
                stopped: payload["outcome"] == "stopped",
                name: text("name"),
                output_file: text("outputFile"),
            }))
        }
        crate::agent_runtime::host::PROCESS_REPORT_LEFTOVER_EVENT => Some(FromEngine::ReportLeftover {
            thread_id: payload["threadId"].as_str()?.to_string(),
            summary: payload["summary"].as_str()?.to_string(),
            detail: payload["detail"].as_str()?.to_string(),
        }),
        _ => None,
    }
}

/// The sink the engine is handed and the channel the screen reads, with no
/// engine behind them: for tests that run a scripted turn into it.
#[cfg(test)]
pub(super) fn sink_for_tests() -> (Events, Receiver<FromEngine>) {
    let (out, inbox) = mpsc::channel();
    (Arc::new(ScreenSink { out }), inbox)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_three_turn_channels_become_screen_messages() {
        let step = read_event("agent_event", &json!({"turn_id":"t1","seq":4,"event":{"type":"text_delta","delta":"hi"}}));
        assert_eq!(step, Some(FromEngine::Event { turn_id: "t1".into(), event: json!({"type":"text_delta","delta":"hi"}) }));
        let done = read_event("agent_turn_complete", &json!({"turn_id":"t1","stop_reason":"end_turn"}));
        assert_eq!(done, Some(FromEngine::Finished { turn_id: "t1".into() }));
        let failed = read_event("agent_turn_error", &json!({"turnId":"t1","error":"cancelled"}));
        assert_eq!(failed, Some(FromEngine::Failed { turn_id: "t1".into(), error: "cancelled".into() }));
        assert_eq!(read_event("usage-updated", &Value::Null), None);
        let list = read_event("agent_todo_write", &json!({"threadId":"th","todos":[{"content":"x","status":"pending"}]}));
        assert_eq!(list, Some(FromEngine::Checklist { thread_id: "th".into(), todos: json!([{"content":"x","status":"pending"}]) }));
    }

    /// The sink is what the engine is given as its "window": an event it
    /// emits must reach the screen's channel, and one the screen does not
    /// draw must not.
    #[test]
    fn the_engines_events_reach_the_screen_through_the_sink() {
        let (out, inbox) = mpsc::channel();
        let sink: Events = Arc::new(ScreenSink { out });
        sink.emit_value("mcp_servers_changed", json!([]));
        sink.emit_value("agent_turn_complete", json!({"turn_id":"t9"}));
        assert_eq!(inbox.try_recv(), Ok(FromEngine::Finished { turn_id: "t9".into() }));
        assert!(inbox.try_recv().is_err());
    }
}
