//! Work sent from outside (`aurora agent`, `aurora mcp`, Claude Code), run by
//! this window. The rules (which program takes a task, waiting for a busy
//! chat, cancel, answers) are the engine's (`cli_delegate::outside`); here is
//! the line to the window: tasks to open, answers to the question card, and
//! the turn itself.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};
use aurora_host::Host as _;
use aurora_lib::native::{self, ResultKind, TaskMode, TaskWindow, Turns};
pub use aurora_lib::native::{BridgeState, Shown, TaskRequest};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use crate::{gate, sink, Attachments, EngineLink};

tokio::task_local! {
    /// The task the turn being started runs.
    static TASK: String;
}

pub(crate) fn current_task() -> Option<String> {
    TASK.try_with(Clone::clone).ok()
}

/// What the window says about itself, asked from the watcher's own thread.
pub struct OutsideWindow {
    /// Whether another Aurora window is open and takes the work.
    pub another_window: fn() -> bool,
    /// This program took the name `aurora agent` looks for, or let it go.
    pub name_held: fn(bool),
}

struct LinkWindow {
    tasks: async_channel::Sender<TaskRequest>,
    pump: mpsc::UnboundedSender<sink::Raw>,
    shown: Arc<Mutex<Shown>>,
    window: OutsideWindow,
}

impl TaskWindow for LinkWindow {
    fn start(&self, task: TaskRequest) {
        let id = task.id.clone();
        // Fails only once the window has stopped listening; closing then hands
        // the task back to the queue.
        if self.tasks.try_send(task).is_err() {
            native::log_warn("native-window", &format!("task {id} came while the window was closing"));
        }
    }

    fn answer(&self, turn_id: &str, tool_use_id: &str, content: String) -> Result<(), String> {
        let (done, outcome) = oneshot::channel();
        self.pump
            .send(sink::Raw::AnsweredOutside {
                turn_id: turn_id.to_string(),
                tool_use_id: tool_use_id.to_string(),
                content,
                done,
            })
            .map_err(|_| "the engine has stopped".to_string())?;
        outcome.blocking_recv().map_err(|_| "the engine has stopped".to_string())?
    }

    fn shown(&self) -> Shown {
        self.shown.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn another_window(&self) -> bool {
        (self.window.another_window)()
    }

    fn name_held(&self, held: bool) {
        (self.window.name_held)(held);
    }
}

/// The running watcher, held by the window until it closes.
#[derive(Clone)]
pub struct OutsideWork {
    runner: Arc<native::Outside>,
    shown: Arc<Mutex<Shown>>,
}

impl OutsideWork {
    /// What is on screen, for `aurora_agent_status`.
    pub fn show(&self, shown: Shown) {
        *self.shown.lock().unwrap_or_else(|p| p.into_inner()) = shown;
    }

    pub fn is_taking(&self) -> bool {
        self.runner.is_taking()
    }

    /// The chat turned out to be busy: the engine decides what that means.
    pub fn busy(&self, task: TaskRequest) {
        self.runner.reroute(task);
    }

    /// The window could not run the task: its sender is told why.
    pub fn refuse(&self, task_id: &str, why: &str) {
        self.runner.fail(task_id, why);
    }

    /// Stop taking work; what had not started goes back in the queue.
    pub fn stop(&self) {
        self.runner.stop();
    }
}

impl EngineLink {
    /// Start taking outside work. Each task arrives on the receiver, to be
    /// opened and then run with [`Self::run_task`].
    pub fn take_outside_work(
        &self,
        window: OutsideWindow,
    ) -> Result<(OutsideWork, async_channel::Receiver<TaskRequest>)> {
        let (tasks, receiver) = async_channel::unbounded();
        let shown: Arc<Mutex<Shown>> = Arc::default();
        let window = Arc::new(LinkWindow {
            tasks,
            pump: self.inner.raw.clone(),
            shown: shown.clone(),
            window,
        });
        let turns: Arc<dyn Turns> = self.inner.registry.clone();
        let runner = native::Outside::start(native::Inbox::open(), turns, window).map_err(|e| anyhow!(e))?;
        Ok((OutsideWork { runner: Arc::new(runner), shown }, receiver))
    }

    /// The model a task runs on: the one it names, else the chat's saved one,
    /// else the one Settings has selected.
    pub async fn task_model(&self, task: &TaskRequest, chat_id: &str) -> Result<String> {
        if let Some(pin) = task.model_pin() {
            return Ok(pin);
        }
        if task.thread_id.is_some() {
            let saved = self
                .call("thread_load", json!({ "threadId": chat_id }))
                .await
                .map_err(|e| anyhow!("that conversation could not be read: {e}"))?;
            if let Some(model) = saved["model"].as_str().filter(|m| !m.is_empty()) {
                return Ok(model.to_string());
            }
        }
        Ok(self.models().await?.into_iter().find(|m| m.selected).map(|m| m.selection).unwrap_or_default())
    }

    /// Run `task` as a turn of `chat_id`. A turn that cannot start closes the
    /// task with the reason, so its sender is never left waiting.
    pub async fn run_task(
        &self,
        work: &OutsideWork,
        task: &TaskRequest,
        chat_id: &str,
        model: &str,
    ) -> Result<()> {
        let attached = Attachments { plan: Some(task.mode == TaskMode::Plan), ..Default::default() };
        let turn = TASK.scope(
            task.id.clone(),
            self.start_turn(Some(&task.workspace_path), chat_id, &task.prompt, model, attached, None),
        );
        let started = gate::with_model(Arc::new(self.clone()), model, turn).await;
        let handle = match started {
            Ok((_, handle)) => handle,
            Err(error) => {
                work.refuse(&task.id, &format!("Aurora could not start this turn: {error:#}"));
                return Err(error);
            }
        };
        let runtime = self.inner.runtime.as_ref().ok_or_else(|| anyhow!("the engine has stopped"))?;
        let registry = self.inner.registry.clone();
        let (runner, id, chat) = (work.runner.clone(), task.id.clone(), chat_id.to_string());
        let opened = runtime.spawn(async move {
            while !registry.is_turn_active(&chat) && !handle.is_finished() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            runner.opened(&id);
            if let Err(error) = handle.await {
                native::log_warn("native-window", &format!("task {id}: the turn stopped: {error}"));
            }
            // Only a turn that never ran leaves the task open.
            native::close_unstarted(
                &id,
                ResultKind::Error,
                Some("Aurora could not start this turn. The reason is shown in the chat.".to_string()),
            );
        });
        drop(opened);
        Ok(())
    }
}
