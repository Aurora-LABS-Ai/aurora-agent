//! Agent runtime — What Aurora adds to a request beyond the transcript, and where.
//!
//! One rule, taken from the three reference agents vendored in `thirdparty/`
//! (Claude Code, OpenCode, pi), which all agree on it: **write a fact into the
//! request once, at the place whose cost matches how often it changes, and
//! never rebuild it per request.**
//!
//! | what | where | changes |
//! |---|---|---|
//! | behaviour, `<env>`, `<machine_tools>`, project rules, skills | system prompt | per turn at most |
//! | `<repo_map>` + `<project_notes>` / `<memory>` | first user message | never in a conversation |
//! | open files, selection, checklist at send time | `aurora_context` on the user's message | never, once written |
//! | "you have not touched the checklist in a while" | inside a tool result, rarely | never, once written |
//!
//! There is no live state block. Aurora used to render one from the store on
//! every request, and then had to find somewhere to put a block whose bytes
//! changed every time: its own user turn (the model spent the opening of every
//! turn working out what that message was), then the tail of the newest tool
//! result (correct, but the whole `<ide_context>` — project rules and the skill
//! catalogue included — was re-frozen into history every time the checklist
//! moved). Everything below is the shape that needs neither.
//!
//! Split out of `conversation.rs`; see `mod.rs` for the map.

use super::kept_blocks::{self, kept};
use super::*;

// One rendered repo map per conversation, kept for the LIFETIME OF THE
// CONVERSATION rather than the lifetime of a runtime, or of a process.
//
// The runtime's own `OnceCell` memo is rebuilt with the runtime — once per
// turn — so after the agent edited files, the next turn re-rendered the map
// from the fresher index and got different bytes. Those bytes live inside the
// FIRST user message, which is the start of the provider's cacheable prefix:
// a changed map re-billed the entire conversation body as fresh input on the
// first request of every turn. Measured as the recurring cache-read floor of
// "system prompt + tools, nothing else".
//
// A conversation therefore keeps the map it started with — the map is
// orientation ("what exists and roughly where"), not ground truth, and the
// agent has `code`/`grep`/`workspace_tree` for anything current. It is kept
// on disk beside the conversation (`kept_blocks`), so another process that
// continues the chat, or this one after a restart, sends the same bytes.

/// The `<machine_tools>` block for this conversation: which well-known
/// command-line tools are on the PATH the agent's shells run with. Presence
/// only — see [`crate::shell::toolchain`] for what it is for and why it
/// carries no versions or paths.
///
/// One per conversation, kept for the same reason as the repo map: it rides
/// in the system prompt, so its bytes must not change between requests, nor
/// between the two programs that may continue one chat (the terminal app is
/// started from a shell and can see a different PATH than the desktop app).
/// A tool installed mid-conversation shows up in the next conversation — the
/// block says it is a start-of-conversation snapshot, and the shell's PATH
/// itself is re-read on every command. `file`: the conversation's
/// [`kept_blocks`] file, `None` for a runtime with no store.
pub(super) fn machine_tools_block(file: Option<&std::path::Path>, thread_id: &str) -> Option<String> {
    kept(file, thread_id, kept_blocks::MACHINE_TOOLS, || {
        Some(crate::shell::toolchain::context_block(&crate::shell::toolchain::inventory()))
    })
}

impl ConversationRuntime {
    /// Where this conversation's kept blocks are saved; `None` for a runtime
    /// with no store.
    fn kept_file(&self, thread_id: &str) -> Option<std::path::PathBuf> {
        self.store_dir.as_deref().map(|root| kept_blocks::file_in(root, thread_id, self.store_layout))
    }

    /// The system prompt every request of this conversation carries: the
    /// composed prompt from the frontend, plus `<machine_tools>` for a project
    /// conversation.
    ///
    /// The machine's tools sit here, beside `<env>`, because they are the same
    /// kind of fact — fixed for the whole conversation and about the machine
    /// rather than the request. Every reference puts platform facts in the
    /// system prompt; Aurora used to put this one at the head of the first user
    /// message, which worked but described the shape wrongly ("context the user
    /// sent") and left the prompt's `<env>` describing a machine with no tools.
    ///
    /// Memoized per thread, so the bytes never move within a conversation. The
    /// same string feeds the live request and the cache-sharing compaction
    /// request; the two must never differ or the shared prefix is lost.
    pub(super) fn request_system_prompt(&self, thread_id: &str) -> Option<String> {
        let base = self.config.system_prompt.as_deref().filter(|s| !s.is_empty());
        if self.config.execution_mode_is_chat {
            return base.map(str::to_string);
        }
        // The sub-agent section rides here too: it describes tools this turn
        // has, so it belongs with the prompt, and it is fixed for the turn.
        let sections: Vec<String> = [
            base.map(str::to_string),
            machine_tools_block(self.kept_file(thread_id).as_deref(), thread_id),
            self.config
                .subagent_instructions
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        ]
        .into_iter()
        .flatten()
        .collect();
        if sections.is_empty() {
            None
        } else {
            Some(sections.join("\n\n"))
        }
    }

    /// The `<repo_map>` block for this conversation, or `None` when there is
    /// nothing worth sending.
    ///
    /// A missing map is a missing convenience, not a broken turn — the agent
    /// still has `code`, `grep` and `workspace_tree`. But HOW it goes missing
    /// matters, and the first version got it wrong twice at once: a build
    /// failure was swallowed with `.ok()?` (nothing logged, undiagnosable in
    /// the field) and then memoized, so one bad moment at the first request
    /// disabled the map — and the warm index every edit-impact note reads —
    /// for the entire conversation. Measured live: a whole eval session ran
    /// with no index and no note, and the log could not say why.
    ///
    /// Now only a definitive answer is memoized (a rendered map, or a valid
    /// index with nothing worth rendering). An ERROR is logged and retried on
    /// the next request instead — get_or_build re-serves the warm index for
    /// well under a millisecond once one exists, so the retry costs nothing
    /// after it first succeeds.
    pub(super) fn repo_map_block(
        &self,
        workspace_root: Option<&str>,
        thread_id: &str,
    ) -> Option<String> {
        if let Some(memoized) = self.repo_map.get() {
            return memoized.clone();
        }
        // A map this CONVERSATION has already sent wins over a fresh render:
        // its bytes sit at the start of the provider's cached prefix, and
        // re-rendering after an edit would invalidate the whole conversation
        // body. Kept on disk with the conversation, so that holds across
        // processes too (`kept_blocks`).
        let file = self.kept_file(thread_id);
        let block = kept(file.as_deref(), thread_id, kept_blocks::REPO_MAP, || {
            // No workspace attached YET — not kept, so a workspace arriving
            // on a later request still gets its map.
            Some(Self::render_repo_map(std::path::Path::new(workspace_root?)))
        });
        // Memoized for this turn once it is decided, so the first message's
        // bytes never change mid-conversation (a map added on turn two would
        // break the cache).
        if block.is_some() || workspace_root.is_some() {
            let _ = self.repo_map.set(block.clone());
        }
        block
    }

    /// The `<repo_map>` block as the project stands now: the folder tree,
    /// the index's landmarks when an index is already in memory, and the
    /// project notes. Asked for once per conversation.
    fn render_repo_map(root: &std::path::Path) -> Option<String> {
        let root = root.to_path_buf();

        // The first request never waits on the index. It used to call
        // `get_or_build` here, which walks and hashes every source file and
        // rebuilds when anything changed: measured on a 3,785-file project
        // just after start (45 MB cache to load, then a rebuild and save), the
        // turn sat on a skeleton for ~19 s before anything was sent. Only an
        // index already in memory is used: the project-open probe loads a
        // current cache, and builds earlier in this session leave one behind.
        // Otherwise the turn goes out without a map and the index warms in the
        // background for the next conversation and the edit-impact notes.
        //
        // The folder tree (two levels of directory entries, no file opened)
        // always leads the block, so a conversation without landmarks still
        // sees the project's shape. With the index off nothing about the
        // index is touched: no peek, no warm-up, and the user's note opens
        // the block instead.
        let service = crate::code_index::service();
        let index_off = !service.enabled(&root);
        let tree = crate::code_index::tree_snapshot::render(&root);
        let landmarks = if index_off {
            None
        } else {
            match service.peek(&root) {
                Some(idx) => crate::code_index::repo_map::render(
                    &idx,
                    crate::code_index::repo_map::budget_chars(
                        crate::code_index::repo_map::DEFAULT_BUDGET_TOKENS,
                    ),
                ),
                None => {
                    crate::logging::log_info(
                        "code_index",
                        &format!(
                            "repo map carries the folder tree only: no index in memory for {} \
                             yet; warming it in the background",
                            root.display()
                        ),
                    );
                    warm_index_in_background(root.clone());
                    None
                }
            }
        };
        with_project_notes(
            crate::code_index::repo_map::compose(tree, landmarks, index_off),
            crate::workspace::project_notes::render(&root),
        )
    }

    /// The block for the head of the FIRST user message, or `None` when there
    /// is nothing to say: `<repo_map>` for a project conversation, `<memory>`
    /// for Aurora Chat.
    ///
    /// A message, not the system prompt — and the reason is size and
    /// volatility, not category. The workspace root, the file-access rules and
    /// the machine's tools ARE in the system prompt, and they are facts about
    /// one machine too, so "data, not instruction" is not the line. The line
    /// is what a change costs: Anthropic's breakpoints run tools → system →
    /// last stable message, so anything in the system prompt sits inside the
    /// cache covering the TOOL SCHEMAS, the largest fixed payload Aurora sends.
    /// `<env>` is five lines that cannot change while a conversation runs.
    /// This is five thousand tokens that can be rebuilt when the index goes
    /// stale — and a rebuilt map in the system prompt would re-bill every tool
    /// schema with it. Claude Code places CLAUDE.md the same way, for the same
    /// reason.
    pub(super) fn head_context_block(
        &self,
        workspace_root: Option<&str>,
        thread_id: &str,
    ) -> Option<String> {
        // Aurora Chat gets its memory where Build gets its repo map. The two
        // are mutually exclusive by construction: a chat turn has no
        // workspace, so `repo_map_block` would return `None` anyway. Branching
        // on the mode says that on purpose rather than relying on it.
        if self.config.execution_mode_is_chat {
            return self.memory_block();
        }
        self.repo_map_block(workspace_root, thread_id)
    }

    /// Aurora Chat's head block: what Aurora remembers about the user.
    ///
    /// Memoized per conversation exactly as `<repo_map>` is, and for exactly
    /// the same reason. It rides in the FIRST user message, which is the head
    /// of every request's cacheable prefix — so it has to be written once and
    /// then be byte-identical forever. A fact learned later arrives as a
    /// `remember` tool result at the TAIL; rewriting this block would throw the
    /// whole conversation's cache away every time the model remembered
    /// something.
    ///
    /// `None` when there is nothing remembered: an empty `<memory/>` costs
    /// tokens on every request and tells the model nothing.
    ///
    /// Not kept on disk with the conversation as the repo map is
    /// ([`kept_blocks`]): Aurora Chat is for short question-and-answer work,
    /// and Alvan's call (2026-12-11) is to leave it as it is.
    pub(super) fn memory_block(&self) -> Option<String> {
        if let Some(memoized) = self.memory.get() {
            return memoized.clone();
        }
        let rendered = crate::chat_memory::service()
            .and_then(|memory| {
                memory
                    .facts_for_injection(crate::chat_memory::facts::INJECTED_FACT_COUNT)
                    .map_err(|err| {
                        crate::logging::log_warn(
                            "chat_memory",
                            &format!("could not read facts for injection: {err}"),
                        );
                        err
                    })
                    .ok()
            })
            .map(|facts| crate::chat_memory::facts::render_fact_block(&facts))
            .filter(|block| !block.is_empty());
        let _ = self.memory.set(rendered.clone());
        rendered
    }

    /// Everything Aurora attaches to a user message the moment it is sent.
    ///
    /// The frontend's part (open files, a selection, a slash-attached rule) and
    /// the checklist as it stands right now, so a "continue" turn after a break
    /// sees where the work stopped without a tool call. Rendered once here,
    /// stored on the message by the caller, and never rebuilt.
    pub(super) fn user_message_context(
        &self,
        frontend_context: Option<&str>,
        thread_id: &str,
    ) -> Option<String> {
        let mut sections: Vec<String> = Vec::new();
        if let Some(ctx) = frontend_context.map(str::trim).filter(|s| !s.is_empty()) {
            sections.push(ctx.to_string());
        }
        // A checklist only exists where the tool that writes it does. Plan
        // mode and Aurora Chat have no task tools, so a stale list from a Build
        // turn must not follow the user into them.
        if self.tools.get("TaskUpdate").is_some() {
            if let Some(list) = checklist_block(thread_id) {
                sections.push(list);
            }
        }
        if sections.is_empty() {
            return None;
        }
        Some(format!(
            "<aurora_context>\n{}\n</aurora_context>",
            sections.join("\n\n")
        ))
    }
}

/// Prepend the head block to the FIRST user message of the request.
///
/// Two decisions worth keeping:
///
/// 1. **First message, not latest.** Anchoring it to the head means it sits
///    inside the provider's cached prefix and is billed once. Attaching it to
///    the newest message instead would re-send several thousand tokens on every
///    single turn, which would cost more than the file reads it exists to avoid.
/// 2. **API view only.** The persisted session stays verbatim; only the request
///    body carries this. Same contract as [`fold_message_context`].
/// Workspaces with a background warm in flight, so several conversations
/// opening at once start one build, not one each.
static WARMING: std::sync::Mutex<Option<std::collections::HashSet<std::path::PathBuf>>> =
    std::sync::Mutex::new(None);

/// Load or build `root`'s index off the request path. Failure is logged, never
/// raised: the conversation already went out without a map.
/// The map with `<project_notes>` after it: the project's `.knowledge` files
/// and their line counts (`workspace::project_notes`). Built with the map and
/// memoized with it, so the counts are those of the conversation's start and
/// never change the first message's bytes. Either half may be absent.
pub(super) fn with_project_notes(map: Option<String>, notes: Option<String>) -> Option<String> {
    match (map, notes) {
        (Some(map), Some(notes)) => Some(format!("{map}\n\n{notes}")),
        (map, None) => map,
        (None, notes) => notes,
    }
}

fn warm_index_in_background(root: std::path::PathBuf) {
    {
        let mut warming = WARMING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !warming.get_or_insert_with(Default::default).insert(root.clone()) {
            return;
        }
    }
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        match crate::code_index::service().get_or_build(&root) {
            Ok(_) => crate::logging::log_info(
                "code_index",
                &format!(
                    "background index ready for {} in {} ms",
                    root.display(),
                    started.elapsed().as_millis()
                ),
            ),
            Err(error) => crate::logging::log_warn(
                "code_index",
                &format!("background index for {} failed: {error:#}", root.display()),
            ),
        }
        let mut warming = WARMING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(set) = warming.as_mut() {
            set.remove(&root);
        }
    });
}

pub(super) fn inject_repo_map(
    messages: &[ConversationMessage],
    repo_map: &str,
) -> Vec<ConversationMessage> {
    let mut owned = messages.to_vec();
    let Some(idx) = owned.iter().position(|m| m.role == MessageRole::User) else {
        return owned;
    };
    match owned[idx].blocks.first_mut() {
        Some(ContentBlock::Text { text }) => {
            *text = format!("{repo_map}\n\n{text}");
        }
        _ => {
            owned[idx].blocks.insert(
                0,
                ContentBlock::Text {
                    text: repo_map.to_string(),
                },
            );
        }
    }
    owned
}

/// Put each user message's saved [`ConversationMessage::aurora_context`] after
/// its text, for the API view.
///
/// The transcript keeps the user's words and Aurora's context in two fields,
/// so the UI can show one and not the other. The model reads them as one
/// message: the words, a blank line, then the context. Deterministic and
/// per-message, so every request renders the same bytes for the same history
/// — which is what lets the whole conversation stay a cacheable prefix.
///
/// The two reference shapes are the same thing under other names: OpenCode's
/// synthetic text part on the user message, Claude Code's meta user message
/// merged into the user turn by `normalizeMessagesForAPI`.
pub(super) fn fold_message_context(messages: &[ConversationMessage]) -> Vec<ConversationMessage> {
    let mut owned = messages.to_vec();
    for message in owned.iter_mut() {
        let Some(context) = message.aurora_context.take() else {
            continue;
        };
        if context.trim().is_empty() {
            continue;
        }
        match message
            .blocks
            .iter_mut()
            .rev()
            .find(|b| matches!(b, ContentBlock::Text { .. }))
        {
            Some(ContentBlock::Text { text }) => {
                text.push_str("\n\n");
                text.push_str(&context);
            }
            _ => message.blocks.push(ContentBlock::Text { text: context }),
        }
    }
    owned
}

/// The checklist as a `<checklist>` block, or `None` when this conversation is
/// tracking nothing.
///
/// Rendered from the store, so it is the same list the user's header shows.
/// Written in exactly two places, both frozen: on a user message as it is sent
/// (`user_message_context`), and inside the rare stale-checklist reminder
/// below. It is NOT re-sent per request — the `todo` tool's own result already
/// carries the whole list every time it changes.
pub(super) fn checklist_block(thread_id: &str) -> Option<String> {
    // A failure here is a missing convenience, never a broken turn.
    let list = crate::tools::shell_editor_todo::todo_store::read(thread_id).ok()?;
    // Closed work needs no maintenance, however long the conversation continues.
    if list.items.iter().all(|item| item.status.is_terminal()) {
        return None;
    }
    Some(format!(
        "<checklist>\n{}\n</checklist>",
        render_checklist(&list)
    ))
}

fn render_checklist(list: &crate::tools::shell_editor_todo::todo_store::TodoList) -> String {
    use crate::tools::shell_editor_todo::todo_store::TodoStatus;

    let cursor = list.cursor();
    let mut out = String::new();
    for item in &list.items {
        let mark = match item.status {
            TodoStatus::Completed => "x",
            TodoStatus::InProgress => ">",
            TodoStatus::Cancelled => "-",
            TodoStatus::Pending => " ",
        };
        out.push_str(&format!(
            "- [{mark}] {} {} ({})\n",
            item.id,
            item.content,
            item.status.as_str()
        ));
    }
    out.push_str(&format!(
        "{} closed of {}.",
        cursor.completed + cursor.cancelled,
        cursor.total
    ));
    out
}

/// Assistant messages a checklist may go untouched before Aurora says so.
///
/// Claude Code's number (`TODO_REMINDER_CONFIG.TURNS_SINCE_WRITE`, and the
/// same again between reminders). Ten is long enough that a model working a
/// list normally never sees this at all, and short enough that a list left
/// stale by a long detour gets one nudge before the user notices it is wrong.
pub(super) const CHECKLIST_REMINDER_TURNS: usize = 10;

/// The tag the reminder ships under. Counted, so it must stay stable.
///
/// `pub(crate)` because `commands::threads` has to recognise it too: the
/// reminder rides as a text block in a tool message, and that is the same
/// shape a mid-turn user message uses, so without this the transcript would
/// draw Aurora's note to the model as a row in the person's chat.
pub(crate) const CHECKLIST_REMINDER_TAG: &str = "<aurora_task_reminder>";

/// The one reminder Aurora still sends about the checklist, and only when it
/// has gone quiet: [`CHECKLIST_REMINDER_TURNS`] assistant messages since the
/// last `todo` call, and as many again since the last reminder.
///
/// This replaces a per-request live block, a second block for when the list
/// was complete, a dedup guard for the request that already carried the list,
/// an unchanged guard for the copies frozen into tool results, and two prompt
/// rules about ordering — six mechanisms managing one progress indicator. The
/// tool's own result is the list; the model reads it when it writes it. What
/// remains is the one case that needs a word from outside: a model that has
/// stopped writing it.
///
/// Wording matters here as much as cadence. It says what to do — update or
/// clean up the list — and never what not to do; a list of prohibitions is a
/// list of things for the model to think about, measured at 49 of 80 thinking
/// blocks when this codebase last shipped one.
///
/// Each reminder in one turn waits twice as long as the one before it (ten
/// assistant messages, then twenty, forty, eighty), and a conversation with no
/// list at all is asked once per turn. A flat ten was not rare: 278 reminders
/// in the 540 user messages of 2026-10-25 to 2026-11-12, up to eight in one
/// turn, because a single task routinely takes more than ten requests (the
/// median turn was 8 to 18 requests, one in ten ran past 45). A model that
/// read the nudge and carried on had decided; saying it again every ten
/// requests was the nag the wording above was written to avoid.
pub(super) fn stale_checklist_reminder(
    messages: &[ConversationMessage],
    thread_id: &str,
) -> Option<String> {
    let (since_write, since_reminder) = checklist_silence(messages);
    let already_sent = reminders_this_turn(messages);
    if since_write < CHECKLIST_REMINDER_TURNS || since_reminder < reminder_gap(already_sent) {
        return None;
    }
    let list = crate::tools::shell_editor_todo::todo_store::read(thread_id).ok()?;
    if !list.items.is_empty() && list.items.iter().all(|item| item.status.is_terminal()) {
        return None;
    }
    // No list, and this turn was already asked whether it wants one.
    if list.items.is_empty() && already_sent > 0 {
        return None;
    }
    let body = if list.items.is_empty() {
        "You have not used the checklist in this conversation. If the work has \
         several steps, lay them out with `TaskCreate` so the user can follow your progress; if it \
         does not, carry on."
            .to_string()
    } else {
        format!(
            "Your checklist has not been updated for a while. If the work has moved on, bring \
             it up to date with `TaskUpdate`; if some of it no longer applies, cancel those items. \
             Here it is as it stands:\n\n{}",
            render_checklist(&list)
        )
    };
    Some(format!(
        "{CHECKLIST_REMINDER_TAG}\n{body}\n</aurora_task_reminder>"
    ))
}

/// Assistant messages the next reminder waits after the last one, given how
/// many this turn has already had: ten, twenty, forty, then eighty.
pub(super) fn reminder_gap(already_sent: usize) -> usize {
    CHECKLIST_REMINDER_TURNS << already_sent.min(3)
}

/// Does this tool message carry a checklist reminder? Its own text block
/// since 2026-09-06 (see `tool_exec`); glued to the end of a result's body in
/// threads written before that.
fn carries_reminder(message: &ConversationMessage) -> bool {
    message.blocks.iter().any(|block| match block {
        ContentBlock::Text { text } => text.contains(CHECKLIST_REMINDER_TAG),
        ContentBlock::ToolResult { content, .. } => content.contains(CHECKLIST_REMINDER_TAG),
        _ => false,
    })
}

/// Reminders already written into the turn in progress: back to the person's
/// last message, or to a compaction marker, the same walls
/// [`checklist_silence`] counts to.
pub(super) fn reminders_this_turn(messages: &[ConversationMessage]) -> usize {
    messages
        .iter()
        .rev()
        .take_while(|message| {
            message.role != MessageRole::User
                && !message
                    .blocks
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Compaction { .. }))
        })
        .filter(|message| message.role == MessageRole::Tool && carries_reminder(message))
        .count()
}

/// How many assistant messages have passed since the last `todo` call and
/// since the last reminder, counting back from the end of the transcript.
///
/// Both counts stop at a compaction marker (whatever happened before it is a
/// summary now) and at the person's last message. The reminder is for a long
/// run of work inside ONE turn that left its list behind. Counted across
/// turns, a chat of short questions reached ten on its own and was told
/// "You have not used the checklist" on two-step answers: six times in one
/// 2026-10-24 Aurora-on-Aurora thread, none of them for work a list would help.
pub(super) fn checklist_silence(messages: &[ConversationMessage]) -> (usize, usize) {
    let mut since_write = 0usize;
    let mut since_reminder = 0usize;
    let mut write_seen = false;
    let mut reminder_seen = false;
    for message in messages.iter().rev() {
        if write_seen && reminder_seen {
            break;
        }
        if message.role == MessageRole::User
            || message
                .blocks
                .iter()
                .any(|b| matches!(b, ContentBlock::Compaction { .. }))
        {
            break;
        }
        match message.role {
            MessageRole::Assistant => {
                let writes_todo = message.blocks.iter().any(|b| {
                    matches!(
                        b,
                        ContentBlock::ToolUse { name, .. }
                            if name == "TaskCreate" || name == "TaskUpdate"
                    )
                });
                if writes_todo {
                    write_seen = true;
                }
                if !write_seen {
                    since_write += 1;
                }
                if !reminder_seen {
                    since_reminder += 1;
                }
            }
            MessageRole::Tool => {
                // The old glued form still counts (`carries_reminder`): drop
                // it and every thread written before 2026-09-06 reads as never
                // having been reminded, so the next turn sends another one.
                if carries_reminder(message) {
                    reminder_seen = true;
                }
            }
            MessageRole::User | MessageRole::System => {}
        }
    }
    (since_write, since_reminder)
}
