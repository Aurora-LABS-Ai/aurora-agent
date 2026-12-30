//! Agent runtime IPC — What the model is allowed to call this turn: the per-turn registry, the
//! withdrawn roster, plan-mode gating, and the plan-mode shell allow-list.
//!
//! Split out of `agent_v2.rs` verbatim; see `mod.rs` for the map.

use super::*;

/// Optional capabilities use discovery; core tools remain directly advertised.
/// Files, search, shell, tasks, and skills are needed frequently enough that
/// requiring an extra discovery round trip would slow ordinary coding work.
pub(super) fn is_deferrable(name: &str) -> bool {
    name.starts_with("mcp_") || name.starts_with("browser_") || name.starts_with("phone_")
}

/// The optional native buckets the user switched on for this turn.
///
/// One value rather than one positional `bool` per bucket, because every new
/// bucket otherwise rewrites every caller of the roster builders. A bare
/// `bool` still converts, and means the browser's switch alone with the phone
/// off: that is exactly what every caller meant before the phone existed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OptionalTools {
    /// Settings → Agent → Browser control. `None` on the wire means on.
    pub browser: bool,
    /// Settings → Agent → Phone control. `None` on the wire means OFF.
    pub phone: bool,
}

impl OptionalTools {
    /// Read both switches off a chat request, with each one's own default.
    pub(crate) fn from_request(request: &crate::agent_runtime::ipc::AgentChatRequest) -> Self {
        Self {
            browser: request.browser_tools.unwrap_or(true),
            phone: request.phone_tools.unwrap_or(false),
        }
    }
}

impl From<bool> for OptionalTools {
    fn from(browser: bool) -> Self {
        Self { browser, phone: false }
    }
}

/// Native tools that are direct in Aurora Chat and optional in a project.
///
/// `generate_image` is one of Chat's core tools and stays in its direct list
/// (Chat's roster and prompt are unchanged). In a project it is the odd job —
/// an icon, a placeholder, an illustration — so it waits behind `tool_search`
/// like the browser, and costs a coding turn nothing until it is needed.
pub(super) const DEFERRED_IN_PROJECTS: &[&str] = &["generate_image"];

/// Does `name` go behind `tool_search` in a turn of this mode?
pub(super) fn is_deferred_in(name: &str, mode: AgentExecutionMode) -> bool {
    is_deferrable(name) || (!mode.is_chat() && DEFERRED_IN_PROJECTS.contains(&name))
}

/// Add an already-guarded executor with registry-compatible name precedence.
fn defer(catalog: &mut Vec<Arc<dyn ToolExecutor>>, executor: Arc<dyn ToolExecutor>) {
    if let Some(slot) = catalog
        .iter_mut()
        .find(|existing| existing.name() == executor.name())
    {
        *slot = executor;
    } else {
        catalog.push(executor);
    }
}

/// Build a per-turn registry from native executors, then add frontend bridge
/// fallbacks for names Rust does not own. Partition only after availability
/// filtering, so direct calls and discovered calls obey the same policy.
///
/// Phase 3 makes Rust the source of truth: when a tool name has both
/// a native executor and a frontend bridge fallback, the native
/// executor wins. The bridge is preserved only for tool names the
/// Rust registry doesn't know — primarily MCP tools (`mcp_*`) which
/// are still discovered + executed on the frontend.
///
/// `supports_vision` gates image-returning tools
/// ([`crate::tools::browser::VISION_REQUIRED_TOOLS`]): when the active
/// model can't see images, those tools are left out of the per-turn
/// registry entirely, so they're neither advertised to nor callable by
/// the model. This is the Rust-side port of the old frontend vision
/// gate, which stopped working once the Rust registry began advertising
/// native tools directly.
pub(super) fn build_per_turn_tool_registry(
    base: Arc<ToolRegistry>,
    tools: &[AllowedTool],
    turn_id: String,
    router: Arc<BridgeRouter>,
    emitter: Arc<dyn BridgeEmitter>,
    cancel_token: CancellationToken,
    supports_vision: bool,
    execution_mode: AgentExecutionMode,
    workspace_path: Option<&str>,
    chapters_enabled: bool,
    optional: impl Into<OptionalTools>,
    // Accepted for older clients; optional tools now always use static wrappers.
    defer_tools: bool,
    thread_id: &str,
) -> ToolRegistry {
    build_per_turn_tool_registry_scoped(
        base,
        tools,
        turn_id,
        router,
        emitter,
        cancel_token,
        supports_vision,
        execution_mode,
        workspace_path,
        chapters_enabled,
        optional,
        defer_tools,
        thread_id,
        &ToolScope::Plain,
        None,
    )
}

/// Whose turn the roster is for.
///
/// The per-turn registry used to answer one question — what may THIS mode
/// call — and sub-agents add a second: is this the parent, who may start
/// agents, or a child, who may call only what its definition names and
/// nothing routed through the window?
pub(crate) enum ToolScope {
    /// An ordinary turn with no sub-agent tools. Compaction, Plan, Chat, and
    /// an Agent turn with the switch off.
    Plain,
    /// A project Agent turn with the switch on: the ordinary roster plus the
    /// parent-side sub-agent tools.
    Parent {
        host: Arc<dyn crate::agent_runtime::subagents::SubagentHost>,
        parent: Arc<crate::agent_runtime::subagents::host::ParentTurn>,
    },
    /// A sub-agent's turn. Only the natives on `allow`, minus the ones no
    /// child may have; no frontend-bridged tools (their replies route by the
    /// parent's turn id and would never arrive); no discovery wrappers.
    /// Plus `message_parent`, when the run has a way back to its parent.
    Child {
        report_required: bool,
        allow: Vec<String>,
        messenger: Option<Arc<dyn crate::agent_runtime::subagents::host::ParentMessenger>>,
    },
}

impl ToolScope {
    fn is_child(&self) -> bool {
        matches!(self, Self::Child { .. })
    }

    /// Child scope: may the child call `name`?
    fn child_allows(&self, name: &str) -> bool {
        match self {
            Self::Child { allow, report_required, .. } => {
                *report_required && !crate::agent_runtime::subagents::catalog::NEVER_FOR_CHILDREN.contains(&name)
                    && allow.iter().any(|t| t == name)
            }
            _ => true,
        }
    }
}

/// [`build_per_turn_tool_registry`] with a [`ToolScope`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_per_turn_tool_registry_scoped(
    base: Arc<ToolRegistry>,
    tools: &[AllowedTool],
    turn_id: String,
    router: Arc<BridgeRouter>,
    emitter: Arc<dyn BridgeEmitter>,
    cancel_token: CancellationToken,
    supports_vision: bool,
    execution_mode: AgentExecutionMode,
    workspace_path: Option<&str>,
    chapters_enabled: bool,
    optional: impl Into<OptionalTools>,
    // Accepted for older clients; optional tools now always use static wrappers.
    _defer_tools: bool,
    _thread_id: &str,
    scope: &ToolScope,
    // `Some(servers)`: the engine runs MCP calls itself (Phase 4.1), building
    // one `McpToolExecutor` per tool of every running, enabled server, and
    // the client's own `mcp_*` entries for those names are not bridged.
    engine_mcp: Option<&[crate::mcp::types::McpServerState]>,
) -> ToolRegistry {
    let registry = ToolRegistry::new();
    let optional: OptionalTools = optional.into();
    // Chat mode has no workspace, and the plan lookup below walks one.
    let workspace_path = if execution_mode.has_workspace() {
        workspace_path
    } else {
        None
    };
    // Deferrable tools, built exactly as if they were being registered — the
    // catalogue holds the real executor, so a tool loaded later keeps its
    // permission gate (native) or its bridge routing (MCP).
    let mut deferred: Vec<Arc<dyn ToolExecutor>> = Vec::new();
    let vision_blocked = |name: &str| {
        !supports_vision && crate::tools::VISION_REQUIRED_TOOLS.contains(&name)
    };
    // Resolved once per turn: `plan_store::active` walks the plans directory,
    // and the answer cannot change mid-registry-build.
    let has_plan = workspace_has_plan(workspace_path);
    // The user's per-project off switch for the code index. A tool the model
    // is told not to use still gets called; one it is never handed does not.
    // Read once per turn from the project's small settings file.
    let code_index_off = workspace_path
        .is_some_and(|root| !crate::code_index::service().enabled(std::path::Path::new(root)));
    let mode_blocked = |name: &str| {
        (code_index_off && crate::tools::code_intel::TOOL_NAMES.contains(&name))
            || !is_tool_available_this_turn(
                name,
                execution_mode,
                has_plan,
                chapters_enabled,
                optional,
            )
    };
    // 1. Native Rust executors first, in the base registry's own stable
    //    registration order.
    //
    //    Order is a CACHE decision, not a cosmetic one. The serialized tool
    //    array rides in every request's cacheable prefix, and providers cache
    //    on the longest common prefix, so whatever sits at the head has to be
    //    byte-identical between turns. Bridged tools used to register first,
    //    and because `ToolRegistry::register` keeps an existing name's slot,
    //    a native tool inherited whichever position its bridge placeholder
    //    happened to land in. One MCP server connecting reshuffled the head
    //    and cost the entire tool block. Natives are now a contiguous prefix
    //    and MCP churn can only move the tail.
    for name in base.names() {
        if vision_blocked(&name) || is_withdrawn_tool(&name) || mode_blocked(&name) {
            continue;
        }
        if !scope.child_allows(&name) {
            continue;
        }
        if let Some(existing) = base.get(&name) {
            let executor: Arc<dyn ToolExecutor> =
                if execution_mode == AgentExecutionMode::Plan && name == "shell_execute" {
                    Arc::new(PlanShellExecutor { inner: existing })
                } else if execution_mode == AgentExecutionMode::Agent && name == "generate_image" {
                    Arc::new(ProjectImageExecutor { inner: existing })
                } else {
                    existing
                };
            // A child's roster is its whole world: what its definition named
            // is registered directly, discoverable or not, because the child
            // has no `tool_search` to find anything behind.
            if is_deferred_in(&name, execution_mode) && !scope.is_child() {
                defer(&mut deferred, executor);
            } else {
                registry.register(executor);
            }
        }
    }
    // A sub-agent gets natives only. Frontend-bridged tools answer through
    // `agent_post_tool_result` keyed by the PARENT's turn id; a child's call
    // would park on a reply the window never sends. And no discovery pair:
    // there is nothing deferred for it to find.
    if let ToolScope::Child { messenger, report_required, .. } = scope {
        // The one tool every child has whatever its definition says: the way
        // to tell the parent it cannot do the task as asked.
        if let Some(messenger) = messenger {
            crate::tools::subagents::install_child(&registry, messenger.clone(), *report_required);
        }
        return registry;
    }
    // 2a. MCP tools the engine runs itself: one executor per tool of every
    //     running, enabled server, with the schema the window advertises
    //     and the window's Plan-mode verb rule. Gated like a native tool
    //     (permission outside the timeout, as `install_permission_gate`
    //     orders them), and deferred behind `tool_search` like every MCP
    //     tool. A name built here is never bridged below.
    let mut engine_mcp_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    // For a server that finishes starting DURING this turn: the same build,
    // asked again at each search and call (`tool_search::install_with_late`).
    let mut late_mcp: Option<crate::tools::tool_search::LateTools> = None;
    if let Some(servers) = engine_mcp {
        let permitter = base.permitter();
        // `mode_blocked` borrows this function's locals; an MCP name is only
        // ever blocked by the mode rule, whose inputs are these four values.
        let mcp_blocked = move |name: &str| {
            !is_tool_available_this_turn(name, execution_mode, has_plan, chapters_enabled, optional)
        };
        for executor in engine_mcp_executors(servers, execution_mode, permitter.as_ref(), &mcp_blocked) {
            engine_mcp_names.insert(executor.name().to_string());
            defer(&mut deferred, executor);
        }
        late_mcp = Some(Arc::new(move || {
            engine_mcp_executors(
                &crate::mcp::manager::MCP_MANAGER.list(),
                execution_mode,
                permitter.as_ref(),
                &mcp_blocked,
            )
        }));
    }
    // 2b. Bridge fallback for every AllowedTool the Rust registry does NOT
    //    know — primarily `mcp_*`, plus skill/question tools.
    //
    //    Sorted by name so the partition is a function of WHICH servers are
    //    connected and never of the order they happened to connect in. Two
    //    turns with the same server set now serialize identically.
    let mut bridged: Vec<&AllowedTool> = tools
        .iter()
        .filter(|tool| base.get(&tool.name).is_none() && !engine_mcp_names.contains(&tool.name))
        .collect();
    bridged.sort_by(|a, b| a.name.cmp(&b.name));
    for tool in bridged {
        if vision_blocked(&tool.name) || is_withdrawn_tool(&tool.name) || mode_blocked(&tool.name) {
            continue;
        }
        // Skill search and load read files the engine already finds: run
        // here, under the window's definition and in the same slot, so the
        // tool list is unchanged (`tools::skills`).
        //
        // Bridge executors are built fresh for every turn, so they never pass
        // through the registry-wide `install_timeout_guards` that bounds the
        // native tools at startup. Wrap them here or they are the one family
        // that can still wait forever.
        let executor: Arc<dyn ToolExecutor> = match crate::tools::skills::engine_executor(tool) {
            Some(engine) => engine,
            None => crate::tools::timeout::TimeoutGuardedExecutor::maybe_wrap(Arc::new(
                FrontendBridgeExecutor::new(
                    tool.clone(),
                    turn_id.clone(),
                    router.clone(),
                    emitter.clone(),
                    cancel_token.clone(),
                ),
            )),
        };
        if is_deferrable(&tool.name) {
            defer(&mut deferred, executor);
        } else {
            registry.register(executor);
        }
    }
    // These definitions stay present even when no optional tools are connected.
    // Catalog changes on later turns affect search results, never this prefix.
    crate::tools::tool_search::install_with_late(&registry, deferred, late_mcp);
    // 3. The parent-side sub-agent tools, last. After the discovery pair so
    //    the roster's head — every native, in registration order — is the
    //    same bytes whether or not the user's switch is on.
    if let ToolScope::Parent { host, parent } = scope {
        crate::tools::subagents::install(&registry, host.clone(), parent.clone());
    }
    registry
}

/// The MCP tools the engine runs itself: one executor per tool of every
/// running, enabled server in `servers`, with the schema the window
/// advertises and the window's Plan-mode verb rule, gated like a native tool
/// (permission outside the timeout, as `install_permission_gate` orders them).
/// Used at turn start and again for servers that connect mid-turn.
fn engine_mcp_executors(
    servers: &[crate::mcp::types::McpServerState],
    execution_mode: AgentExecutionMode,
    permitter: Option<&Arc<dyn crate::agent_runtime::tool_executor::Permitter>>,
    blocked: &dyn Fn(&str) -> bool,
) -> Vec<Arc<dyn ToolExecutor>> {
    let manager: Arc<crate::mcp::manager::McpManager> = crate::mcp::manager::MCP_MANAGER.clone();
    let mut out = Vec::new();
    for server in servers {
        if server.status != crate::mcp::types::McpServerStatus::Connected || !server.config.enabled {
            continue;
        }
        for info in &server.tools {
            let tool = crate::agent_runtime::turn_build::tools::mcp_tool(
                &server.config.id,
                &server.config.name,
                info,
            );
            if blocked(&tool.name)
                || !crate::agent_runtime::turn_build::tools::allowed_in_mode(
                    execution_mode,
                    &tool.name,
                    Some((&info.name, &tool.description)),
                )
            {
                continue;
            }
            let executor: Arc<dyn ToolExecutor> = Arc::new(crate::mcp::tool::McpToolExecutor::new(
                manager.clone(),
                server.config.id.clone(),
                info.name.clone(),
                tool,
                server.config.auto_approve,
            ));
            let executor = crate::tools::timeout::TimeoutGuardedExecutor::maybe_wrap(executor);
            out.push(match permitter {
                Some(permitter) => {
                    crate::tools::permissions::PermissionGuardedExecutor::maybe_wrap(executor, permitter)
                }
                None => executor,
            });
        }
    }
    out
}

/// Tools withdrawn from the model's roster entirely.
///
/// Filtered here as well as at the registration site because the frontend
/// supplies its own `AllowedTool` list; without this, a stale frontend entry
/// would quietly re-introduce the tool as a bridge executor.
///
/// `editor_open_file` was withdrawn when file opening moved to the Agent
/// Window's right rail — the model no longer drives the IDE's editor.
pub(super) const WITHDRAWN_TOOLS: &[&str] = &["editor_open_file", "tool_search", "call_tool"];

pub(super) fn is_withdrawn_tool(name: &str) -> bool {
    WITHDRAWN_TOOLS.contains(&name)
}

/// Tools withheld from the model in Plan mode.
///
/// This is the authoritative gate — the registry the model actually sees is
/// built here, so the TypeScript filter in `agent-execution-mode.ts` governs
/// only the frontend's own view and cannot substitute for this list.
///
/// `plan_write` is deliberately absent: authoring the plan document is the one
/// permitted write in Plan mode. `plan_step_update` IS listed, because marking
/// real progress belongs to execution, not planning.
pub(super) const PLAN_MUTATING_TOOLS: &[&str] = &[
    "file_write",
    "file_edit",
    "move_path",
    "delete_path",
    "folder_create",
    "shell_spawn",
    "shell_kill",
    // Starts commands in a live tab and types into them: execution, like
    // `shell_spawn`.
    "terminal",
    // The checklist is an execution artifact: Plan mode authors the plan, it
    // does not work a checklist. All three go, `TaskList` included — a read
    // that can only ever return the empty list is a tool the model is told
    // exists for nothing.
    "TaskCreate",
    "TaskUpdate",
    "TaskList",
    "plan_step_update",
    // Spends the user's money and writes a file: execution, not planning.
    "generate_image",
];

pub(crate) fn is_plan_mutating_tool(name: &str) -> bool {
    PLAN_MUTATING_TOOLS.contains(&name)
}

/// Is this tool available for the turn about to run?
///
/// Mode gating and plan-presence gating in one place, because splitting them is
/// what let `plan_write` stay callable in Agent mode while the prompt told the
/// model it could not author plans there.
///
/// A plan is a Plan-mode artifact for a specific project, so the plan toolset is
/// withheld unless a plan is actually in play. Advertising `plan_read` /
/// `plan_step_update` in every Agent-mode turn of every project tells the model
/// a plan system exists when there is nothing to read and nothing to mark.
pub(super) fn is_tool_available_this_turn(
    name: &str,
    execution_mode: AgentExecutionMode,
    has_plan: bool,
    chapters_enabled: bool,
    optional: impl Into<OptionalTools>,
) -> bool {
    let optional: OptionalTools = optional.into();
    // Chat mode answers first, and it answers by ALLOW-LIST. Everything below
    // this point is a deny-list over the project roster, and a deny-list is the
    // wrong instrument here: it is only correct for the tools that existed when
    // it was written, so the next tool anyone adds is available in chat mode by
    // default and nobody finds out until it runs.
    if execution_mode.is_chat() {
        return is_chat_mode_tool(name) && (name != "chapter" || chapters_enabled);
    }
    let planning = execution_mode == AgentExecutionMode::Plan;
    if planning && is_plan_mutating_tool(name) {
        return false;
    }
    match name {
        // Chat's memory is Chat's alone, and this arm is the half that was
        // missing. `CHAT_MODE_TOOLS` says what Chat may call; it says nothing
        // about the other direction, so every non-chat mode fell straight
        // through to `_ => true` and Aurora Build was handed `recall` and
        // `remember` on every turn. Observed: a Build turn called `recall`
        // beside `shell_execute`, got `found: 0` — the index holds Chat
        // conversations only — and reported to the user that its memory was
        // empty, when it had simply asked a store that is not about it.
        //
        // The comment at `tools/mod.rs` ("always registered, offered only in
        // chat") described this arm before this arm existed.
        _ if is_chat_only_tool(name) => false,
        // Authoring the plan is Plan mode's one write, and ONLY Plan mode's.
        // Executing a plan must not silently rewrite what the user approved.
        "plan_write" => planning,
        // Nothing to read or mark until a plan exists. In Plan mode the tool
        // stays available so the agent can re-read a plan it is revising.
        "plan_read" | "plan_step_update" => planning || has_plan,
        // Chapters are opt-in. Gated in the same place as the instruction that
        // teaches them (see `agent-prompt.ts`) and driven by the same preference
        // read, so the model is never told to announce chapters without the tool
        // to do it — or handed the tool with nothing telling it when to call.
        "chapter" => chapters_enabled,
        // Disabling browser access removes the whole optional bucket.
        _ if name.starts_with("browser_") => optional.browser,
        // The same for the phone. Plan mode keeps it, like the browser: looking
        // at an app on a phone is how a plan for it gets written.
        _ if name.starts_with("phone_") => optional.phone,
        _ => true,
    }
}

/// Aurora Chat's entire native tool roster, by name.
///
/// This list IS the promise. Chat mode has no files, no shell and no workspace,
/// and the way that stays true as Aurora grows is that a tool is absent here
/// until somebody adds it here on purpose. Subtracting from the project roster
/// instead would mean every future tool ships into chat mode by accident.
///
/// MCP is not in this list and is not meant to be: it is matched by prefix in
/// [`is_chat_mode_tool`] because the user connecting a server IS the grant, and
/// its tools are deferred behind `tool_search` so a server connected halfway
/// through a conversation is still reachable.
pub(super) const CHAT_MODE_TOOLS: &[&str] = &[
    // Research.
    "auroro_websearch",
    // Presentation. Artifacts are compiled/rendered before they save, so a
    // broken canvas is rejected at write time rather than at read time.
    "present_artifact",
    "read_artifact",
    // …and seeing one as drawn (a picture; vision models only).
    "canvas_screenshot",
    // …and the contract those canvases are written against. Chat could build a
    // live canvas and had no way to read the rules for one: measured on a real
    // chat, a benchmark comparison came back with five hand-picked hues — one
    // per model — where the doctrine's whole colour system is `tone`
    // (`neutral | info | good | warn | bad`) and the answer was a single
    // highlighted series against neutral bars. A tool the roster withholds is a
    // rule the model cannot follow.
    "canvas_guidelines",
    "chapter",
    "aurora_skill_search",
    "aurora_skill_load",
    // Memory. `recall` reads, `remember` writes; both are scoped to chats and
    // cannot reach `sessions/`.
    "recall",
    "remember",
    // Images.
    "generate_image",
    "generate_video",
    // Asking the user a question is not a capability, it is a conversation.
    "ask_question",
];

/// Is `name` callable in Aurora Chat?
///
/// Exact match against [`CHAT_MODE_TOOLS`], plus the `mcp_` prefix. Nothing
/// else, and deliberately no `starts_with` conveniences: a prefix rule is how
/// an allow-list quietly becomes a deny-list.
pub(crate) fn is_chat_mode_tool(name: &str) -> bool {
    CHAT_MODE_TOOLS.contains(&name) || name.starts_with("mcp_")
}

/// Tools that exist in Aurora Chat and NOWHERE else.
///
/// [`CHAT_MODE_TOOLS`] is an allow-list for one mode; some of what is on it —
/// web search, artifacts, asking a question — is equally a Build tool and stays
/// available there. These three are not.
///
/// `recall` and `remember` read and write the chat memory index, which carries
/// Aurora Chat conversations only, so offering them to Build gives the model a
/// memory that is structurally empty of everything Build ever did.
///
/// `generate_video` needs a turn config only a Chat turn parks, and a store
/// with an `assets/` directory.
///
/// `generate_image` left this list on 2026-11-03 (Alvan: an agent sometimes
/// needs to make an asset). An Agent turn now parks the same config, with a
/// pictures folder in the conversation's own directory
/// (`ImageTurnConfig::assets_dir`), and the tool is deferred behind
/// `tool_search` there ([`DEFERRED_IN_PROJECTS`]). Plan mode still withholds
/// it ([`PLAN_MUTATING_TOOLS`]). Before that it was here because it was
/// advertised to Build and then refused itself (`lesson.md`, 2026-09-22);
/// both halves now move together, and a test checks the tool runs.
pub(super) const CHAT_ONLY_TOOLS: &[&str] = &["recall", "remember", "generate_video"];

pub(crate) fn is_chat_only_tool(name: &str) -> bool {
    CHAT_ONLY_TOOLS.contains(&name)
}

/// Does this workspace have a plan to work against?
///
/// Errors (unreadable dir, malformed document) resolve to "no plan": losing a
/// tool is recoverable, and failing the whole turn over plan bookkeeping is not.
pub(super) fn workspace_has_plan(workspace: Option<&str>) -> bool {
    workspace
        .map(std::path::Path::new)
        .and_then(|root| crate::plans::store::active(root).ok().flatten())
        .is_some()
}

/// `generate_image` as Agent mode sees it: the same tool, with the
/// `background` argument described (`image::schema_for_projects`). Chat's
/// schema has no such argument, because there the picture IS the reply.
pub(super) struct ProjectImageExecutor {
    inner: Arc<dyn ToolExecutor>,
}

#[async_trait::async_trait]
impl ToolExecutor for ProjectImageExecutor {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn schema(&self) -> crate::agent_runtime::api_client::ToolSchema {
        crate::tools::image::schema_for_projects(self.inner.schema())
    }

    fn timeout_policy(&self) -> Option<crate::tools::timeout::TimeoutPolicy> {
        self.inner.timeout_policy()
    }

    fn requires_permission(&self) -> bool {
        self.inner.requires_permission()
    }

    fn concurrency_safe(&self) -> bool {
        self.inner.concurrency_safe()
    }

    fn uses_frontend_lifecycle(&self) -> bool {
        self.inner.uses_frontend_lifecycle()
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        context: &ToolContext,
    ) -> Result<String, ToolError> {
        self.inner.execute(input, context).await
    }
}

pub(super) struct PlanShellExecutor {
    inner: Arc<dyn ToolExecutor>,
}

#[async_trait::async_trait]
impl ToolExecutor for PlanShellExecutor {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn schema(&self) -> crate::agent_runtime::api_client::ToolSchema {
        self.inner.schema()
    }

    fn timeout_policy(&self) -> Option<crate::tools::timeout::TimeoutPolicy> {
        self.inner.timeout_policy()
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        context: &ToolContext,
    ) -> Result<String, ToolError> {
        let command = input
            .get("command")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                ToolError::InvalidInput("`command` must be a non-empty string".into())
            })?;
        if !is_plan_shell_command_allowed(command) {
            return Err(ToolError::PolicyViolation(
                "Plan mode allows one read-only shell command at a time; use Agent mode for writes, pipelines, or chained commands"
                    .into(),
            ));
        }
        // Validate against the shell the command will run in — a PowerShell
        // or cmd write is invisible to the POSIX read-only rules.
        let requested_shell = input.get("shell").and_then(serde_json::Value::as_str);
        crate::agent_safety::shell_validation::validate_for_shell(
            command,
            ExecutionMode::ReadOnly,
            crate::shell::resolve_kind(requested_shell),
            None,
        )
        .map_err(|error| {
            ToolError::PolicyViolation(format!(
                "Plan mode allows read-only shell commands only: {error}"
            ))
        })?;
        self.inner.execute(input, context).await
    }
}

pub(super) fn is_plan_shell_command_allowed(command: &str) -> bool {
    if command.trim().is_empty()
        || [';', '|', '>', '<', '&', '\n', '\r', '`']
            .iter()
            .any(|token| command.contains(*token))
        || command.contains("$(")
    {
        return false;
    }

    let normalized = command
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if normalized.contains("--output") || normalized.contains(" -o ") {
        return false;
    }
    let simple = [
        "cat",
        "cd",
        "dir",
        "echo",
        "findstr",
        "get-childitem",
        "get-command",
        "get-content",
        "get-item",
        "get-location",
        "get-process",
        "grep",
        "ls",
        "pwd",
        "resolve-path",
        "rg",
        "select-string",
        "test-path",
        "type",
        "where",
        "whoami",
    ];
    if simple
        .iter()
        .any(|allowed| normalized == *allowed || normalized.starts_with(&format!("{allowed} ")))
    {
        return true;
    }

    ["git diff", "git log", "git show", "git status"]
        .iter()
        .any(|allowed| normalized == *allowed || normalized.starts_with(&format!("{allowed} ")))
        || is_read_only_git_branch(&normalized)
}

pub(super) fn is_read_only_git_branch(command: &str) -> bool {
    if command == "git branch" {
        return true;
    }
    let Some(args) = command.strip_prefix("git branch ") else {
        return false;
    };
    let flags: Vec<&str> = args.split_whitespace().collect();
    flags.iter().all(|arg| arg.starts_with('-'))
        && !flags.iter().any(|arg| {
            matches!(
                *arg,
                "-d" | "-D" | "-m" | "-M" | "-c" | "-C" | "--delete" | "--move" | "--copy"
            ) || arg.starts_with("--delete=")
                || arg.starts_with("--move=")
                || arg.starts_with("--copy=")
        })
}
