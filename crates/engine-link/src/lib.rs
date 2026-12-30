//! The native window's line to the engine.
//!
//! The engine runs inside this process on its own tokio runtime, as in the
//! terminal app (`engine/src/terminal_app/engine.rs`). Every async method
//! does its work on that runtime, so it can be awaited from any executor.

mod aurora_chat;
mod card;
mod coalesce;
mod context;
mod asks;
mod at_once;
mod speech_commands;
mod gate;
mod retry;
pub use retry::{retry_offered, RETRY_UNDONE};
mod reports;
pub use reports::{Report, Reports, Woken};
mod host_impl;
mod live;
mod local_help;
mod outside;
pub use outside::{BridgeState, OutsideWindow, OutsideWork, Shown, TaskRequest};
mod pictures;
mod prompts;
mod queue;
mod saved;
mod shutdown;
mod side_model;
mod skill_words;
mod sink;
mod tool_text;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
/// The Phone tab's live picture (`phone_panel_watch` for a window with no IPC).
pub use aurora_lib::native::{phone_watch, PhoneWatch};
use aurora_chat_model::{
    ChatEvent, ChatSummary, Project, PromptEvent, QuestionAnswer, Transcript,
};
use aurora_lib::native::{
    self, start_engine, AgentRegistry, CommandContext, Database, DatabaseAccess, EngineHost,
    EngineTurn, Events, HostEmitter, ThreadSummary, NATIVE_WINDOW_CLIENT,
};
use serde_json::json;
use tokio::sync::mpsc;

/// What a message carries besides its words. Empty sends the words alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attachments {
    /// Picture files as they are (PNG, JPEG, GIF, WebP). Shrunk and encoded
    /// here by the engine's rules; a message may be pictures alone.
    pub pictures: Vec<Vec<u8>>,
    /// Skills, by storage key.
    pub skill_keys: Vec<String>,
    /// Project rules, by file name in `.aurora/`.
    pub rule_files: Vec<String>,
    /// The pills, saved with the message: `{kind, title, value?, path?}`.
    pub chips: Vec<serde_json::Value>,
    /// Open files, picked page elements, chipped MCP servers, `/image`:
    /// `{openFiles, activeFile, pickedElements, mcpServers, imageRequested}`.
    /// `None` when there is none of them.
    pub context: Option<serde_json::Value>,
    /// Set when a background command's ending starts the turn and not the
    /// person: the one line the chat shows. The message text is then what the
    /// model reads.
    pub report: Option<String>,
    /// Plan mode for a chat not yet written, which has no saved mode to
    /// take: `Some(true)` for Plan. `None` keeps the chat's own.
    pub plan: Option<bool>,
    /// The first message of a new Aurora Chat conversation: start it in deep
    /// research. Fixed from then on; ignored for a chat that exists.
    pub deep_research: bool,
}

/// A configured model, for the model picker.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice {
    /// What [`EngineLink::send`] takes as `model`.
    pub selection: String,
    pub name: String,
    pub provider: String,
    /// The one Settings has selected.
    pub selected: bool,
}

#[derive(Clone)]
pub struct EngineLink {
    inner: Arc<Inner>,
}

struct Inner {
    /// `None` only while [`Drop`] shuts it down.
    runtime: Option<tokio::runtime::Runtime>,
    registry: Arc<AgentRegistry>,
    events: Events,
    raw: mpsc::UnboundedSender<sink::Raw>,
    /// What the engine's named commands run against.
    commands: Arc<CommandContext>,
    listeners: host_impl::Listeners,
    /// Chat id → the saved chat as it was last read or written, which is
    /// what Retry holds it against.
    stamps: Mutex<HashMap<String, native::ChatStamp>>,
    /// Chat id → the effort, thinking and Fast chosen for its turns.
    values: Mutex<HashMap<String, serde_json::Value>>,
    /// Chat id → what `/` put on each of its messages, by item id.
    chips: Arc<Mutex<HashMap<String, MessageChips>>>,
    /// Chat id → the side panel's file tabs, and the one in front.
    open_files: Mutex<HashMap<String, (Vec<String>, Option<String>)>>,
}

/// Item id → the pills of that message.
pub type MessageChips = HashMap<String, Vec<Pill>>;
pub use saved::Pill;

impl EngineLink {
    /// Start the engine. Blocks while the database opens (not for the UI
    /// thread of a window that is already drawn).
    pub fn start() -> Result<(EngineLink, async_channel::Receiver<ChatEvent>)> {
        Self::start_with(None)
    }

    /// [`start`](Self::start) with the window's browser, which the agent's
    /// `browser_*` tools then drive. Without one there are no such tools.
    pub fn start_with(
        browser: Option<Arc<dyn native::BrowserPages>>,
    ) -> Result<(EngineLink, async_channel::Receiver<ChatEvent>)> {
        static LOGGING: Once = Once::new();
        LOGGING.call_once(native::init_logging);

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("aurora-engine")
            .build()
            .context("Aurora could not start its engine")?;
        let db = Database::init().map_err(|e| anyhow!("Aurora could not open its database: {e}"))?;
        let db: Arc<dyn DatabaseAccess> = Arc::new(Mutex::new(db));

        let (raw, inbox) = mpsc::unbounded_channel();
        let (out, events_out) = async_channel::unbounded();
        let listeners = host_impl::Listeners::default();
        let events: Events =
            Arc::new(sink::WindowSink { raw: raw.clone(), listeners: listeners.clone() });
        let engine = {
            let _inside = runtime.enter();
            start_engine(EngineHost { db: db.clone(), events: events.clone(), browser })
                .context("Aurora could not start its engine")?
        };
        let commands = Arc::new(CommandContext::new(&engine, events.clone(), db));
        let chips: Arc<Mutex<HashMap<String, MessageChips>>> = Arc::default();
        let pump = sink::Pump {
            chips: chips.clone(),
            listeners: listeners.clone(),
            out,
            registry: engine.registry.clone(),
            permissions: engine.permission_router.clone(),
        };
        runtime.spawn(pump.run(inbox));
        native::log_info("native-window", "the native window started its own engine");

        let inner = Inner {
            stamps: Mutex::default(),
            values: Mutex::default(),
            chips,
            open_files: Mutex::default(),
            runtime: Some(runtime),
            registry: engine.registry,
            events,
            raw,
            commands,
            listeners,
        };
        Ok((EngineLink { inner: Arc::new(inner) }, events_out))
    }

    /// Run `work` on the engine's runtime and wait for it from any executor.
    async fn on_engine<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let runtime = self.inner.runtime.as_ref().context("the engine has stopped")?;
        runtime.spawn(work).await.context("the engine task stopped")?
    }

    async fn all_summaries(&self, root: Option<String>) -> Result<Vec<ThreadSummary>> {
        let registry = self.inner.registry.clone();
        let mut chats = self
            .on_engine(async move {
                native::thread_list_summaries(root, None, &registry).await.map_err(|e| anyhow!(e))
            })
            .await?;
        chats.retain(|chat| chat.message_count > 0);
        Ok(chats)
    }

    async fn summaries(&self, root: Option<String>) -> Result<Vec<ThreadSummary>> {
        let mut chats = self.all_summaries(root).await?;
        chats.retain(|chat| chat.archived_at.is_none());
        Ok(chats)
    }

    /// Every project with chats (active first, then archived-only) plus the
    /// last workspace saved in `app_settings`, even if it has no chats yet.
    pub async fn projects(&self) -> Result<Vec<Project>> {
        use aurora_host::Host as _;
        let chats = self.all_summaries(None).await?;
        let last = self
            .call("get_setting", json!({ "key": "agent_last_workspace" }))
            .await
            .ok()
            .and_then(|value| value.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
        Ok(projects_of(&chats, last.as_deref()))
    }

    /// The project's chats: pinned first, then newest first.
    pub async fn chats(&self, project_root: &str) -> Result<Vec<ChatSummary>> {
        let chats = self.summaries(Some(project_root.to_string())).await?;
        Ok(listed(chats))
    }

    /// How many messages each of the project's chats holds (chat id, count).
    pub async fn message_counts(&self, project_root: &str) -> Result<Vec<(String, usize)>> {
        let chats = self.summaries(Some(project_root.to_string())).await?;
        Ok(chats.into_iter().map(|chat| (chat.id, chat.message_count)).collect())
    }

    pub async fn open_chat(&self, _project_root: &str, chat_id: &str) -> Result<Transcript> {
        // A "send again" a killed program left unfinished is put back first.
        let (registry, chat) = (self.inner.registry.clone(), chat_id.to_string());
        self.on_engine(async move {
            native::engine_recover_resend(registry, chat).await.map_err(|e| anyhow!(e))
        })
        .await?;
        // Before the read: a change between the two makes Retry refuse.
        self.stamp(chat_id).await;
        let (registry, events) = (self.inner.registry.clone(), self.inner.events.clone());
        let id = chat_id.to_string();
        let link = self.clone();
        self.on_engine(async move {
            let state = native::thread_load(id, &registry, &events)
                .await
                .map_err(|e| anyhow!("Aurora could not open that chat: {e}"))?
                .context("that chat is no longer on disk")?;
            link.chips()
                .insert(state.id.clone(), saved::pills(&state.messages));
            Ok(Transcript {
                items: saved::items(&state.messages),
                chat_id: state.id,
                title: state.title,
            })
        })
        .await
    }

    fn chips(&self) -> std::sync::MutexGuard<'_, HashMap<String, MessageChips>> {
        self.inner.chips.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// What `/` put on this chat's messages, as last read or sent.
    pub fn chips_of(&self, chat_id: &str) -> MessageChips {
        self.chips().get(chat_id).cloned().unwrap_or_default()
    }

    /// An id for a new chat. Nothing is written until the first message.
    pub async fn new_chat(&self, project_root: &str) -> Result<String> {
        anyhow::ensure!(!project_root.trim().is_empty(), "a new chat needs a project folder");
        Ok(uuid::Uuid::new_v4().to_string())
    }

    /// Start a turn; its steps arrive on the receiver. The chat keeps its
    /// own Agent or Plan mode (a new one takes Settings'). `model` is the one
    /// the window's button names; see [`gate::with_model`].
    pub async fn send(&self, project_root: &str, chat_id: &str, text: &str, model: &str) -> Result<String> {
        self.send_with(project_root, chat_id, text, model, Attachments::default()).await
    }

    /// [`send`](Self::send) with what `/` and the pills attached. A skill or
    /// rule that cannot be read ends the turn with an error that names it.
    pub async fn send_with(
        &self,
        project_root: &str,
        chat_id: &str,
        text: &str,
        model: &str,
        attached: Attachments,
    ) -> Result<String> {
        let turn = self.start_turn(Some(project_root), chat_id, text, model, attached, None);
        let started = gate::with_model(Arc::new(self.clone()), model, turn).await?;
        Ok(started.0)
    }

    /// The turn itself; only [`Self::send_with`], [`Self::send_aurora`] and
    /// [`Self::wake_with_report`] call it, behind the gate. `agent`: a
    /// sub-agent's report starts it, and `text` is that report.
    async fn start_turn(
        &self,
        project_root: Option<&str>,
        chat_id: &str,
        text: &str,
        model: &str,
        attached: Attachments,
        agent: Option<&Report>,
    ) -> Result<(String, tokio::task::JoinHandle<()>)> {
        let runtime = self.inner.runtime.as_ref().context("the engine has stopped")?;
        let report = attached.report.clone().or_else(|| agent.map(|a| a.detail.clone()));
        let name = agent.map(|a| a.agent["name"].as_str().unwrap_or("Agent").to_string());
        let (turn_id, mut turn, pictures) =
            self.prepare_turn(project_root, chat_id, text, model, attached).await?;
        // Set while a task sent from outside is being run (`outside.rs`).
        turn.cli_task_id = outside::current_task();
        if let Some(agent) = agent {
            turn.agent_report = Some(
                serde_json::from_value(json!({ "summary": agent.summary, "agent": agent.agent }))
                    .context("the sub-agent's report could not be read")?,
            );
        }
        // How many turns the chat already holds: the new one's item ids
        // follow from it, as they will when the chat is reopened.
        let number = self.turns_in(chat_id).await?;
        let mut chips = saved::slash_pills(
            turn.attached_prompt_chips
                .iter()
                .map(|chip| (chip.kind.as_str(), chip.title.as_str())),
        );
        chips.extend(turn.attached_selected_elements.iter().map(|e| {
            saved::element_pill(
                e.index,
                &e.tag_name,
                e.text.as_deref(),
                e.component.as_deref(),
                e.path.as_deref(),
                &e.selector,
                e.url.as_deref(),
            )
        }));
        if report.is_none() && !chips.is_empty() {
            let item = format!("t{number}-user");
            self.chips().entry(chat_id.to_string()).or_default().insert(item, chips);
        }
        let raw = self.inner.raw.clone();
        raw.send(sink::Raw::Begin {
            turn_id: turn_id.clone(),
            chat_id: chat_id.to_string(),
            text: text.to_string(),
            pictures,
            number,
            report,
            agent: name,
        })
        .map_err(|_| anyhow!("the engine has stopped"))?;

        let registry = self.inner.registry.clone();
        let emitter = Arc::new(HostEmitter::new(self.inner.events.clone()));
        let id = turn_id.clone();
        let (link, chat) = (self.clone(), chat_id.to_string());
        let task = runtime.spawn(async move {
            // A turn that ran and failed has already said so as an event, and
            // a turn ends once. One refused before it started says it only here.
            let run = tokio::spawn(native::engine_turn(registry, emitter, turn));
            let error = match run.await {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(panic) => Some(format!("the turn stopped unexpectedly: {panic}")),
            };
            // What the window now shows is what a later Retry holds the saved
            // chat against.
            link.stamp(&chat).await;
            if let Some(error) = error {
                let payload = json!({ "turnId": id, "error": error });
                let _ = raw.send(sink::Raw::Event { channel: "agent_turn_error".into(), payload });
            }
        });
        Ok((turn_id, task))
    }

    /// What the message box chose for this chat's turns beside the model
    /// (`None`: the saved values, as today). Said before each send, Retry,
    /// wake, `/compact` and `/suggest`.
    pub fn set_turn_values(&self, chat_id: &str, values: Option<serde_json::Value>) {
        let mut all = self.inner.values.lock().unwrap_or_else(|p| p.into_inner());
        match values {
            Some(values) => all.insert(chat_id.to_string(), values),
            None => all.remove(chat_id),
        };
    }

    /// The file tabs the side panel has open, in their order, and the one in
    /// front. They go with every message of this chat until set again
    /// (`<open_files>`); none for Aurora Chat.
    pub fn set_open_files(&self, chat_id: &str, files: Vec<String>, active: Option<String>) {
        let mut all = self.inner.open_files.lock().unwrap_or_else(|p| p.into_inner());
        if files.is_empty() {
            all.remove(chat_id);
        } else {
            all.insert(chat_id.to_string(), (files, active));
        }
    }

    /// The message's context with the chat's open files added, as today's
    /// window sends them (`useAgentWindowSend.ts`).
    fn with_open_files(&self, chat_id: &str, context: Option<serde_json::Value>) -> Option<serde_json::Value> {
        let all = self.inner.open_files.lock().unwrap_or_else(|p| p.into_inner());
        let Some((files, active)) = all.get(chat_id) else {
            return context;
        };
        let mut context = context.unwrap_or_else(|| {
            json!({ "mcpServers": [], "imageRequested": false, "pickedElements": [] })
        });
        context["openFiles"] = json!(files);
        context["activeFile"] = json!(active);
        Some(context)
    }

    fn turn_values(&self, chat_id: &str) -> Result<native::TurnValues> {
        let all = self.inner.values.lock().unwrap_or_else(|p| p.into_inner());
        match all.get(chat_id) {
            Some(values) => serde_json::from_value(values.clone())
                .context("the reasoning choice could not be read"),
            None => Ok(native::TurnValues::default()),
        }
    }

    /// Remember the saved chat as it is now; a chat not written has nothing.
    /// A running chat is left: its turn stamps it when it ends, and the engine
    /// would wait for that end, holding up whoever asked.
    async fn stamp(&self, chat_id: &str) {
        if self.inner.registry.is_turn_active(chat_id) {
            return;
        }
        let stamp = self.stamp_now(chat_id).await;
        let mut stamps = self.inner.stamps.lock().unwrap_or_else(|p| p.into_inner());
        match stamp {
            Ok(stamp) => {
                stamps.insert(chat_id.to_string(), stamp);
            }
            Err(_) => {
                stamps.remove(chat_id);
            }
        }
    }

    /// The saved chat's stamp, read on the engine's own threads.
    async fn stamp_now(&self, chat_id: &str) -> Result<native::ChatStamp> {
        let (registry, chat) = (self.inner.registry.clone(), chat_id.to_string());
        self.on_engine(async move {
            native::engine_chat_stamp(registry, chat).await.map_err(|e| anyhow!(e))
        })
        .await
    }

    /// A message as the engine takes it, with its pictures for the window.
    async fn prepare_turn(
        &self,
        project_root: Option<&str>,
        chat_id: &str,
        text: &str,
        model: &str,
        attached: Attachments,
    ) -> Result<(String, EngineTurn, Vec<aurora_chat_model::Picture>)> {
        let (mode, workspace) = place(project_root)?;
        anyhow::ensure!(!chat_id.trim().is_empty(), "a message needs a chat");
        anyhow::ensure!(
            !text.trim().is_empty() || !attached.pictures.is_empty(),
            "there is nothing to send"
        );
        let files = attached.pictures;
        let words = text.to_string();
        // Shrinking a large picture takes a while.
        let (message, pictures) = self
            .on_engine(async move {
                tokio::task::spawn_blocking(move || pictures::attach(&words, files)).await?
            })
            .await?;

        let turn_id = uuid::Uuid::new_v4().to_string();
        let mut turn = EngineTurn {
            thread_id: chat_id.to_string(),
            message,
            mode: None,
            workspace,
            client: Some(NATIVE_WINDOW_CLIENT.to_string()),
            turn_id: Some(turn_id.clone()),
            model: Some(model.to_string()).filter(|m| !m.trim().is_empty()),
            process_report: attached.report.clone(),
            explicit_skill_keys: attached.skill_keys,
            attached_rule_files: attached.rule_files,
            values: self.turn_values(chat_id)?,
            deep_research: attached.deep_research && project_root.is_none(),
            ..Default::default()
        };
        // The engine's own types for these, read from their JSON form.
        let mode = match attached.plan.filter(|_| turn.workspace.is_some()) {
            Some(plan) => Some(if plan { "plan" } else { "agent" }),
            None => mode,
        };
        if let Some(mode) = mode {
            turn.mode = serde_json::from_value(json!(mode)).context("the chat mode could not be read")?;
        }
        if !attached.chips.is_empty() {
            turn.attached_prompt_chips = serde_json::from_value(attached.chips.into())
                .context("a pill of this message could not be read")?;
        }
        // Aurora Chat has no project, and no files of one.
        let context = match project_root {
            Some(_) => self.with_open_files(chat_id, attached.context),
            None => attached.context,
        };
        if let Some(context) = context {
            // The small pills of the picked page elements, saved with the
            // message as today's window saves them (`buildSelectionPills`).
            turn.attached_selected_elements = context["pickedElements"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|entry| {
                    let mut pill = entry["element"].clone();
                    pill["index"] = entry["index"].clone();
                    serde_json::from_value(pill)
                })
                .collect::<Result<_, _>>()
                .context("a picked element of this message could not be read")?;
            turn.context = Some(
                serde_json::from_value(context).context("this message's context could not be read")?,
            );
        }
        Ok((turn_id, turn, pictures))
    }

    /// The turns a chat holds on disk; none for a chat not written yet.
    async fn turns_in(&self, chat_id: &str) -> Result<u32> {
        let (registry, events) = (self.inner.registry.clone(), self.inner.events.clone());
        let id = chat_id.to_string();
        self.on_engine(async move {
            let state = native::thread_load(id, &registry, &events)
                .await
                .map_err(|e| anyhow!("Aurora could not read that chat: {e}"))?;
            let turns = state.map_or(0, |s| s.messages.iter().filter(|m| saved::starts_turn(m)).count());
            Ok(u32::try_from(turns).unwrap_or(u32::MAX))
        })
        .await
    }

    /// Stop a turn. A turn that has already ended is left as it is.
    pub async fn stop(&self, turn_id: &str) -> Result<()> {
        let registry = self.inner.registry.clone();
        let raw = self.inner.raw.clone();
        let id = turn_id.to_string();
        self.on_engine(async move {
            // Just after `send` the engine may not have the turn yet: ask
            // again until it takes the stop or the turn has ended.
            let deadline = Instant::now() + Duration::from_secs(10);
            while !registry.cancel(&id) {
                let (answer, running) = tokio::sync::oneshot::channel();
                raw.send(sink::Raw::IsRunning { turn_id: id.clone(), answer })
                    .map_err(|_| anyhow!("the engine has stopped"))?;
                if !running.await.context("the engine has stopped")? {
                    break;
                }
                anyhow::ensure!(Instant::now() < deadline, "the engine did not take the stop");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // After the stop, so a refusal cannot send the model on.
            raw.send(sink::Raw::RefuseTurn { turn_id: id })
                .map_err(|_| anyhow!("the engine has stopped"))
        })
        .await
    }

    /// Approvals and question cards. Calling this says the window shows them;
    /// until then every one is refused. A second call replaces the first.
    pub fn prompts(&self) -> async_channel::Receiver<PromptEvent> {
        let (send, receive) = async_channel::unbounded();
        // Fails only once the engine has stopped; the receiver then just closes.
        let _ = self.inner.raw.send(sink::Raw::DrawPrompts(send));
        receive
    }

    /// Allow this one call, or refuse it.
    pub async fn answer_approval(&self, tool_use_id: &str, allow: bool) -> Result<()> {
        let tool_use_id = tool_use_id.to_string();
        self.ask_pump(|done| sink::Raw::Approve { tool_use_id, allow, done }).await
    }

    /// Answer a question card. `None` is Skip.
    pub async fn answer_questions(
        &self,
        tool_use_id: &str,
        answers: Option<Vec<QuestionAnswer>>,
    ) -> Result<()> {
        let tool_use_id = tool_use_id.to_string();
        self.ask_pump(|done| sink::Raw::Answer { tool_use_id, answers, done }).await
    }

    /// "Run in background" on a running command: the model gets its result now
    /// and the command goes on. A command's id in the engine is its tool call's
    /// id, which is the tool item's id in the transcript.
    pub async fn run_in_background(&self, tool_use_id: &str) -> Result<()> {
        use aurora_host::Host as _;
        self.call("detach_command_stream", json!({ "requestId": tool_use_id }))
            .await
            .map(drop)
            .map_err(|error| anyhow!(error))
    }

    /// Refuse everything a chat is waiting on: its view is being closed.
    pub fn refuse_chat(&self, chat_id: &str) {
        // Fails only once the engine has stopped, which refuses it all anyway.
        let _ = self.inner.raw.send(sink::Raw::RefuseChat { chat_id: chat_id.to_string() });
    }

    async fn ask_pump(
        &self,
        message: impl FnOnce(tokio::sync::oneshot::Sender<Result<(), String>>) -> sink::Raw,
    ) -> Result<()> {
        let (done, outcome) = tokio::sync::oneshot::channel();
        self.inner.raw.send(message(done)).map_err(|_| anyhow!("the engine has stopped"))?;
        outcome.await.context("the engine has stopped")?.map_err(|error| anyhow!(error))
    }

    /// The configured models.
    pub async fn models(&self) -> Result<Vec<ModelChoice>> {
        self.on_engine(async {
            tokio::task::spawn_blocking(|| {
                let catalog = aurora_lib::cli_delegate::catalog::Catalog::load()?;
                Ok(catalog
                    .entries
                    .iter()
                    .map(|e| ModelChoice {
                        selection: e.pin(),
                        name: e.display_name().to_string(),
                        provider: e.provider_label().to_string(),
                        selected: e.selected,
                    })
                    .collect())
            })
            .await?
        })
        .await
    }
}

/// A list's chats: archived and never-written ones left out, pinned first.
fn listed(mut chats: Vec<ThreadSummary>) -> Vec<ChatSummary> {
    chats.retain(|chat| chat.archived_at.is_none() && chat.message_count > 0);
    // Stable: each group keeps the engine's newest-first order.
    chats.sort_by_key(|chat| !chat.pinned);
    chats
        .into_iter()
        .map(|chat| ChatSummary { id: chat.id, title: chat.title, updated_at: chat.updated_at })
        .collect()
}

/// Where a turn runs: in a project, keeping the chat's own Agent or Plan
/// mode, or (`None`) in Aurora Chat, which has no project.
fn place(project_root: Option<&str>) -> Result<(Option<&'static str>, Option<String>)> {
    match project_root {
        Some(root) => {
            anyhow::ensure!(!root.trim().is_empty(), "a message needs a project folder");
            Ok((None, Some(root.to_string())))
        }
        None => Ok((Some("chat"), None)),
    }
}

/// The projects named by `chats` (active newest-first, then archived-only),
/// followed by `last_workspace` if present and not already listed.
fn projects_of(chats: &[ThreadSummary], last_workspace: Option<&str>) -> Vec<Project> {
    let active = chats
        .iter()
        .filter(|chat| chat.archived_at.is_none())
        .filter_map(|chat| chat.workspace_root.as_deref());
    let archived = chats
        .iter()
        .filter(|chat| chat.archived_at.is_some())
        .filter_map(|chat| chat.workspace_root.as_deref());
    distinct_projects(active.chain(archived).chain(last_workspace))
}

/// One project per folder, however its path was spelled, in first-seen order.
fn distinct_projects<'a>(roots: impl Iterator<Item = &'a str>) -> Vec<Project> {
    let mut seen = HashMap::new();
    let mut out = Vec::new();
    for root in roots.filter(|r| !r.trim().is_empty()) {
        let key = root.replace('\\', "/").trim_end_matches('/').to_lowercase();
        if seen.insert(key, ()).is_none() {
            let name = root.split(['\\', '/']).rfind(|p| !p.is_empty()).unwrap_or(root);
            out.push(Project { root: root.to_string(), name: name.to_string() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_one_project_however_it_was_spelled() {
        let found = distinct_projects([r"E:\Work\Aurora", "e:/work/aurora/", r"E:\Other", ""].into_iter());
        let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Aurora", "Other"]);
    }

    #[test]
    fn a_turn_is_a_projects_or_aurora_chats_never_half() {
        assert_eq!(place(None).unwrap(), (Some("chat"), None));
        assert_eq!(place(Some("E:/demo")).unwrap(), (None, Some("E:/demo".to_string())));
        assert!(place(Some("  ")).is_err());
    }

    #[test]
    fn projects_include_archived_only_and_last_empty_workspace() {
        let chat = |id: &str, root: &str, archived: Option<&str>| -> ThreadSummary {
            serde_json::from_value(json!({
                "id": id,
                "title": id,
                "messageCount": 2,
                "preview": "",
                "workspaceRoot": root,
                "archivedAt": archived,
                "createdAt": "2026-12-01T00:00:00Z",
                "updatedAt": "2026-12-01T00:00:00Z"
            }))
            .unwrap()
        };
        let found = projects_of(
            &[
                chat("a", r"E:\ArchivedOnly", Some("2026-12-02T00:00:00Z")),
                chat("b", r"E:\Active", None),
            ],
            Some(r"E:\EmptyLast"),
        );
        let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Active", "ArchivedOnly", "EmptyLast"]);

        // Matching the active project with different slash/case adds no duplicate.
        let deduped = projects_of(&[chat("b", r"E:\Active", None)], Some("e:/active/"));
        assert_eq!(deduped.len(), 1);
    }

    #[test]
    fn a_list_drops_archived_and_empty_chats_and_puts_pinned_first() {
        let chat = |id: &str, count: usize, more: serde_json::Value| -> ThreadSummary {
            let mut row = json!({ "id": id, "title": id, "messageCount": count, "preview": "",
                "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-01T00:00:00Z" });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(row).unwrap()
        };
        let ids: Vec<String> = listed(vec![
            chat("new", 2, json!({})),
            chat("unwritten", 0, json!({})),
            chat("put-away", 3, json!({ "archivedAt": "2026-12-02T00:00:00Z" })),
            chat("pinned", 1, json!({ "pinned": true })),
        ])
        .into_iter()
        .map(|c| c.id)
        .collect();
        assert_eq!(ids, ["pinned", "new"]);
    }
}
