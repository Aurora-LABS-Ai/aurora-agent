//! What another agent can ask Aurora to do, and what it gets back.
//!
//! ## The roster never changes; what a call can do does
//!
//! Every tool is listed whether or not Aurora is running. A client that only
//! saw tools while the app happened to be open would show an empty server on a
//! cold machine, and the agent reading it would conclude Aurora cannot do
//! anything — which is exactly backwards, since the fix is to open a window.
//!
//! So the roster is fixed at build time and the *gate* lives in the call.
//! [`aurora_agent_status`](STATUS) always answers, because it is how a caller
//! finds out what is wrong. Everything else checks
//! [`Readiness`](super::super::bridge::Readiness) first and refuses with the
//! one action that would fix it.
//!
//! ## The work is in `ops`, not here
//!
//! Each tool parses its JSON arguments, calls the matching operation in
//! [`super::super::ops`] (the same code the `aurora` command calls), and
//! renders the answer for a model to read. Nothing about dispatching,
//! progress, questions or changes is decided in this file.
//!
//! ## Descriptions are the interface
//!
//! Another model reads these strings and nothing else. They are written for
//! that reader: what the tool does, what it costs, when *not* to call it. A
//! description that undersells the cost of `aurora_agent_dispatch` produces an
//! agent that fires five tasks into someone's editor to see what sticks.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::super::bridge::{BridgeState, Readiness};
use super::super::cancel;
use super::super::catalog::Catalog;
use super::super::follow::Tail;
use super::super::inbox::Inbox;
use super::super::ops::dispatch::{self, DispatchOrder, Receipt};
use super::super::ops::{changes, followup, progress, question};
use super::super::render::summarize;
use super::super::run::collect_task_summaries;
use super::super::task::{Delivery, DeliveryOutcome, ResultKind, TaskEvent, TaskMode};
use super::super::threads::Threads;
use super::protocol::{tool_error, tool_text, Request};

/// Tool names, as one place rather than scattered string literals.
pub const STATUS: &str = "aurora_agent_status";
pub const DISPATCH: &str = "aurora_agent_dispatch";
pub const WATCH: &str = "aurora_agent_watch";
pub const PROGRESS: &str = "aurora_agent_progress";
pub const WAIT: &str = "aurora_agent_wait";
pub const ANSWER: &str = "aurora_agent_answer";
pub const CHANGES: &str = "aurora_agent_changes";
pub const CANCEL: &str = "aurora_agent_cancel";
pub const TASKS: &str = "aurora_agent_tasks";
pub const THREADS: &str = "aurora_agent_threads";
pub const MODELS: &str = "aurora_agent_models";

/// Every tool name, for the "no such tool" answer and for the test that keeps
/// this list and [`roster`] from drifting apart.
pub const ALL: &[&str] = &[
    STATUS, DISPATCH, WATCH, PROGRESS, WAIT, ANSWER, CHANGES, CANCEL, TASKS, THREADS, MODELS,
];

/// Longest tool result this server will return, in characters.
///
/// A run that touched forty files would otherwise return a transcript larger
/// than most of the context the caller has to think in. Cut at the *front* of
/// the tail rather than the end: the last thing that happened is what a caller
/// is asking about, and the opening of a long run is the part it already saw on
/// the previous call.
const MAX_RESULT_CHARS: usize = 20_000;

/// Default length of one tool's output inside a run, and the bounds a caller
/// may set with `toolChars`.
const TOOL_OUTPUT_CHARS: (u64, u64, u64) = (240, 60, 4_000);

/// How often a waiting call re-reads the transcript.
const POLL_INTERVAL: Duration = Duration::from_millis(150);

/// How long `dispatch` waits for Aurora to say what it did with a task.
const RECEIPT_WAIT: Duration = Duration::from_secs(8);

/// The sentence that tells a caller how to answer an open question.
const ANSWER_HINT: &str = "Answer it with aurora_agent_answer (task, and choice or text; \
     question when several were asked). The user can also answer it in the Agent Window.";

fn object_schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn task_property() -> Value {
    json!({ "type": "string", "description": "Task id from aurora_agent_dispatch, or any unique prefix of one. Give this or conversation." })
}

fn conversation_property() -> Value {
    json!({ "type": "string", "description": "Instead of a task: a conversation id (or unique prefix). Means the newest task in it, including a turn the user started there in the Agent Window." })
}

/// Every tool, in the order a caller meets them.
pub fn roster() -> Vec<Value> {
    vec![
        json!({
            "name": STATUS,
            "description": "\
Is Aurora available, and what is it doing right now. Call this first, and call \
it again after any other tool reports that Aurora is unavailable.

This is the only tool that works when Aurora is closed — it is how you find out \
that it is. It reports which of three things is missing (Aurora not running, the \
Agent Window not open, or the user's permission switch off) and what fixes it. \
When Aurora is available it also reports the project it has open, the \
conversation on screen and its model, which conversations are running a turn \
and what a task sent into one would do, and any task waiting for an answer.

It also gives the path of the `aurora` command, which does the same work from a \
terminal (aurora agent / progress / answer / watch / cancel), for when this \
connection drops.

Costs nothing and changes nothing.",
            "inputSchema": object_schema(json!({}), &[])
        }),
        json!({
            "name": DISPATCH,
            "description": "\
Send Aurora a task. It arrives in the Agent Window as a message and runs there, \
with file access, a shell, and a person watching who can steer or stop it. Aurora \
is told the message came from you, another agent, not from the user.

This is a real agent doing real work on someone's machine, not a query. It edits \
files, runs commands, and takes as long as the work takes. Send one task and \
follow it; do not fan out several to see which lands. If you only want to look \
without changing anything, pass mode \"plan\", which holds it to read-only tools.

Returns within a few seconds with what Aurora did with it: started, waiting for \
the conversation's running turn to end, given to the running turn, or refused \
(with the reason). Then follow it with aurora_agent_progress (small) or \
aurora_agent_watch (everything), or block with aurora_agent_wait. If Aurora asks \
you something, answer with aurora_agent_answer.

By default this starts a new conversation. Pass conversation \"latest\" to \
continue the project's most recent one, or a thread id to continue a specific \
one; Aurora then remembers everything already said, which is usually what you \
want for a follow-up. A follow-up into a conversation that is running a turn \
waits for that turn by default; delivery \"into_turn\" hands it to the running \
turn instead, the way a person types a note mid-turn.

The same dispatch exists outside MCP: `aurora agent \"<task>\" --from <your name>` \
in a terminal (--continue, --thread, --delivery, --plan, --model work the same). \
It is the fallback when this connection is not available.

To be told when the task ends instead of polling, run `aurora progress <task> \
--wait` as a background shell command if your client has them: it exits when the \
task ends or asks you something (aurora_agent_status gives the program's full path).",
            "inputSchema": object_schema(json!({
                "prompt": {
                    "type": "string",
                    "description": "What you want done, written as you would say it to a capable colleague who cannot see your screen. Aurora sees this and nothing else about why you asked."
                },
                "path": {
                    "type": "string",
                    "description": "Absolute path of the project to work in. Defaults to the project the Agent Window already has open, which is almost always the right one."
                },
                "conversation": {
                    "type": "string",
                    "description": "\"new\" (default) starts a fresh conversation. \"latest\" continues this project's most recent one. A thread id, or any unique prefix of one from aurora_agent_threads, continues that one."
                },
                "delivery": {
                    "type": "string",
                    "enum": ["after_turn", "into_turn", "fail_if_busy"],
                    "description": "Only matters when the conversation is running a turn. \"after_turn\" (default): wait for it to end, then run as its own turn with its own result. \"into_turn\": join the running turn at its next tool call; this task then ends at once and the work continues in the task it joined. \"fail_if_busy\": refuse."
                },
                "model": {
                    "type": "string",
                    "description": "Model to run on, e.g. \"glm-5.2\", or \"fireworks:glm-5.2\" when several providers serve that name. Omit to use whatever the Agent Window has selected. Names come from aurora_agent_models."
                },
                "mode": {
                    "type": "string",
                    "enum": ["agent", "plan"],
                    "description": "\"agent\" (default) has the full toolset and edits files. \"plan\" is read-only: it can look and report, and cannot change anything."
                },
                "wait": {
                    "type": "boolean",
                    "description": "Stay on the call until the task finishes. Default false. Use only for work you expect to take under a minute; otherwise use aurora_agent_wait."
                },
                "timeoutSeconds": {
                    "type": "integer",
                    "description": "How long to wait when wait is true, 5 to 600. Default 60. Hitting it does not stop the task — you get what happened so far and a cursor to carry on with."
                }
            }), &["prompt"])
        }),
        json!({
            "name": PROGRESS,
            "description": "\
How far along a task is, in a few lines: its state (queued, waiting_for_turn, \
running, waiting_for_answer, waiting_for_user, done, failed, stopped, \
delivered_into_turn), how long it has run, the chapter and checklist Aurora is \
working through, how many tools it ran, how many files it changed, what it last \
said, and the question it is waiting on, whole, with every option.

waiting_for_user means the turn ended with its checklist open: Aurora stopped \
part-way and waits to be told to go on. done means the checklist (if any) was \
finished. When the user continues the conversation in the Agent Window, that \
turn is recorded as a task that follows this one, named here under \
\"followed by\"; or pass conversation instead of task to read the newest.

A finished task's whole final answer is written to a file (answer.md), and so \
is each Canvas document it presented; the report gives their paths. A long \
answer appears in the report only as a labelled preview: read the file before \
relying on it.

The cheap way to check on a task. Use aurora_agent_watch only when you need the \
individual steps.",
            "inputSchema": object_schema(json!({ "task": task_property(), "conversation": conversation_property() }), &[])
        }),
        json!({
            "name": WAIT,
            "description": "\
Stay on the call until a task ends, or stops to ask a question, or the timeout \
passes, then return its progress (the same report as aurora_agent_progress). \
Use this instead of polling.

Timing out does not stop the task; call again to keep waiting. Keep the timeout \
under your own client's tool-call limit.",
            "inputSchema": object_schema(json!({
                "task": task_property(),
                "conversation": conversation_property(),
                "timeoutSeconds": {
                    "type": "integer",
                    "description": "How long to wait, 5 to 600. Default 300."
                }
            }), &[])
        }),
        json!({
            "name": ANSWER,
            "description": "\
Answer the question a task is waiting on (Aurora's ask_question). The waiting turn \
continues with your answer, exactly as if the user had clicked it; the card in the \
Agent Window closes with the same choice.

aurora_agent_progress shows the question with its option ids. Choose by option id \
or label; add your own words with text, alone or after a choice. When Aurora asked \
several questions, pass answers with one entry per question. Pass skip true to \
decline; Aurora then carries on with its own judgement. Decide only what is yours \
to decide: if the question is really the user's (their money, their data, their \
taste), say so to the user instead of answering for them.",
            "inputSchema": object_schema(json!({
                "task": task_property(),
                "choice": {
                    "description": "Option id or label, or a list of them when the question allows several.",
                    "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }]
                },
                "text": { "type": "string", "description": "An answer in your own words." },
                "question": { "type": "string", "description": "Which question choice/text answers, when several were asked." },
                "answers": {
                    "type": "array",
                    "description": "One entry per question, when several were asked.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": { "type": "string" },
                            "choice": { "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }] },
                            "text": { "type": "string" }
                        },
                        "required": ["question"]
                    }
                },
                "skip": { "type": "boolean", "description": "Decline to answer." }
            }), &["task"])
        }),
        json!({
            "name": WATCH,
            "description": "\
Read what a dispatched task has done, step by step, from where you left off.

Pass the cursor from the previous call to get only what is new; leave it out to \
read from the beginning, or pass tail to read only the last few events. Every \
call returns a fresh cursor, so a follow-up never repeats what you have seen.

detail \"full\" (default) lists each tool call and a short form of its result \
(a command's exit code and last lines of output; toolChars sets how long). \
detail \"summary\" leaves the tool lines out: Aurora's messages, chapters, \
checklist changes, questions and the ending only. Aurora's reasoning is never \
included.

By default it waits for something to happen rather than returning an empty \
answer. Watching never affects the task.",
            "inputSchema": object_schema(json!({
                "task": task_property(),
                "cursor": {
                    "type": "integer",
                    "description": "How much of the run you have already read. Use the cursor returned by your last call. Omit to read from the start."
                },
                "tail": {
                    "type": "integer",
                    "description": "Without a cursor: read only the last N events. For picking a finished or long run back up."
                },
                "detail": {
                    "type": "string",
                    "enum": ["full", "summary"],
                    "description": "\"full\" (default) or \"summary\" (no tool lines)."
                },
                "toolChars": {
                    "type": "integer",
                    "description": "Characters of each tool result to show with detail full, 60 to 4000. Default 240."
                },
                "wait": {
                    "type": "boolean",
                    "description": "Wait for new activity instead of returning immediately. Default true. Returns as soon as anything arrives."
                },
                "timeoutSeconds": {
                    "type": "integer",
                    "description": "How long to wait, 5 to 600. Default 30."
                },
                "conversation": conversation_property()
            }), &[])
        }),
        json!({
            "name": CHANGES,
            "description": "\
The files a task changed with Aurora's own file tools: one line per path, \
created / modified / deleted / moved, with lines added and removed.

Only that task's edits, unlike git diff, which also shows the user's changes \
and other tasks'. Files a shell command changed (a formatter, a generator, git) \
are not listed. Read a file or run git diff for the content itself.",
            "inputSchema": object_schema(json!({ "task": task_property(), "conversation": conversation_property() }), &[])
        }),
        json!({
            "name": CANCEL,
            "description": "\
Stop a dispatched task.

A task that has not started yet is dropped and never runs. One that is running \
is stopped the same way the Stop button in the Agent Window does it — the turn \
ends after the tool it is currently in returns, so a shell command already \
underway finishes first.

Work already done is not undone. Files Aurora has written stay written; stopping \
it is not a way to roll anything back.",
            "inputSchema": object_schema(json!({
                "task": { "type": "string", "description": "Task id, or any unique prefix of one." }
            }), &["task"])
        }),
        json!({
            "name": TASKS,
            "description": "\
Tasks that have been sent to Aurora, newest first, with how each one ended.

Covers everything dispatched on this machine, including work sent from a \
terminal rather than by you. Use it to find the id of something you lost track \
of, or to check whether anything is still running before sending more. Turns the \
user started in a task's conversation are listed too, as tasks that follow it. \
Task ids start with the UTC time they were sent; the times shown are this \
machine's local time with its offset.",
            "inputSchema": object_schema(json!({
                "limit": { "type": "integer", "description": "How many to list, 1 to 100. Default 20." }
            }), &[])
        }),
        json!({
            "name": THREADS,
            "description": "\
Aurora's conversations, most recently used first.

Each one is a chat with its own memory of what has been discussed. Continue one \
by passing its id to aurora_agent_dispatch as the conversation, which is how you \
ask a follow-up that builds on earlier work rather than starting over.

Scoped to the project the Agent Window has open unless you say otherwise.",
            "inputSchema": object_schema(json!({
                "path": { "type": "string", "description": "Absolute path of the project whose conversations you want. Defaults to the one the Agent Window has open." },
                "all": { "type": "boolean", "description": "List conversations from every project instead of one. Default false." },
                "limit": { "type": "integer", "description": "How many to list, 1 to 100. Default 20." }
            }), &[])
        }),
        json!({
            "name": MODELS,
            "description": "\
The models Aurora can run, grouped by the provider that serves them.

Worth reading before naming a model, because the same name is often served by \
several providers at different context sizes and prices. When that happens the \
qualified \"provider:model\" form is what aurora_agent_dispatch needs — an \
ambiguous name is refused rather than guessed at.

Omitting the model entirely is fine and common: the task then runs on whatever \
the Agent Window has selected.",
            "inputSchema": object_schema(json!({
                "query": { "type": "string", "description": "Only models whose name contains this. Omit for all of them." }
            }), &[])
        }),
    ]
}

/// Run one tool call.
///
/// The gate is applied here, once, rather than inside each tool: every tool but
/// [`STATUS`] needs the same three conditions, and a check repeated in every
/// tool is a check that will eventually be forgotten in the next one.
pub fn call(name: &str, request: &Request) -> Value {
    if name == STATUS {
        return status();
    }

    // The name is checked before the gate, and the order matters. A caller that
    // misspelled a tool must be told *that*, not that Aurora is closed —
    // otherwise it opens Aurora, tries the same wrong name, and gets a
    // different wrong answer.
    //
    // The calling model chose this name, so it is the calling model that has to
    // learn it was wrong. A JSON-RPC error would be swallowed by its client and
    // surface as a transport failure it cannot act on.
    if !ALL.contains(&name) {
        return tool_error(format!(
            "There is no tool called {name}. Aurora offers: {}.",
            ALL.join(", ")
        ));
    }

    let readiness = Readiness::check();
    let Some(state) = readiness.state() else {
        return tool_error(readiness.refusal());
    };

    match name {
        DISPATCH => dispatch_task(request, state),
        WATCH => watch(request),
        PROGRESS => progress_of(request),
        WAIT => wait_for(request),
        ANSWER => answer(request),
        CHANGES => changes_of(request),
        CANCEL => cancel_task(request),
        TASKS => tasks(request),
        THREADS => threads(request, state),
        MODELS => models(request),
        // Unreachable: `ALL` gates entry and `STATUS` returned above. Kept as a
        // result rather than a panic because a roster entry added without a
        // handler should be a bad answer to one call, not a dead server.
        other => tool_error(format!("{other} is listed but not implemented.")),
    }
}

// ── status ──────────────────────────────────────────────────────────────────

/// `aurora_agent_status` — the one call that always answers.
fn status() -> Value {
    let readiness = Readiness::check();
    let Some(state) = readiness.state() else {
        // Not an error result. The caller asked a question and got a true
        // answer; flagging it as a failure would have a careful agent report
        // that the status check broke, when what it found is that Aurora is
        // simply closed.
        return tool_text(format!(
            "Aurora is not available.\n\nstate: {}\n\n{}\n\n{}",
            readiness.label(),
            readiness.refusal(),
            cli_note(),
        ));
    };
    // The window reports its model only once a chat has sent; until then the
    // saved selection is what a task without a model runs on, and it is the
    // same answer `aurora_agent_models` gives.
    let mut state = state.clone();
    if state.model.is_none() {
        state.model = Catalog::load().ok().and_then(|catalog| catalog.selected);
    }
    let mut lines = status_lines(&state);
    lines.push(String::new());
    lines.push(cli_note());
    tool_text(lines.join("\n"))
}

/// The terminal door to the same work, with the exact program to run.
///
/// This server IS `aurora.exe` (`aurora mcp`), so its own path is the right
/// one to name, even when `aurora` is not on the caller's PATH. A caller that
/// knows it can switch doors when the MCP connection drops instead of
/// reporting that Aurora cannot be reached.
fn cli_note() -> String {
    let program = std::env::current_exe()
        .map(|path| format!("\"{}\"", path.display()))
        .unwrap_or_else(|_| "aurora".to_string());
    format!(
        "Also from a terminal: {program} agent \"<task>\" --from <your name> sends a task \
         (with --continue / --thread / --delivery / --plan / --model as here), {program} \
         progress <task> [--wait] checks it, {program} answer <task> <choice> answers its \
         question, {program} watch <task> follows it, {program} cancel <task> stops it. Same \
         tasks either way. A task sent from a terminal also starts Aurora if it is closed.\n\
         To be told when a task ends without polling: run {program} progress <task> --wait \
         as a background shell command, if your client has them. It exits when the task \
         finishes, fails, stops, or asks you a question, and your client tells you then."
    )
}

/// The ready answer, separated so it can be tested without a running app.
fn status_lines(state: &BridgeState) -> Vec<String> {
    let mut lines = vec![
        "Aurora is ready to accept work.".to_string(),
        String::new(),
        "state: ready".to_string(),
    ];
    match &state.workspace {
        Some(workspace) => lines.push(format!("project: {workspace}")),
        None => lines.push("project: none open — pass an explicit path when you dispatch".to_string()),
    }
    if let Some(title) = &state.thread_title {
        let id = state.thread_id.as_deref().unwrap_or("");
        lines.push(format!("conversation on screen: {title} ({id})"));
    }
    lines.push(format!(
        "model: {}",
        state
            .model
            .as_deref()
            .unwrap_or("unknown (the window has not reported one; a task without a model runs on the window's selection)")
    ));

    if !state.busy {
        lines.push("busy: no. A task sent now starts at once.".to_string());
    } else {
        let threads = if state.busy_threads.is_empty() {
            "a turn is running".to_string()
        } else {
            format!("a turn is running in {}", state.busy_threads.join(", "))
        };
        lines.push(format!(
            "busy: yes, {threads}. A new conversation starts at once. A task continuing a busy \
             conversation {} by default; with delivery \"into_turn\" it {}; with \
             \"fail_if_busy\" it {}.",
            dispatch::busy_rule(Delivery::AfterTurn),
            dispatch::busy_rule(Delivery::IntoTurn),
            dispatch::busy_rule(Delivery::FailIfBusy),
        ));
        // Which task each running turn is, when it is one: a dispatched task,
        // or the user's own turn in a task's conversation (a follow-up).
        let inbox = Inbox::open();
        for thread in &state.busy_threads {
            if let Some(task) = followup::latest_for_thread(&inbox, thread) {
                if let Some(found) = progress::read(&inbox, &task) {
                    if !found.state.is_final() {
                        let done = found.todo.iter().filter(|t| t.status == "completed").count();
                        let list = if found.todo.is_empty() {
                            String::new()
                        } else {
                            format!(", checklist {done} of {}", found.todo.len())
                        };
                        let who = if found.follows.is_some() { " (started by the user in the window)" } else { "" };
                        // One state per task: a turn paused on a question is
                        // listed below as waiting for an answer, not as running.
                        if found.state != progress::TaskState::WaitingForAnswer {
                            lines.push(format!("running in {thread}: task {task}{who}{list}"));
                        }
                    }
                }
            }
        }
    }

    // What is already in flight, and anything waiting on an answer, so a
    // caller sees it before piling more work on.
    if let Ok(summaries) = collect_task_summaries() {
        let inbox = Inbox::open();
        let live: Vec<&str> = summaries
            .iter()
            .filter(|task| task.status == "running" || task.status == "queued")
            .map(|task| task.id.as_str())
            .collect();
        if !live.is_empty() {
            lines.push(format!("tasks not finished: {} (see {TASKS})", live.len()));
        }
        for id in live {
            if let Some(found) = progress::read(&inbox, id) {
                if let Some(question) = &found.question {
                    let title = question
                        .title
                        .clone()
                        .unwrap_or_else(|| question.questions[0].prompt.clone());
                    lines.push(format!(
                        "waiting_for_answer: task {id} asks \"{title}\". Read it with {PROGRESS}, answer with {ANSWER}."
                    ));
                }
            }
        }
    }
    lines
}

// ── dispatch ────────────────────────────────────────────────────────────────

/// `aurora_agent_dispatch` — write a task request, report what Aurora did with
/// it, and optionally wait on it.
fn dispatch_task(request: &Request, state: &BridgeState) -> Value {
    let Some(prompt) = request.arg_str("prompt") else {
        return tool_error("dispatch needs a prompt: what you want Aurora to do, in words it can act on.");
    };

    let workspace = match dispatch::resolve_workspace(
        request.arg_str("path").as_deref(),
        state.workspace.as_deref(),
    ) {
        Ok(workspace) => workspace,
        Err(message) => return tool_error(message),
    };

    let model = match dispatch::resolve_model(request.arg_str("model").as_deref()) {
        Ok(model) => model,
        Err(message) => return tool_error(format!("{message}\n\nCall {MODELS} to see what is configured.")),
    };

    let thread_id =
        match dispatch::resolve_conversation(request.arg_str("conversation").as_deref(), &workspace) {
            Ok(thread) => thread,
            Err(message) => return tool_error(format!("{message}\n\nCall {THREADS} to see what is there.")),
        };

    let mode = match request.arg_str("mode").as_deref() {
        None | Some("agent") => TaskMode::Agent,
        Some("plan") => TaskMode::Plan,
        Some(other) => {
            return tool_error(format!(
                "mode must be \"agent\" or \"plan\", not {other:?}. \"plan\" is the read-only one."
            ))
        }
    };

    let delivery = match request.arg_str("delivery") {
        None => Delivery::AfterTurn,
        Some(text) => match Delivery::parse(&text) {
            Some(delivery) => delivery,
            None => {
                return tool_error(format!(
                    "delivery must be \"after_turn\", \"into_turn\" or \"fail_if_busy\", not {text:?}."
                ))
            }
        },
    };

    let inbox = Inbox::open();
    let task = match dispatch::send(
        &inbox,
        DispatchOrder {
            prompt,
            workspace,
            thread_id,
            model,
            mode,
            delivery,
            sender: super::sender(),
            // No `--out` equivalent. The caller is reading this through
            // `aurora_agent_watch`, and a second copy at a path it would have
            // to invent is a file nobody deletes.
            out_path: None,
        },
    ) {
        Ok(task) => task,
        Err(message) => return tool_error(message),
    };

    let receipt = dispatch::receipt(&inbox, &task.id, RECEIPT_WAIT);
    let mut lines = vec![
        format!("task: {}", task.id),
        format!("project: {}", task.workspace_path),
    ];
    if let Some(pin) = task.model_pin() {
        lines.push(format!("model: {pin}"));
    }
    if let Some(thread) = &task.thread_id {
        lines.push(format!("continuing conversation: {thread}"));
    }
    if mode == TaskMode::Plan {
        lines.push("mode: plan — read-only, it will not change any file".to_string());
    }
    lines.push(format!("delivery: {}", receipt.as_str()));

    match &receipt {
        Receipt::Rejected { reason } => {
            lines.push(format!("\nAurora did not run it: {reason}"));
            return tool_error(lines.join("\n"));
        }
        Receipt::Started { .. } => lines.push(format!(
            "\nIt is running in the Agent Window. Check on it with {PROGRESS}, block on it with \
             {WAIT}, or read every step with {WATCH} (task: {}).",
            task.id
        )),
        Receipt::Queued { .. } => lines.push(format!(
            "\nThe conversation is running a turn, so this waits and starts when that turn \
             ends. {PROGRESS} shows it as waiting_for_turn until then."
        )),
        Receipt::IntoTurn { joined_task, .. } => {
            lines.push(match joined_task {
                Some(joined) => format!(
                    "\nGiven to the running turn, which is task {joined}; Aurora reads it at its \
                     next tool call. This task is finished; follow {joined} for what happens next."
                ),
                None => "\nGiven to the running turn; Aurora reads it at its next tool call. \
                         That turn was not started through this connection, so there is no task \
                         to follow; ask the user, or dispatch again when it is done."
                    .to_string(),
            });
            return tool_text(lines.join("\n"));
        }
        Receipt::NotPickedUp => lines.push(format!(
            "\nAurora has not picked it up yet (the window may be busy starting). It runs once it \
             does; check with {PROGRESS}."
        )),
    }

    if !request.arg_bool("wait", false) {
        return tool_text(lines.join("\n"));
    }

    let timeout = Duration::from_secs(request.arg_u64("timeoutSeconds", 60, 5, 600));
    let run = read_run(&inbox.transcript_path(&task.id), 0, true, timeout, true);
    lines.push(String::new());
    lines.push(run.render(&task.id, &RenderOptions::default(), &inbox));
    tool_text(lines.join("\n"))
}

// ── progress, wait, answer, changes ─────────────────────────────────────────

/// Resolve the `task` argument, or `conversation` (its newest task, the
/// user's own follow-ups included), or the error result to return.
fn task_arg(request: &Request, inbox: &Inbox, verb: &str) -> Result<String, Value> {
    if let Some(query) = request.arg_str("task") {
        return resolve_task_id(inbox, &query).map_err(tool_error);
    }
    let Some(conversation) = request.arg_str("conversation") else {
        return Err(tool_error(format!(
            "{verb} needs a task id, or a conversation. {TASKS} lists what has been dispatched."
        )));
    };
    let thread = match Threads::load(None).map(|threads| threads.resolve(&conversation)) {
        Ok(Ok(summary)) => summary.id,
        // Not in the conversation list (an Aurora Chat thread, or a list that
        // could not be read): try it as the full id.
        _ => conversation.trim().to_string(),
    };
    followup::latest_for_thread(inbox, &thread).ok_or_else(|| {
        tool_error(format!(
            "No task has run in conversation {thread}. It has only had turns that started neither \
             from a task nor in a task's conversation."
        ))
    })
}

/// `aurora_agent_progress`
fn progress_of(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "progress") {
        Ok(id) => id,
        Err(error) => return error,
    };
    match progress::read(&inbox, &id) {
        Some(found) => tool_text(progress::render(&found, ANSWER_HINT)),
        None => tool_error(format!("No task here has the id {id:?}. Call {TASKS}.")),
    }
}

/// `aurora_agent_wait`
fn wait_for(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "wait") {
        Ok(id) => id,
        Err(error) => return error,
    };
    let timeout = Duration::from_secs(request.arg_u64("timeoutSeconds", 300, 5, 600));
    let Some(found) = progress::wait(&inbox, &id, timeout) else {
        return tool_error(format!("No task here has the id {id:?}. Call {TASKS}."));
    };
    let mut text = progress::render(&found, ANSWER_HINT);
    if !found.state.is_final() && found.state != progress::TaskState::WaitingForAnswer {
        text.push_str(&format!(
            "\n\nStill {} after waiting {}s. Call {WAIT} again to keep waiting.",
            found.state.as_str(),
            timeout.as_secs()
        ));
    }
    tool_text(text)
}

/// A string or a list of strings.
fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => vec![text.clone()],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// `aurora_agent_answer`
fn answer(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "answer") {
        Ok(id) => id,
        Err(error) => return error,
    };
    let args = request.params.get("arguments").cloned().unwrap_or(Value::Null);
    let skipped = request.arg_bool("skip", false);

    let mut choices = Vec::new();
    if let Some(list) = args.get("answers").and_then(Value::as_array) {
        for entry in list {
            choices.push(question::AnswerChoice {
                question: entry.get("question").and_then(Value::as_str).map(str::to_string),
                choices: strings(entry.get("choice").or_else(|| entry.get("choices"))),
                text: entry.get("text").and_then(Value::as_str).map(str::to_string),
            });
        }
    }
    let single = question::AnswerChoice {
        question: request.arg_str("question"),
        choices: strings(args.get("choice").or_else(|| args.get("choices"))),
        text: request.arg_str("text"),
    };
    if !single.choices.is_empty() || single.text.is_some() {
        choices.push(single);
    }

    match question::answer(&inbox, &id, &choices, skipped, Duration::from_secs(8)) {
        Ok(answered) => {
            let mut lines = vec![if skipped {
                "Skipped. Aurora carries on with its own judgement.".to_string()
            } else {
                "Answered:".to_string()
            }];
            if !skipped {
                lines.extend(answered.summary.iter().map(|line| format!("  {line}")));
            }
            lines.push(if answered.confirmed {
                format!("\nThe turn took it and continues. Follow it with {PROGRESS} or {WAIT}.")
            } else {
                format!(
                    "\nWritten, but the turn has not taken it yet. If the Agent Window is open it \
                     will within a moment. Once it has, {PROGRESS} reads `running` and no longer \
                     shows the question. Answering again before then replaces this answer; after \
                     it, a second answer is refused."
                )
            });
            tool_text(lines.join("\n"))
        }
        Err(message) => tool_error(message),
    }
}

/// `aurora_agent_changes`
fn changes_of(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "changes") {
        Ok(id) => id,
        Err(error) => return error,
    };
    let events = super::super::ops::transcript::read_all(&inbox, &id);
    tool_text(format!("task: {id}\n\n{}", changes::render(&changes::collect(&events))))
}

// ── watch ───────────────────────────────────────────────────────────────────

/// How a run is drawn for a caller.
struct RenderOptions {
    /// Leave tool lines out.
    summary: bool,
    /// Characters of each tool result.
    tool_chars: usize,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { summary: false, tool_chars: TOOL_OUTPUT_CHARS.0 as usize }
    }
}

/// `aurora_agent_watch` — read a run from a cursor.
fn watch(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "watch") {
        Ok(id) => id,
        Err(error) => return error,
    };

    let detail = request.arg_str("detail");
    let options = RenderOptions {
        summary: match detail.as_deref() {
            None | Some("full") => false,
            Some("summary") => true,
            Some(other) => return tool_error(format!("detail must be \"full\" or \"summary\", not {other:?}.")),
        },
        tool_chars: request.arg_u64(
            "toolChars",
            TOOL_OUTPUT_CHARS.0,
            TOOL_OUTPUT_CHARS.1,
            TOOL_OUTPUT_CHARS.2,
        ) as usize,
    };

    let has_cursor = request
        .params
        .get("arguments")
        .and_then(|args| args.get("cursor"))
        .is_some_and(|cursor| !cursor.is_null());
    let mut cursor = request.arg_u64("cursor", 0, 0, u64::MAX) as usize;
    if !has_cursor {
        let tail = request.arg_u64("tail", 0, 0, 10_000) as usize;
        if tail > 0 {
            let total = super::super::ops::transcript::read_all(&inbox, &id).len();
            cursor = total.saturating_sub(tail);
        }
    }
    let wait = request.arg_bool("wait", true);
    let timeout = Duration::from_secs(request.arg_u64("timeoutSeconds", 30, 5, 600));

    let run = read_run(&inbox.transcript_path(&id), cursor, wait, timeout, false);
    tool_text(run.render(&id, &options, &inbox))
}

// ── cancel ──────────────────────────────────────────────────────────────────

/// `aurora_agent_cancel` — ask a task to stop.
fn cancel_task(request: &Request) -> Value {
    let inbox = Inbox::open();
    let id = match task_arg(request, &inbox, "cancel") {
        Ok(id) => id,
        Err(error) => return error,
    };

    // Already over. Saying so beats writing a marker that expires unnoticed,
    // and it tells the caller the work it wanted stopped is already done.
    if let Some(found) = progress::read(&inbox, &id) {
        if found.state.is_final() {
            return tool_text(format!(
                "Task {id} had already finished ({}), so there was nothing to stop. Read what it \
                 did with {WATCH}.",
                found.state.as_str()
            ));
        }
    }

    match cancel::request(&inbox, &id) {
        Ok(()) => tool_text(format!(
            "Asked Aurora to stop task {id}.\n\n\
             A turn part-way through a tool ends when that tool returns, so this is not \
             instant. Anything already written to disk stays written. Confirm with {PROGRESS}, \
             which then reads \"stopped\"."
        )),
        Err(error) => tool_error(format!("The stop request could not be written: {error}")),
    }
}

// ── lists ───────────────────────────────────────────────────────────────────

/// `aurora_agent_tasks`
fn tasks(request: &Request) -> Value {
    let limit = request.arg_u64("limit", 20, 1, 100) as usize;
    let summaries = match collect_task_summaries() {
        Ok(summaries) => summaries,
        Err(error) => return tool_error(format!("The task list could not be read: {error}")),
    };

    if summaries.is_empty() {
        return tool_text("No tasks have been sent to Aurora on this machine yet.".to_string());
    }

    let total = summaries.len();
    let inbox = Inbox::open();
    let mut lines = Vec::new();
    for task in summaries.iter().take(limit) {
        // The finer state (waiting_for_user, waiting_for_answer) and whether
        // the user typed it, from the same reading progress uses.
        let found = progress::read(&inbox, &task.id);
        let state = found.as_ref().map(|p| p.state.as_str()).unwrap_or(task.status);
        let follows = found
            .as_ref()
            .and_then(|p| p.follows.clone())
            .map(|parent| format!(", typed by the user, follows {parent}"))
            .unwrap_or_default();
        lines.push(format!(
            "{}  {:<18}  {}\n    {}  (sent {}{follows})",
            task.id,
            state,
            task.prompt,
            project_name(&task.workspace_path),
            progress::local_time(&task.created_at)
        ));
    }
    if total > limit {
        lines.push(format!("\n{} more not shown.", total - limit));
    }
    tool_text(lines.join("\n"))
}

/// `aurora_agent_threads`
fn threads(request: &Request, state: &BridgeState) -> Value {
    let limit = request.arg_u64("limit", 20, 1, 100) as usize;
    let all = request.arg_bool("all", false);

    // `all` wins over an explicit path: asking for every project's
    // conversations and naming one project is a contradiction, and the broader
    // reading is the one that cannot silently hide what the caller asked for.
    let scope = if all {
        None
    } else {
        request.arg_str("path").or_else(|| state.workspace.clone())
    };

    let threads = match Threads::load(scope.as_deref()) {
        Ok(threads) => threads,
        Err(error) => return tool_error(format!("Aurora's conversations could not be read: {error}")),
    };

    if threads.all.is_empty() {
        return tool_text(match &scope {
            Some(path) => format!("No conversations in {path} yet."),
            None => "No conversations yet.".to_string(),
        });
    }

    let total = threads.all.len();
    let mut lines = match &scope {
        Some(path) => vec![format!("Conversations in {path}, most recent first:\n")],
        None => vec!["Conversations across every project, most recent first:\n".to_string()],
    };
    for summary in threads.all.iter().take(limit) {
        let model = summary.model.as_deref().unwrap_or("no model pinned");
        let busy = if state.busy_threads.iter().any(|id| *id == summary.id) {
            "  [running a turn]"
        } else {
            ""
        };
        lines.push(format!(
            "{}{busy}\n    {}  ({} messages, {}, last used {})",
            summary.id,
            summarize(&summary.title, 70),
            summary.message_count,
            model,
            summary.updated_at
        ));
    }
    if total > limit {
        lines.push(format!("\n{} more not shown.", total - limit));
    }
    tool_text(lines.join("\n"))
}

/// `aurora_agent_models`
fn models(request: &Request) -> Value {
    let catalog = match Catalog::load() {
        Ok(catalog) => catalog,
        Err(error) => return tool_error(format!("Aurora's model list could not be read: {error}")),
    };

    let query = request.arg_str("query");
    let entries = match &query {
        Some(query) => catalog.find(query, None),
        None => catalog.entries.clone(),
    };

    if entries.is_empty() {
        return tool_text(match &query {
            Some(query) => format!("No configured model matches {query:?}."),
            None => "No providers are configured in Aurora yet.".to_string(),
        });
    }

    let mut lines = Vec::new();
    let mut provider = String::new();
    for entry in &entries {
        if entry.provider_label() != provider {
            provider = entry.provider_label().to_string();
            lines.push(format!("\n{provider}"));
        }
        let mut detail = Vec::new();
        if let Some(window) = entry.context_window {
            detail.push(format!("{}k context", window / 1000));
        }
        if let Some(price) = entry.price_output_per_mtok {
            detail.push(format!("${price:.2}/M out"));
        }
        if entry.selected {
            detail.push("currently selected".to_string());
        }
        lines.push(format!(
            "  {}{}",
            entry.display_pin(),
            if detail.is_empty() { String::new() } else { format!("  ({})", detail.join(", ")) }
        ));
    }

    lines.push(
        "\nPass the qualified \"provider:model\" form to aurora_agent_dispatch when \
         two providers serve the same name."
            .to_string(),
    );
    tool_text(lines.join("\n"))
}

// ── reading a run ───────────────────────────────────────────────────────────

/// What a read of a transcript found.
struct Run {
    /// Events after the caller's cursor.
    events: Vec<TaskEvent>,
    /// Events consumed in total — the cursor for the next call.
    cursor: usize,
    /// Whether the run has ended.
    done: bool,
    /// True when the wait expired with nothing new.
    quiet: bool,
    /// True when nothing has claimed the task yet.
    unstarted: bool,
    /// The question it is waiting on, read from the whole run.
    question: Option<question::PendingQuestion>,
}

/// Read a transcript from `cursor`, optionally waiting for something to happen.
///
/// Waiting stops at the first new event rather than at the end of the run: a
/// caller that asked to be told when something happens has been told, and
/// holding the call open until the whole task finishes would make every wait
/// last as long as the work. `until_done` (a waiting dispatch) instead holds
/// until the run ends, or asks a question, or the clock runs out.
fn read_run(transcript: &Path, cursor: usize, wait: bool, timeout: Duration, until_done: bool) -> Run {
    let deadline = Instant::now() + timeout;
    let mut tail = Tail::new(transcript.to_path_buf());
    let mut all: Vec<TaskEvent> = Vec::new();

    loop {
        if let Ok(fresh) = tail.poll() {
            all.extend(fresh);
        }
        let done = all.iter().any(|event| matches!(event, TaskEvent::Result { .. }));
        let asking = question::pending(&all).is_some();
        let woke = if until_done { asking } else { all.len() > cursor };

        if !wait || done || woke || Instant::now() >= deadline {
            let unstarted = all.is_empty();
            let question = question::pending(&all);
            let events = all.split_off(cursor.min(all.len()));
            return Run {
                cursor: cursor + events.len(),
                quiet: events.is_empty() && !done,
                events,
                done,
                unstarted,
                question,
            };
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

impl Run {
    /// The whole answer a watch (or a waiting dispatch) returns.
    fn render(&self, task_id: &str, options: &RenderOptions, inbox: &Inbox) -> String {
        let mut out = String::new();

        if self.unstarted {
            let queued = inbox.task_path(task_id).exists();
            out.push_str(if queued {
                "Aurora has not picked this up yet. The Agent Window takes a task within a second \
                 or two of it being sent, so this usually means the window is still starting.\n\n"
            } else {
                "Aurora has picked this up and is opening its conversation.\n\n"
            });
        } else if self.quiet {
            out.push_str("Nothing new happened while waiting. The task is still running.\n\n");
        }

        let body = render_events(&self.events, options);
        if !body.is_empty() {
            out.push_str(&body);
            out.push_str("\n\n");
        }

        if let Some(question) = &self.question {
            out.push_str(&progress::render_question(question, ANSWER_HINT));
            out.push_str("\n\n");
        }

        out.push_str(&format!("cursor: {}\n", self.cursor));
        let followed = followup::followed_by(inbox, task_id);
        if let (true, Some(newest)) = (self.done, followed.last()) {
            out.push_str(&format!(
                "The run has ended, and the user then continued this conversation in the Agent \
                 Window as task {newest}. Follow that task for what happened next."
            ));
        } else if self.done {
            out.push_str(&format!("The run has ended. Nothing further will be added for task {task_id}."));
        } else if self.question.is_some() {
            out.push_str(&format!("Waiting for an answer. Nothing happens on task {task_id} until it gets one."));
        } else {
            out.push_str(&format!(
                "Still running. Call {WATCH} again with task {task_id} and cursor {} for what \
                 comes next, or {WAIT} to block until it ends.",
                self.cursor
            ));
        }
        out
    }
}

/// The last `chars` characters of `text`, from a line start, flattened.
fn tail_lines(text: &str, chars: usize) -> String {
    let trimmed = text.trim_end();
    let count = trimmed.chars().count();
    let kept: String = if count > chars {
        let start: String = trimmed.chars().skip(count - chars).collect();
        match start.find('\n') {
            Some(newline) => format!("…{}", &start[newline..]),
            None => format!("…{start}"),
        }
    } else {
        trimmed.to_string()
    };
    kept.replace('\n', " ⏎ ")
}

/// A tool's result, shortened to the part a reader acts on.
///
/// A command's exit code and the END of its output (where a build says
/// whether it passed); an edit's own message; an error's text. The first
/// characters of the raw JSON envelope said none of those.
fn render_tool_result(content: &str, chars: usize) -> String {
    let Ok(value) = serde_json::from_str::<Value>(content) else {
        return summarize(content, chars);
    };
    let Some(object) = value.as_object() else {
        return summarize(content, chars);
    };

    if object.contains_key("exitCode") || object.contains_key("stdout") {
        let code = match object.get("exitCode") {
            Some(Value::Number(code)) => format!("exit {code}"),
            _ => "no exit code".to_string(),
        };
        let mut head = code;
        if object.get("timedOut").and_then(Value::as_bool) == Some(true) {
            head.push_str(", timed out");
        }
        let mut output = String::new();
        for key in ["stdout", "stderr", "output"] {
            if let Some(text) = object.get(key).and_then(Value::as_str) {
                if !text.trim().is_empty() {
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(text);
                }
            }
        }
        return if output.trim().is_empty() {
            head
        } else {
            format!("{head} · {}", tail_lines(&output, chars))
        };
    }

    for key in ["error", "message", "chapter"] {
        if let Some(text) = object.get(key).and_then(Value::as_str) {
            return summarize(text, chars);
        }
    }
    summarize(content, chars)
}

/// Turn transcript events into something a model reads as a narrative.
///
/// Runs of assistant text are joined into one block rather than left as the
/// deltas they arrive as, and reasoning is dropped entirely: it is the largest
/// thing in a transcript and the least useful to somebody asking what was
/// *done*.
fn render_events(events: &[TaskEvent], options: &RenderOptions) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut names: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();

    // Assistant text arrives as deltas. Flushing on the next non-text event
    // rebuilds the paragraph the person in front of Aurora actually saw.
    fn flush(text: &mut String, lines: &mut Vec<String>) {
        let whole = text.trim();
        if !whole.is_empty() {
            lines.push(format!("Aurora: {whole}"));
        }
        text.clear();
    }

    for event in events {
        match event {
            TaskEvent::Text { text: delta } => text.push_str(delta),

            // Reasoning is deliberately not rendered. See the function docs.
            TaskEvent::Thinking { .. } => {}

            TaskEvent::Dispatch { workspace_path, model, .. } => {
                flush(&mut text, &mut lines);
                lines.push(format!(
                    "Started in {}{}",
                    workspace_path,
                    model.as_deref().map(|model| format!(" on {model}")).unwrap_or_default()
                ));
            }

            TaskEvent::Delivery { outcome, joined_task, .. } => {
                flush(&mut text, &mut lines);
                lines.push(match (outcome, joined_task) {
                    (DeliveryOutcome::Queued, _) => {
                        "Waiting: the conversation was running a turn; this starts when it ends.".to_string()
                    }
                    (DeliveryOutcome::IntoTurn, Some(joined)) => {
                        format!("Given to the running turn of task {joined}.")
                    }
                    (DeliveryOutcome::IntoTurn, None) => "Given to the running turn.".to_string(),
                });
            }

            TaskEvent::Tool { tool_use_id, name, input } => {
                names.insert(tool_use_id.as_str(), name.as_str());
                flush(&mut text, &mut lines);
                if name == "chapter" {
                    if let Some(title) = input.get("title").and_then(Value::as_str) {
                        lines.push(format!("— chapter: {}", title.trim()));
                    }
                    continue;
                }
                if name == question::ASK_TOOL {
                    lines.push("  asked a question (shown in full below while it is open)".to_string());
                    continue;
                }
                if !options.summary {
                    lines.push(format!("  ran {name} {}", summarize(&input.to_string(), 160)));
                }
            }

            TaskEvent::ToolResult { tool_use_id, name, ok, content, .. } => {
                flush(&mut text, &mut lines);
                let name = names.get(tool_use_id.as_str()).copied().unwrap_or(name.as_str());
                if name == question::ASK_TOOL {
                    lines.push(format!("  answered: {}", summarize(content, 300)));
                    continue;
                }
                if options.summary {
                    if matches!(name, "TaskCreate" | "TaskUpdate") {
                        if let Some(message) = serde_json::from_str::<Value>(content)
                            .ok()
                            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
                        {
                            lines.push(format!("  checklist: {}", summarize(&message, 200)));
                        }
                    }
                    continue;
                }
                lines.push(format!(
                    "  {} {name}: {}",
                    if *ok { "->" } else { "FAILED" },
                    render_tool_result(content, options.tool_chars)
                ));
            }

            TaskEvent::Notice { message } => {
                flush(&mut text, &mut lines);
                lines.push(format!("  note: {message}"));
            }

            // Token counts are Aurora's own accounting. A caller deciding what
            // to do next has no use for them, and they would appear between
            // every pair of lines.
            TaskEvent::Usage { .. } => {}

            TaskEvent::Result { subtype, result, error, duration_ms, num_turns } => {
                flush(&mut text, &mut lines);
                let outcome = match subtype {
                    ResultKind::Success => "finished".to_string(),
                    ResultKind::Cancelled => "was stopped".to_string(),
                    ResultKind::Error => {
                        format!("failed: {}", error.as_deref().unwrap_or("no reason was reported"))
                    }
                };
                lines.push(format!(
                    "\nThe task {outcome} after {} and {num_turns} model {}.",
                    progress::human_duration(*duration_ms),
                    if *num_turns == 1 { "call" } else { "calls" }
                ));
                if let Some(answer) = result.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                    lines.push(format!("\nWhat it said at the end:\n{answer}"));
                }
            }
        }
    }
    flush(&mut text, &mut lines);

    cap_from_the_front(&lines.join("\n"))
}

/// Trim a long run from the top, keeping the end.
///
/// The end is what the caller asked about; the beginning is what it read last
/// time. Cutting the other way would return the part it already has and drop
/// the answer.
fn cap_from_the_front(body: &str) -> String {
    if body.chars().count() <= MAX_RESULT_CHARS {
        return body.to_string();
    }
    let kept: String = body.chars().skip(body.chars().count() - MAX_RESULT_CHARS).collect();
    // Start at a line boundary so the first line is not half a sentence.
    let kept = match kept.find('\n') {
        Some(newline) => &kept[newline + 1..],
        None => &kept[..],
    };
    format!("[the earlier part of this run is not shown; pass tail or a cursor to page]\n{kept}")
}

/// The last path segment, for naming a project without a column of absolute path.
fn project_name(path: &str) -> String {
    PathBuf::from(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// Resolve a task id or unique prefix against the task directory.
fn resolve_task_id(inbox: &Inbox, query: &str) -> Result<String, String> {
    let query = query.trim();
    if inbox.transcript_path(query).exists() {
        return Ok(query.to_string());
    }

    let summaries =
        collect_task_summaries().map_err(|error| format!("The task list could not be read: {error}"))?;
    let matches: Vec<&str> = summaries
        .iter()
        .map(|task| task.id.as_str())
        .filter(|id| id.starts_with(query))
        .collect();

    match matches.len() {
        1 => Ok(matches[0].to_string()),
        0 => Err(format!(
            "No task here has the id {query:?}. Call {TASKS} to see what has been dispatched."
        )),
        _ => Err(format!(
            "{query:?} matches {} tasks: {}. Use the full id.",
            matches.len(),
            matches.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call_request(name: &str, arguments: Value) -> Request {
        serde_json::from_value(json!({
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .expect("parses")
    }

    fn state() -> BridgeState {
        BridgeState {
            version: super::super::super::bridge::BRIDGE_FORMAT_VERSION,
            enabled: true,
            window_open: true,
            pid: 1,
            workspace: Some(env!("CARGO_MANIFEST_DIR").to_string()),
            thread_id: None,
            thread_title: None,
            model: None,
            busy: false,
            busy_threads: Vec::new(),
            updated_at: "2026-09-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn every_tool_is_listed_with_a_schema() {
        // A tool without an inputSchema is silently unusable in most clients.
        let roster = roster();
        assert_eq!(roster.len(), ALL.len());
        for tool in &roster {
            assert!(tool["name"].is_string(), "a tool has no name");
            let description = tool["description"].as_str().expect("description");
            assert!(description.len() > 80, "{} has a description too short to choose by", tool["name"]);
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn the_roster_matches_the_dispatch_table() {
        // A tool listed but not handled answers "there is no tool called that"
        // to a caller that read its description one message earlier. This runs
        // on a machine where Aurora may or may not be up, so it asserts only
        // that every listed name is *recognised* — not that the call succeeds.
        let listed: Vec<String> = roster()
            .iter()
            .map(|tool| tool["name"].as_str().expect("name").to_string())
            .collect();
        assert_eq!(listed.len(), ALL.len());
        for name in &listed {
            assert!(ALL.contains(&name.as_str()), "{name} is listed but not in ALL");
            // Arguments that cannot touch a real task, so a machine with Aurora
            // open runs nothing.
            let result = call(name, &call_request(name, json!({ "task": "no-such-task-for-tests" })));
            let text = result["content"][0]["text"].as_str().expect("text");
            assert!(!text.contains("is listed but not implemented"), "{name} is listed but has no handler");
        }
    }

    #[test]
    fn an_unknown_tool_names_the_real_ones() {
        let result = call("aurora_do_the_thing", &call_request("x", json!({})));
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().expect("text");
        assert!(text.contains(STATUS));
        assert!(text.contains(ANSWER));
    }

    #[test]
    fn status_is_never_an_error_result() {
        let result = call(STATUS, &call_request(STATUS, json!({})));
        assert_eq!(result["isError"], false);
    }

    #[test]
    fn a_caller_learns_the_terminal_door_too() {
        // Whatever state Aurora is in, status names the CLI and its commands,
        // and so do the server's instructions and the dispatch description.
        let result = call(STATUS, &call_request(STATUS, json!({})));
        let text = result["content"][0]["text"].as_str().unwrap();
        for command in ["agent \"<task>\"", "progress <task>", "answer <task>", "--from"] {
            assert!(text.contains(command), "status does not mention {command}: {text}");
        }
        assert!(super::super::protocol::INSTRUCTIONS.contains("aurora agent"));
        let dispatch = roster().into_iter().find(|tool| tool["name"] == DISPATCH).unwrap();
        assert!(dispatch["description"].as_str().unwrap().contains("aurora agent"));
    }

    #[test]
    fn status_always_names_a_model_and_explains_a_busy_conversation() {
        let mut busy = state();
        busy.busy = true;
        busy.busy_threads = vec!["01JTHREAD".to_string()];
        let text = status_lines(&busy).join("\n");
        assert!(text.contains("model: unknown"));
        assert!(text.contains("01JTHREAD"));
        assert!(text.contains("into_turn"));
        assert!(text.contains("waits for the running turn"));
        // The old line promised a queue that did not exist.
        assert!(!text.contains("queued behind it"));
    }

    #[test]
    fn dispatch_without_a_prompt_says_so() {
        let result = dispatch_task(&call_request(DISPATCH, json!({})), &state());
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().expect("text").contains("prompt"));
    }

    #[test]
    fn dispatch_rejects_a_mode_it_does_not_have() {
        let request = call_request(DISPATCH, json!({ "prompt": "x", "mode": "build" }));
        let text = dispatch_task(&request, &state())["content"][0]["text"].as_str().unwrap().to_string();
        assert!(text.contains("agent") && text.contains("plan"));
    }

    #[test]
    fn dispatch_rejects_a_delivery_it_does_not_have() {
        let request = call_request(DISPATCH, json!({ "prompt": "x", "delivery": "whenever" }));
        let result = dispatch_task(&request, &state());
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().unwrap().contains("into_turn"));
    }

    #[test]
    fn text_deltas_are_rejoined_into_a_paragraph() {
        let events = vec![
            TaskEvent::Text { text: "I looked at ".to_string() },
            TaskEvent::Text { text: "the config".to_string() },
        ];
        assert_eq!(render_events(&events, &RenderOptions::default()), "Aurora: I looked at the config");
    }

    #[test]
    fn reasoning_never_reaches_the_caller() {
        let events = vec![
            TaskEvent::Thinking { text: "the user probably means".to_string() },
            TaskEvent::Text { text: "Done.".to_string() },
        ];
        let rendered = render_events(&events, &RenderOptions::default());
        assert!(!rendered.contains("probably means"));
        assert_eq!(rendered, "Aurora: Done.");
    }

    #[test]
    fn a_failed_tool_is_marked_as_one() {
        let events = vec![TaskEvent::ToolResult {
            tool_use_id: "t1".to_string(),
            name: "shell_execute".to_string(),
            ok: false,
            content: "cargo: command not found".to_string(),
            truncated_from: None,
        }];
        let rendered = render_events(&events, &RenderOptions::default());
        assert!(rendered.contains("FAILED"));
        assert!(rendered.contains("command not found"));
    }

    #[test]
    fn a_command_result_shows_its_exit_code_and_its_ending() {
        // The gradle run in the field report: the first 240 characters of the
        // envelope ended before the exit code and the test count.
        let mut stdout = "> Task :compile\n".repeat(400);
        stdout.push_str("BUILD SUCCESSFUL\n56 tests completed, 0 failed\n");
        let content = json!({
            "success": true, "type": "inline", "command": "gradle test",
            "stdout": stdout, "stderr": "", "exitCode": 0
        })
        .to_string();
        let shown = render_tool_result(&content, 240);
        assert!(shown.starts_with("exit 0"), "{shown}");
        assert!(shown.contains("56 tests completed, 0 failed"), "{shown}");
    }

    #[test]
    fn summary_detail_leaves_tool_lines_out() {
        let events = vec![
            TaskEvent::Tool { tool_use_id: "a".into(), name: "chapter".into(), input: json!({ "title": "Build the router" }) },
            TaskEvent::Tool { tool_use_id: "b".into(), name: "grep".into(), input: json!({ "pattern": "x" }) },
            TaskEvent::ToolResult { tool_use_id: "b".into(), name: "grep".into(), ok: true, content: "3 matches".into(), truncated_from: None },
            TaskEvent::Text { text: "Found it.".into() },
        ];
        let rendered = render_events(&events, &RenderOptions { summary: true, tool_chars: 240 });
        assert!(rendered.contains("chapter: Build the router"));
        assert!(rendered.contains("Aurora: Found it."));
        assert!(!rendered.contains("grep"));
    }

    #[test]
    fn the_final_answer_is_carried_through() {
        let events = vec![TaskEvent::Result {
            subtype: ResultKind::Success,
            result: Some("The test was failing on a stale mock.".to_string()),
            error: None,
            duration_ms: 95_000,
            num_turns: 4,
        }];
        let rendered = render_events(&events, &RenderOptions::default());
        assert!(rendered.contains("1m 35s"));
        assert!(rendered.contains("4 model calls"));
        assert!(rendered.contains("stale mock"));
    }

    #[test]
    fn a_cancelled_run_reads_as_stopped_not_failed() {
        let events = vec![TaskEvent::Result {
            subtype: ResultKind::Cancelled,
            result: None,
            error: None,
            duration_ms: 3_000,
            num_turns: 1,
        }];
        let rendered = render_events(&events, &RenderOptions::default());
        assert!(rendered.contains("was stopped"));
        assert!(!rendered.contains("failed"));
        assert!(rendered.contains("1 model call"), "singular for one call");
    }

    #[test]
    fn a_long_run_keeps_its_ending() {
        let body = format!("{}\nTHE LAST LINE", "x".repeat(MAX_RESULT_CHARS * 2));
        let capped = cap_from_the_front(&body);
        assert!(capped.contains("THE LAST LINE"));
        assert!(capped.contains("earlier part"));
        assert!(capped.chars().count() < body.chars().count());
    }

    #[test]
    fn a_short_run_is_left_alone() {
        assert_eq!(cap_from_the_front("two lines\nhere"), "two lines\nhere");
    }

    #[test]
    fn an_open_question_is_shown_whole_in_a_watch() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::at(dir.path());
        let mut transcript = inbox.transcript("t1").unwrap();
        transcript
            .append(&TaskEvent::Tool {
                tool_use_id: "q".into(),
                name: "ask_question".into(),
                input: json!({
                    "title": "Resolve destructive-confirmation policy",
                    "questions": [{ "id": "confirmation_policy", "prompt": "Which rule?",
                        "options": [{ "id": "always", "label": "Ask every time" },
                                    { "id": "once", "label": "Ask once per session" }] }]
                }),
            })
            .unwrap();
        let run = read_run(&inbox.transcript_path("t1"), 0, false, Duration::from_millis(1), false);
        let text = run.render("t1", &RenderOptions::default(), &inbox);
        assert!(text.contains("- once: Ask once per session"), "{text}");
        assert!(text.contains("aurora_agent_answer"));
        assert!(text.contains("Waiting for an answer"));
    }
}
