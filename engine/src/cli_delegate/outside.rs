//! Running work sent from outside (`aurora agent`, `aurora mcp`, Claude Code's
//! mod) in a window that is not today's: the native window. The same rules as
//! `watcher.rs`, which stays the desktop app's, with the window behind a trait
//! instead of Tauri events.
//!
//! ## Which Aurora takes a task
//!
//! 1. A claim is an atomic rename of the request (`Inbox::claim`), so however
//!    many programs look, one task goes to one of them.
//! 2. A new task goes to today's app when it is open, else to the native
//!    window (`presence::hold_native`; of two, the first).
//! 3. What belongs to a task goes to the program running it, whichever that
//!    is: its cancel, its answer and a follow-up to its conversation. That
//!    program holds `<id>.owner` (`owner`), and the others leave those alone.
//! 4. Nothing claimed is left without an end. A task still waiting to start
//!    when this window closes goes back in the queue; one whose program died is
//!    closed as failed by the next program that takes the work.
//!
//! ## The names, and a today's app built before `owner`
//!
//! The native window never keeps today's presence name while idle: today's app
//! starting up waits 3 s for the window of whoever holds it. It takes it only
//! while one of its tasks is open. That is what keeps an older today's app,
//! started meanwhile, from closing the task as left over by a dead program
//! (only the name's holder does that). Such a build also takes answers and
//! follow-ups without asking: this runner reads the files as they appear, ahead
//! of that build's 120 ms settle, and says so on the task if an answer was
//! taken from under it. Its command and MCP server do not know the native
//! name, so they see the native window only while it runs a task.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use notify::{recommended_watcher, EventKind, RecursiveMode, Watcher};
use single_instance::SingleInstance;

use super::bridge::{self, BridgeState, BRIDGE_FORMAT_VERSION};
use super::inbox::{Inbox, InboxError, Transcript};
use super::ops::question;
use super::owner::{self, Owned};
use super::task::{Delivery, DeliveryOutcome, ResultKind, TaskEvent, TaskRequest};
use super::{cancel, mirror, ops, presence};

/// How often a running task's own files are looked at, beside file events.
const QUICK: Duration = Duration::from_millis(100);
/// Every this many [`QUICK`] beats the whole inbox is read.
const SWEEP_EVERY: u32 = 5;
/// What today's app writes on a task whose answer it took and could not use.
const DROPPED_ANSWER: &str = "an answer arrived, but the task has no running turn to give it to";
/// What is then said on the task, once per question.
const SEND_AGAIN: &str = "Another Aurora on this PC took that answer before this one could. \
                          The question is still open: send the answer again.";
/// How often a task waiting on a busy conversation looks again.
const BUSY_POLL: Duration = Duration::from_millis(400);

/// What the window has on screen, for the bridge file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub workspace: Option<String>,
    pub thread_id: Option<String>,
    pub thread_title: Option<String>,
    /// `providerId:modelKey`.
    pub model: Option<String>,
}

/// The engine's record of turns, as the runner needs it.
pub trait Turns: Send + Sync + 'static {
    fn is_active(&self, thread_id: &str) -> bool;
    /// The conversations with a turn running.
    fn busy_threads(&self) -> Vec<String>;
    fn cancel(&self, turn_id: &str);
    /// Give `text` (shown as `shown`) to the conversation's running turn.
    fn enqueue(&self, thread_id: &str, text: String, shown: String) -> Result<(), String>;
    /// Whether the queued message carrying `marker` still waits.
    fn is_queued(&self, thread_id: &str, marker: &str) -> bool;
    /// Take it back; `false` when the turn had read it.
    fn withdraw(&self, thread_id: &str, marker: &str) -> bool;
    /// The "Let other agents send work" switch.
    fn remote_enabled(&self) -> bool;
}

/// The window that runs the work.
pub trait TaskWindow: Send + Sync + 'static {
    /// Open the task's conversation and start its turn. Once the turn runs, or
    /// will not, say so with [`Outside::opened`].
    fn start(&self, task: TaskRequest);
    /// Give an outside answer to the question a turn waits on.
    fn answer(&self, turn_id: &str, tool_use_id: &str, content: String) -> Result<(), String>;
    fn shown(&self) -> Shown;
    /// Another Aurora window is open and takes the work.
    fn another_window(&self) -> bool;
    /// The native window's own name, when it is free to take.
    fn take_own_name(&self) -> Option<SingleInstance> {
        presence::hold_native().filter(SingleInstance::is_single)
    }
    /// Today's presence name, when it is free to take.
    fn take_name(&self) -> Option<SingleInstance> {
        presence::hold().filter(SingleInstance::is_single)
    }
    /// This program took today's presence name, or let it go.
    fn name_held(&self, _held: bool) {}
    fn publish(&self, state: &BridgeState) {
        if let Err(error) = bridge::publish(state) {
            crate::logging::log_warn("cli.outside", &format!("could not publish the bridge: {error}"));
        }
    }
}

impl Turns for crate::agent_runtime::host::AgentRegistry {
    fn is_active(&self, thread_id: &str) -> bool {
        self.is_turn_active(thread_id)
    }

    fn busy_threads(&self) -> Vec<String> {
        let mut threads: Vec<String> = self
            .active_conversation_turns()
            .into_iter()
            .map(|turn| turn.thread_id)
            .collect();
        threads.sort();
        threads
    }

    fn cancel(&self, turn_id: &str) {
        // `false`: the turn had already ended, which is what was asked for.
        self.cancel(turn_id);
    }

    fn enqueue(&self, thread_id: &str, text: String, shown: String) -> Result<(), String> {
        use crate::agent_runtime::types::InjectedOrigin;
        self.enqueue_with_agent(thread_id, text, Some(shown), None, InjectedOrigin::Delegate, None)
    }

    fn is_queued(&self, thread_id: &str, marker: &str) -> bool {
        self.is_queued(thread_id, |message| is_ours(message, marker))
    }

    fn withdraw(&self, thread_id: &str, marker: &str) -> bool {
        self.withdraw_queued(thread_id, |message| is_ours(message, marker)) > 0
    }

    fn remote_enabled(&self) -> bool {
        self.app_settings().mcp_bridge_enabled
    }
}

fn is_ours(message: &crate::agent_runtime::session::QueuedUserMessage, marker: &str) -> bool {
    message.origin == crate::agent_runtime::types::InjectedOrigin::Delegate
        && message.text.contains(marker)
}

#[derive(Default)]
struct State {
    /// The native window's name, held once it is ours until the runner stops.
    own_name: Option<SingleInstance>,
    /// Today's presence name, held while a task of ours is open.
    name: Option<SingleInstance>,
    taking: bool,
    /// Every task this runner runs and has not seen end, with its hold on it.
    mine: HashMap<String, Option<Owned>>,
    /// Questions a "send it again" was written for.
    told_again: HashSet<String>,
    /// Claimed and not yet given a turn.
    unstarted: HashSet<String>,
    /// Given to the window, its turn not yet running: task → conversation.
    opening: HashMap<String, Option<String>>,
    published: Option<BridgeState>,
}

struct Inner {
    inbox: Inbox,
    turns: Arc<dyn Turns>,
    window: Arc<dyn TaskWindow>,
    stop: AtomicBool,
    state: Mutex<State>,
}

/// The running watcher. Stops, and hands back what had not started, on drop.
pub struct Outside {
    inner: Arc<Inner>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Outside {
    pub fn start(inbox: Inbox, turns: Arc<dyn Turns>, window: Arc<dyn TaskWindow>) -> Result<Self, String> {
        std::fs::create_dir_all(inbox.dir())
            .map_err(|e| format!("could not make the task folder {}: {e}", inbox.dir().display()))?;
        let inner = Arc::new(Inner {
            inbox,
            turns,
            window,
            stop: AtomicBool::new(false),
            state: Mutex::default(),
        });
        let looping = inner.clone();
        let thread = std::thread::Builder::new()
            .name("aurora-outside-work".into())
            .spawn(move || {
                // A file event wakes the loop at once; without the watch the
                // beat alone still finds everything, only later.
                let (wake, woken) = mpsc::channel();
                let _watch = watch(looping.inbox.dir(), wake.clone());
                let mut beat = 0u32;
                let mut event = false;
                while !looping.stop.load(Ordering::Relaxed) {
                    looping.beat(event || beat % SWEEP_EVERY == 0);
                    beat = beat.wrapping_add(1);
                    event = woken.recv_timeout(QUICK).is_ok();
                    while woken.try_recv().is_ok() {}
                }
                drop(wake);
            })
            .map_err(|e| format!("could not watch for outside work: {e}"))?;
        Ok(Self { inner, thread: Mutex::new(Some(thread)) })
    }

    /// Whether this window is the one taking outside work now.
    pub fn is_taking(&self) -> bool {
        self.inner.state().taking
    }

    /// The task's turn runs now, or never will.
    pub fn opened(&self, task_id: &str) {
        let mut state = self.inner.state();
        state.opening.remove(task_id);
        state.unstarted.remove(task_id);
    }

    /// The window found the conversation busy after all: route it again.
    pub fn reroute(&self, task: TaskRequest) {
        {
            let mut state = self.inner.state();
            state.opening.remove(&task.id);
            state.unstarted.insert(task.id.clone());
        }
        let inner = self.inner.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            inner.route(task);
        });
    }

    /// Close a task the window could not run, saying why.
    pub fn fail(&self, task_id: &str, reason: &str) {
        mirror::close_unstarted_in(&self.inner.inbox, task_id, ResultKind::Error, Some(reason.to_string()));
        self.opened(task_id);
    }

    pub fn stop(&self) {
        if self.inner.stop.swap(true, Ordering::Relaxed) {
            return;
        }
        let thread = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(thread) = thread {
            if thread.join().is_err() {
                crate::logging::log_error("cli.outside", "the watcher for outside work had crashed");
            }
        }
        let mut state = self.inner.state();
        // What never ran goes back in the queue for the next Aurora.
        for id in std::mem::take(&mut state.unstarted) {
            if self.inner.inbox.outcome(&id).is_none() {
                release(&self.inner.inbox, &id);
            }
        }
        if state.published.take().is_some() {
            self.inner.window.publish(&BridgeState::window_closed());
        }
        state.taking = false;
        state.mine.clear();
        state.own_name = None;
        if state.name.take().is_some() {
            self.inner.window.name_held(false);
        }
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn beat(self: &Arc<Self>, sweep: bool) {
        if sweep {
            self.follow_taking();
            self.adopt_bound();
        }
        let mine: Vec<String> = self.state().mine.keys().cloned().collect();
        for id in &mine {
            if cancel::is_requested(&self.inbox, id) {
                self.cancel_one(id);
            }
            self.deliver_answer(id);
        }
        // A follow-up to a conversation running here is ours, whichever Aurora
        // takes new work.
        self.claim_pending(&mine);
        if !sweep {
            return;
        }
        for id in &mine {
            if self.inbox.outcome(id).is_none() {
                self.note_taken_answer(id);
                continue;
            }
            let mut state = self.state();
            state.mine.remove(id);
            state.unstarted.remove(id);
            state.opening.remove(id);
        }
        {
            let mut state = self.state();
            if state.mine.is_empty() && state.name.take().is_some() {
                self.window.name_held(false);
            }
        }
        if !self.state().taking {
            return;
        }
        self.publish();
        for id in owner::cancels_to_take(&self.inbox) {
            if !mine.contains(&id) {
                self.cancel_one(&id);
            }
        }
    }

    /// Whether new work comes here: this is the native window that has the
    /// name, and today's app is not open.
    fn follow_taking(&self) {
        let holds = {
            let mut state = self.state();
            if state.own_name.is_none() {
                state.own_name = self.window.take_own_name();
            }
            state.own_name.is_some()
        };
        let taking = holds && !self.window.another_window();
        let was = std::mem::replace(&mut self.state().taking, taking);
        if taking && !was {
            self.close_leftovers();
        }
        if !taking && was && self.state().published.take().is_some() {
            // The other window publishes its own.
            crate::logging::log_info("cli.outside", "another Aurora window takes outside work now");
        }
    }

    /// Today's presence name, held while a task of ours is open. `false` when
    /// today's app has it.
    fn take_shared_name(&self) -> bool {
        let mut state = self.state();
        if state.name.is_none() {
            state.name = self.window.take_name();
            if state.name.is_some() {
                self.window.name_held(true);
            }
        }
        state.name.is_some()
    }

    /// Turns bound to a task in this program that the runner did not claim: a
    /// follow-up the person typed. They are ours like the rest.
    fn adopt_bound(&self) {
        for id in mirror::bound_tasks() {
            if self.state().mine.contains_key(&id) || !self.inbox.claimed_path(&id).exists() {
                continue;
            }
            let owned = owner::own(&self.inbox, &id);
            if owned.is_none() {
                continue;
            }
            self.take_shared_name();
            self.state().mine.insert(id, owned);
        }
    }

    /// An older today's app took an answer it could not use: say so, once.
    fn note_taken_answer(&self, id: &str) {
        let Ok(body) = std::fs::read_to_string(self.inbox.transcript_path(id)) else {
            return;
        };
        if !body.contains(DROPPED_ANSWER) {
            return;
        }
        let events = ops::transcript::read_all(&self.inbox, id);
        let Some(open) = question::pending(&events) else {
            return;
        };
        if self.state().told_again.insert(open.tool_use_id) {
            append(&self.inbox, id, None, &TaskEvent::Notice { message: SEND_AGAIN.to_string() });
        }
    }

    /// Close what a program that is gone claimed and never ended.
    fn close_leftovers(&self) {
        let mine: HashSet<String> = self.state().mine.keys().cloned().collect();
        for id in self.inbox.claimed_ids() {
            if mine.contains(&id) || self.inbox.outcome(&id).is_some() || owner::held_elsewhere(&self.inbox, &id) {
                continue;
            }
            if mirror::close_unstarted_in(
                &self.inbox,
                &id,
                ResultKind::Error,
                Some("Aurora closed before this task finished".to_string()),
            ) {
                crate::logging::log_warn(
                    "cli.outside",
                    &format!("task {id} was left open by an earlier run; closed it as failed"),
                );
            }
        }
    }

    fn publish(&self) {
        let shown = self.window.shown();
        let busy_threads = self.turns.busy_threads();
        let mut next = BridgeState {
            version: BRIDGE_FORMAT_VERSION,
            enabled: self.turns.remote_enabled(),
            window_open: true,
            pid: std::process::id(),
            workspace: shown.workspace,
            thread_id: shown.thread_id,
            thread_title: shown.thread_title,
            model: shown.model,
            busy: !busy_threads.is_empty(),
            busy_threads,
            updated_at: String::new(),
        };
        let same = self.state().published.as_ref().is_some_and(|last| {
            serde_json::to_value(last).ok() == serde_json::to_value(&next).ok()
        });
        if same {
            return;
        }
        self.state().published = Some(next.clone());
        next.updated_at = chrono::Utc::now().to_rfc3339();
        self.window.publish(&next);
    }

    /// Claim what is ours: every new task while this window takes work, and
    /// always a follow-up to a conversation `mine` is running.
    fn claim_pending(self: &Arc<Self>, mine: &[String]) {
        let taking = self.state().taking;
        if !taking && mine.is_empty() {
            return;
        }
        let pending = match self.inbox.pending() {
            Ok(pending) => pending,
            Err(error) => {
                crate::logging::log_error("cli.outside", &format!("could not list tasks: {error}"));
                return;
            }
        };
        if pending.is_empty() {
            return;
        }
        let ours: HashSet<String> =
            mine.iter().filter_map(|id| owner::thread_of(&self.inbox, id)).collect();
        for request in pending {
            // Stopped before it was claimed: the next sweep drops it.
            if cancel::is_requested(&self.inbox, &request.id) {
                continue;
            }
            let follow_up = request.thread_id.as_deref().is_some_and(|thread| ours.contains(thread));
            if !follow_up {
                if !taking
                    || request.thread_id.as_deref().is_some_and(|thread| {
                        owner::thread_held_elsewhere(&self.inbox, thread)
                    })
                {
                    continue;
                }
                // Today's app has its name: it is open or starting, and takes it.
                if !self.take_shared_name() {
                    return;
                }
            }
            // Held before the claim, so no other program sees it without an owner.
            let Some(owned) = owner::own(&self.inbox, &request.id) else {
                continue;
            };
            let claimed = match self.inbox.claim_alone(&request.id) {
                Ok(claimed) => claimed,
                Err(InboxError::AlreadyClaimed(_)) => continue,
                Err(error) => {
                    crate::logging::log_error(
                        "cli.outside",
                        &format!("could not claim task {}: {error}", request.id),
                    );
                    continue;
                }
            };
            {
                let mut state = self.state();
                state.mine.insert(claimed.id.clone(), Some(owned));
                state.unstarted.insert(claimed.id.clone());
            }
            // Marked as opening here, in order, so two tasks for one
            // conversation never start at once.
            if !self.turns_busy(&claimed) {
                self.hand_over(claimed);
                continue;
            }
            let inner = self.clone();
            std::thread::spawn(move || inner.route(claimed));
        }
    }

    fn turns_busy(&self, request: &TaskRequest) -> bool {
        let Some(thread_id) = request.thread_id.as_deref() else {
            return false;
        };
        self.turns.is_active(thread_id)
            || self.state().opening.values().any(|t| t.as_deref() == Some(thread_id))
    }

    fn hand_over(&self, request: TaskRequest) {
        self.state().opening.insert(request.id.clone(), request.thread_id.clone());
        self.window.start(request);
    }

    fn append(&self, request: &TaskRequest, event: &TaskEvent) {
        append(&self.inbox, &request.id, request.out_path.as_ref().map(PathBuf::from), event);
    }

    fn close(&self, request: &TaskRequest, subtype: ResultKind, error: Option<String>) {
        mirror::close_unstarted_in(&self.inbox, &request.id, subtype, error);
        self.state().unstarted.remove(&request.id);
    }

    /// Whether the runner is stopping; `stop` then hands the task back.
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// What a claimed task whose conversation may be busy does.
    fn route(&self, request: TaskRequest) {
        if self.stopping() {
            return;
        }
        if !self.turns_busy(&request) {
            return self.hand_over(request);
        }
        let thread_id = request.thread_id.clone().unwrap_or_default();
        match request.delivery {
            Delivery::FailIfBusy => self.close(
                &request,
                ResultKind::Error,
                Some(
                    "That conversation is running a turn, and the task asked not to wait \
                     (fail_if_busy). Send it again when the turn ends, or use after_turn or into_turn."
                        .to_string(),
                ),
            ),
            Delivery::AfterTurn => {
                self.append(&request, &TaskEvent::Delivery {
                    outcome: DeliveryOutcome::Queued,
                    thread_id: Some(thread_id),
                    joined_task: request.thread_id.as_deref().and_then(mirror::task_for_thread),
                    reason: Some("the conversation is running a turn".to_string()),
                });
                loop {
                    std::thread::sleep(BUSY_POLL);
                    if self.stopping() {
                        return;
                    }
                    if cancel::take(&self.inbox, &request.id) {
                        return self.close(&request, ResultKind::Cancelled, None);
                    }
                    if self.inbox.outcome(&request.id).is_some() {
                        return;
                    }
                    if !self.turns_busy(&request) {
                        break;
                    }
                }
                self.hand_over(request);
            }
            Delivery::IntoTurn => self.into_turn(request, thread_id),
        }
    }

    /// Give a task to its conversation's running turn, as a mid-turn message.
    fn into_turn(&self, request: TaskRequest, thread_id: String) {
        let text = ops::sender::frame_injected(&request.sender, &request.id, &request.prompt);
        if let Err(error) = self.turns.enqueue(&thread_id, text, request.prompt.clone()) {
            return self.close(&request, ResultKind::Error, Some(format!("Aurora could not queue it: {error}")));
        }
        self.state().unstarted.remove(&request.id);
        let joined_task = mirror::task_for_thread(&thread_id);
        self.append(&request, &TaskEvent::Delivery {
            outcome: DeliveryOutcome::IntoTurn,
            thread_id: Some(thread_id.clone()),
            joined_task: joined_task.clone(),
            reason: None,
        });
        let read = |by: &Option<String>| TaskEvent::Result {
            subtype: ResultKind::Success,
            result: Some(match by {
                Some(joined) => format!("Read by the running turn of task {joined}."),
                None => "Read by the running turn.".to_string(),
            }),
            error: None,
            duration_ms: 0,
            num_turns: 0,
        };
        loop {
            std::thread::sleep(BUSY_POLL);
            if self.stopping() {
                return;
            }
            if cancel::take(&self.inbox, &request.id) {
                if self.turns.withdraw(&thread_id, &request.id) {
                    self.close(&request, ResultKind::Cancelled, None);
                } else {
                    self.append(&request, &TaskEvent::Notice {
                        message: "the running turn had already read it, so it could not be stopped".to_string(),
                    });
                    self.close(&request, ResultKind::Success, None);
                }
                return;
            }
            if !self.turns.is_queued(&thread_id, &request.id) {
                return self.append(&request, &read(&joined_task));
            }
            if !self.turns.is_active(&thread_id) {
                if self.turns.withdraw(&thread_id, &request.id) {
                    self.append(&request, &TaskEvent::Notice {
                        message: "the running turn ended before reading it; it runs as its own turn".to_string(),
                    });
                    self.state().unstarted.insert(request.id.clone());
                    return self.hand_over(request);
                }
                // The turn took it in its last moment.
                return self.append(&request, &read(&None));
            }
        }
    }

    /// Stop one task, whichever of its lives it is in.
    fn cancel_one(&self, id: &str) {
        match decide_cancel(&self.inbox, id) {
            CancelAction::Wait => {}
            CancelAction::Expire => {
                cancel::take(&self.inbox, id);
            }
            CancelAction::CloseUnstarted => {
                if cancel::take(&self.inbox, id) {
                    mirror::close_unstarted_in(&self.inbox, id, ResultKind::Cancelled, None);
                }
            }
            CancelAction::StopTurn(turn_id) => {
                if cancel::take(&self.inbox, id) {
                    self.turns.cancel(&turn_id);
                }
            }
            CancelAction::DropQueued => {
                if !cancel::take(&self.inbox, id) {
                    return;
                }
                let out_path = ops::progress::request_of(&self.inbox, id)
                    .and_then(|request| request.out_path)
                    .map(PathBuf::from);
                if let Err(error) = std::fs::remove_file(self.inbox.task_path(id)) {
                    crate::logging::log_warn("cli.outside", &format!("task {id} was not removed: {error}"));
                }
                append(&self.inbox, id, out_path, &TaskEvent::Result {
                    subtype: ResultKind::Cancelled,
                    result: None,
                    error: None,
                    duration_ms: 0,
                    num_turns: 0,
                });
            }
        }
    }

    /// Hand a waiting answer to the question it answers.
    fn deliver_answer(&self, task_id: &str) {
        let Some(file) = question::take_answer(&self.inbox, task_id) else {
            return;
        };
        let note = |message: String| {
            crate::logging::log_warn("cli.answer", &format!("task {task_id}: {message}"));
            if let Some(request) = ops::progress::request_of(&self.inbox, task_id) {
                self.append(&request, &TaskEvent::Notice { message });
            }
        };
        let Some(turn_id) = mirror::turn_for_task(task_id) else {
            return note(DROPPED_ANSWER.to_string());
        };
        if let Err(error) = self.window.answer(&turn_id, &file.tool_use_id, file.content) {
            note(format!("an answer arrived after the question had closed ({error}); it was not used"));
        }
    }
}

fn append(inbox: &Inbox, id: &str, mirror: Option<PathBuf>, event: &TaskEvent) {
    let written = Transcript::open(inbox.transcript_path(id), mirror)
        .and_then(|mut transcript| transcript.append(event));
    if let Err(error) = written {
        crate::logging::log_error("cli.outside", &format!("task {id}: {error}"));
    }
}

/// Put a claimed request back in the queue.
fn release(inbox: &Inbox, id: &str) {
    match std::fs::rename(inbox.claimed_path(id), inbox.task_path(id)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            crate::logging::log_error("cli.outside", &format!("task {id} could not be released: {error}"))
        }
    }
}

/// What stopping a task means right now (`watcher::decide_cancel`).
#[derive(Debug, PartialEq, Eq)]
enum CancelAction {
    StopTurn(String),
    DropQueued,
    /// Claimed, no turn yet: `mirror::bind` or the route consumes the marker.
    Wait,
    CloseUnstarted,
    Expire,
}

fn decide_cancel(inbox: &Inbox, id: &str) -> CancelAction {
    if let Some(turn_id) = mirror::turn_for_task(id) {
        return CancelAction::StopTurn(turn_id);
    }
    if inbox.task_path(id).exists() {
        return CancelAction::DropQueued;
    }
    if !cancel::is_expired(inbox, id) {
        return CancelAction::Wait;
    }
    if inbox.claimed_path(id).exists() && inbox.outcome(id).is_none() {
        CancelAction::CloseUnstarted
    } else {
        CancelAction::Expire
    }
}

/// Wake the loop when a request, a cancel or an answer lands in the inbox.
fn watch(dir: &Path, wake: mpsc::Sender<()>) -> Option<notify::RecommendedWatcher> {
    let watched = recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
            return;
        }
        // Not the transcripts: they are written on every step of every turn.
        let ours = event.paths.iter().any(|path| {
            let name = path.to_string_lossy();
            name.ends_with(super::task::TASK_SUFFIX)
                || name.ends_with(cancel::CANCEL_SUFFIX)
                || name.ends_with(question::ANSWER_SUFFIX)
        });
        if ours {
            // Fails only once the loop has ended.
            let _ = wake.send(());
        }
    })
    .and_then(|mut watcher| watcher.watch(dir, RecursiveMode::NonRecursive).map(|()| watcher));
    watched
        .map_err(|error| {
            crate::logging::log_warn(
                "cli.outside",
                &format!("could not watch {}, looking every 100 ms instead: {error}", dir.display()),
            );
        })
        .ok()
}

#[cfg(test)]
mod tests;
