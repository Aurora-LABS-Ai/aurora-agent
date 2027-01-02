//! The engine as the pages see it: every named command goes through here, so
//! `--log-commands` can list them, and each page runs only what it is meant to.

mod claude_link;
pub mod open;
mod os_integration;
mod skill_paths;
pub mod system;

use std::sync::Arc;

use aurora_engine_link::EngineLink;
use aurora_host::{async_trait, Host};
use aurora_save_gate::{Places, SaveGate, ACCOUNT_WRITES, WRITES};
use serde_json::Value;

use open::{Local, KEPT_HERE, RUN, SWITCHED_OFF};

/// The commands a look-only page needs to show what is there. Anything else is
/// refused.
const READS: &[&str] = &[
    "aurora_issues_read",
    "aurora_mcp_client_config",
    "aurora_mcp_clients",
    "chat_gallery_list",
    "chat_gallery_thumbnail",
    // Whether Claude Code is on this PC and has Aurora's mod.
    "claude_link_status",
    "client_prefs_get",
    "code_index_build_status",
    "code_index_list_folders",
    "code_index_list_storage",
    // The header's light: whether the open project has an index.
    "code_index_probe",
    "cursor_models_list",
    "get_all_providers",
    "get_all_tool_settings",
    "get_app_settings",
    "get_global_skills_path",
    "get_provider",
    // The imported icon packs are one saved text.
    "get_setting",
    // About → Copy details.
    "get_system_info",
    "git_get_file_versions",
    "has_providers",
    "lights_feature_get",
    "lights_get",
    "list_provider_models",
    "list_provider_models_for",
    "logs_recent",
    "mcp_get_config_path",
    "mcp_get_servers",
    "models_dev_catalog",
    // This window and this PC (`system.rs`).
    "native_command_status",
    "native_menu_status",
    "native_outside_status",
    "native_prompt_catalog",
    "phone_setup_get",
    "plan_get_active",
    "provider_catalog_get_presets",
    "provider_list_models",
    "read_file_content",
    "shell_profiles_get",
    "shell_tools_inventory",
    "thread_artifact_list",
    "usage_stats_get",
    "verda_cli_profiles",
];

/// What the account cards read, with the saved sign-in or key of each provider.
/// Switched on for all of them by Alvan on 2026-12-29. They pass while today's
/// Aurora is open too; what changes an account (`ACCOUNT_WRITES`) waits for it
/// to be closed, like every save.
const ACCOUNT_READS: &[&str] = &[
    "anthropic_console_account",
    "anthropic_console_status",
    "antigravity_accounts_list",
    "antigravity_auth_status",
    "antigravity_models_list",
    "antigravity_quota_get",
    "ark_session_status",
    "ark_usage",
    "claude_code_accounts_list",
    "claude_code_auth_status",
    "claude_code_usage_get",
    "codex_accounts_list",
    "codex_auth_status",
    "codex_resets_list",
    "codex_usage_get",
    "commandcode_auth_status",
    "commandcode_usage_get",
    "cursor_auth_status",
    "cursor_state_db_path",
    "cursor_usage_get",
    "deepseek_balance_get",
    "kenari_usage",
    "minimax_usage_get",
    "modal_cli_billing_summary",
    "modal_cli_status",
    "modal_workspace_models",
    "modal_workspaces",
    "opencode_auth_path",
    "opencode_local_key",
    "opencode_usage",
    "verda_overview",
];

pub const REFUSED: &str =
    "This page only shows what is saved for now; changes are switched off in this window.";

/// Said by a page that saves, for what is not a save.
const NOT_HERE: &str = "This cannot be changed here yet.";

/// What a page that may save also asks for, to show or check and change
/// nothing: a provider's list of models, the model test (whose button says that
/// it sends one real request), whether a program or voice folder is ready, and
/// "Hear it" (the voice runs on this PC).
const CLICKED: &[&str] = &[
    "commandcode_list_models",
    "image_provider_discover_models",
    "image_provider_test",
    "mcp_check_command",
    "opencode_models",
    "provider_test_pick",
    "read_aloud_release",
    "read_aloud_speak",
    "read_aloud_validate",
    "speech_stream_validate",
    "speech_validate_config",
];

const NOT_A_SKILL: &str =
    "Not deleted: that is not a skill in this project's or your own skills folder.";

pub struct Guarded {
    link: Arc<dyn Host>,
    read_only: bool,
    /// A page whose saves the gate around it has already let through.
    saves: bool,
    log: bool,
    /// An open host's own preferences; a look-only page shows what is saved.
    local: Option<Local>,
}

impl Guarded {
    /// For the message box, the chat and the panels: see [`open`].
    pub fn open(link: EngineLink, log: bool) -> Arc<dyn Host> {
        Arc::new(Self {
            link: Arc::new(link),
            read_only: false,
            saves: false,
            log,
            local: Some(Local::in_folder(crate::look::folder())),
        })
    }

    /// For Settings, Providers and Plugins: they read, and save what the person
    /// changes, only while today's Aurora is closed and after the day's copy.
    /// `made_up`: a run on made-up data, which today's Aurora does not share.
    /// `None` when there is no place for the copy.
    pub fn saving(link: EngineLink, log: bool, made_up: bool) -> Option<Arc<SaveGate>> {
        let inner = Self::page(Arc::new(link), log, Local::in_folder(crate::look::folder()));
        let gate = SaveGate::beside(inner, Places::here()?);
        Some(Arc::new(if made_up {
            gate.with_clock(|| false, || chrono::Local::now().date_naive())
        } else {
            gate
        }))
    }

    /// What stands inside the gate of a page that saves. It shows this window's
    /// kept choices over the saved ones, and a save drops the kept one.
    fn page(link: Arc<dyn Host>, log: bool, local: Local) -> Arc<dyn Host> {
        Arc::new(Self {
            link,
            read_only: true,
            saves: true,
            log,
            local: Some(local),
        })
    }

    pub fn reading(link: EngineLink, log: bool) -> Arc<dyn Host> {
        Arc::new(Self {
            link: Arc::new(link),
            read_only: true,
            saves: false,
            log,
            local: None,
        })
    }
}

/// Whether a look-only page may run `command`.
fn allowed_reading(command: &str) -> bool {
    READS.contains(&command)
}

/// Whether a page that may save may run `command`.
fn allowed_saving(command: &str) -> bool {
    allowed_reading(command)
        || WRITES.contains(&command)
        || CLICKED.contains(&command)
        || ACCOUNT_READS.contains(&command)
        || ACCOUNT_WRITES.contains(&command)
}

#[async_trait]
impl Host for Guarded {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        let why = if self.saves {
            (!allowed_saving(command)).then_some(NOT_HERE)
        } else if self.read_only {
            (!allowed_reading(command)).then_some(REFUSED)
        } else {
            (!RUN.contains(&command) && !KEPT_HERE.contains(&command)).then_some(SWITCHED_OFF)
        };
        if self.log {
            // The name only: arguments can hold keys.
            println!(
                "command {command}{}{}",
                if self.read_only && !self.saves { " (look only)" } else { "" },
                if why.is_some() { " REFUSED" } else { "" }
            );
        }
        if let Some(why) = why {
            crate::app_log::warn(&format!("refused: {command}"));
            return Err(why.to_string());
        }
        if system::ANSWERED.contains(&command) {
            return system::run(command).await;
        }
        if command.starts_with("claude_link_") {
            return claude_link::run(command, &args).await;
        }
        if command == "delete_path" {
            let global = self.link.call("get_global_skills_path", Value::Null).await?;
            let path = args["path"].as_str().unwrap_or_default();
            if !skill_paths::is_one_skill(path, global.as_str()) {
                crate::app_log::warn("refused: delete_path outside the skill folders");
                return Err(NOT_A_SKILL.to_string());
            }
        }
        match &self.local {
            Some(local) if self.saves && KEPT_HERE.contains(&command) => {
                let saved = self.link.call(command, args.clone()).await?;
                local.forget(command, &args)?;
                Ok(saved)
            }
            Some(local) if KEPT_HERE.contains(&command) => {
                local.keep(command, &args).map(|()| Value::Null)
            }
            Some(local) => Ok(local.over(command, self.link.call(command, args).await?)),
            None => self.link.call(command, args).await,
        }
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.link.events(name)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use aurora_host::{FakeHost, Host as _};
    use aurora_save_gate::{Places, SaveGate};
    use serde_json::{json, Value};

    use super::{allowed_reading, open::Local, Guarded, READS};

    #[test]
    fn nothing_that_changes_is_on_the_read_list() {
        for command in READS {
            for word in ["save", "set_", "delete", "add", "remove", "create", "update", "enable", "disable"] {
                assert!(!command.contains(word), "{command}");
            }
        }
    }

    /// What the Settings, Providers and Plugins pages send that changes
    /// something, starts or stops a program or server, uses Bluetooth, or reads
    /// with a saved sign-in he has not agreed to. None of it may reach the
    /// engine.
    const WRITES: &[&str] = &[
        "anthropic_console_account",
        "anthropic_console_status",
        "verda_overview",
        "antigravity_quota_get",
        "claude_code_usage_get",
        "aurora_issues_clear",
        "chat_gallery_delete",
        "chat_gallery_set_hidden",
        "chat_video_refresh",
        "client_prefs_save",
        "image_direct_generate",
        "thread_create",
        "code_index_cancel_build",
        "code_index_delete_storage",
        "code_index_save_settings",
        "code_index_start_build",
        "lights_feature_set",
        "lights_identify",
        "lights_save_settings",
        "lights_scan",
        "lights_test",
        "logs_clear",
        "mcp_add_server",
        "mcp_check_command",
        "mcp_connect_server",
        "mcp_disconnect_server",
        "mcp_load_servers",
        "mcp_remove_server",
        "mcp_restart_server",
        "mcp_set_workspace",
        "mcp_toggle_server",
        "mcp_update_server",
        "phone_setup_save",
        "prompt_refine_validate",
        "save_app_settings_entries",
        "set_tool_approval",
        "shell_profiles_add",
        "shell_profiles_remove",
        "shell_profiles_scan",
        "shell_profiles_set_enabled",
        "shell_profiles_verify",
    ];

    #[test]
    fn no_write_passes_from_a_look_only_page() {
        for write in WRITES {
            assert!(!allowed_reading(write), "{write}");
        }
        assert!(!allowed_reading("save_provider"));
        assert!(!allowed_reading("shell_execute"));
        assert!(allowed_reading("get_app_settings"));
    }

    /// The account cards work from the Providers page only, and running commands
    /// stays out of it.
    #[test]
    fn a_page_that_saves_runs_the_accounts_and_nothing_else_does() {
        for refused in ["shell_execute", "thread_delete"] {
            assert!(!super::allowed_saving(refused), "{refused}");
        }
        for command in aurora_save_gate::ACCOUNT_WRITES {
            assert!(super::allowed_saving(command), "{command}");
            assert!(!super::open::RUN.contains(command), "{command}");
            assert!(!allowed_reading(command), "{command}");
        }
        for read in super::ACCOUNT_READS {
            assert!(super::allowed_saving(read), "{read}");
            assert!(!aurora_save_gate::ACCOUNT_WRITES.contains(read), "{read} would wait");
        }
        assert!(super::allowed_saving("save_provider"));
        assert!(super::allowed_saving("get_app_settings"));
    }

    /// Accounts are read whether or not today's Aurora is open; a sign-in or a
    /// change of account waits until it is closed.
    #[test]
    fn accounts_are_read_beside_the_other_aurora_and_changed_without_it() {
        for running in [true, false] {
            let (gate, engine, _) = gated(running);
            for read in super::ACCOUNT_READS {
                engine.answer(read, json!({}));
                pollster::block_on(gate.call(read, json!({}))).unwrap_or_else(|e| panic!("{read}: {e}"));
                assert!(reached(&engine, read), "{read}");
            }
        }
        waits("cursor_auth_login_begin", json!({}));
        waits("antigravity_auth_login_begin", json!({}));
        goes_through("cursor_auth_login_begin", json!({}));
        goes_through("antigravity_auth_login_begin", json!({}));
    }

    /// Every command the Providers page names is one it may run, so no card can
    /// be half switched off.
    #[test]
    fn every_command_the_providers_page_names_may_run() {
        let mut folders =
            vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/providers/src")];
        let known = ["anthropic_", "antigravity_", "ark_", "claude_code_", "codex_", "commandcode_",
            "cursor_", "deepseek_", "kenari_", "minimax_", "modal_", "opencode_", "verda_"];
        let ends = ["_account", "_accounts", "_accounts_list", "_status", "_usage", "_usage_get", "_overview",
            "_begin", "_wait", "_complete", "_cancel", "_cancel_login", "_login_cancel", "_logout", "_sign_out",
            "_connect", "_disconnect", "_list", "_use", "_get", "_models", "_refresh", "_set_main", "_remove"];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("the package").flatten() {
                let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
                if path.is_dir() {
                    folders.push(path);
                } else if name.ends_with(".rs") && !name.contains("test") {
                    let source = std::fs::read_to_string(&path).expect("a source file");
                    for word in source.split('"').filter(|word| {
                        word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                            && known.iter().any(|start| word.starts_with(start))
                            && ends.iter().any(|end| word.ends_with(end))
                    }) {
                        seen += 1;
                        assert!(super::allowed_saving(word), "{word} ({name}) is refused");
                    }
                }
            }
        }
        assert!(seen > 40, "the commands were not found: {seen}");
    }

    /// A page's host over a made-up engine, inside the gate, with today's
    /// Aurora running or closed.
    fn gated(running: bool) -> (SaveGate, Arc<FakeHost>, std::path::PathBuf) {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "aurora-window-gated-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::SeqCst)
        ));
        let places = Places::under(&root);
        std::fs::create_dir_all(places.database.parent().expect("parent")).expect("folder");
        rusqlite::Connection::open(&places.database)
            .expect("database")
            .execute_batch("CREATE TABLE app_settings (key TEXT, value TEXT);")
            .expect("tables");
        let engine = Arc::new(FakeHost::new());
        engine.answer("mcp_get_config_path", json!(root.join("mcp.json").to_string_lossy()));
        engine.answer("get_global_skills_path", json!("C:/made/.agent/skills"));
        for write in aurora_save_gate::WRITES.iter().chain(aurora_save_gate::ACCOUNT_WRITES) {
            engine.answer(write, json!(null));
        }
        let inner = Guarded::page(engine.clone(), false, Local::in_folder(Some(root.join("window"))));
        let gate = SaveGate::beside(inner, places)
            .with_clock(move || running, || chrono::Local::now().date_naive());
        (gate, engine, root)
    }

    fn reached(engine: &FakeHost, command: &str) -> bool {
        engine.calls().iter().any(|call| call.command == command)
    }

    fn goes_through(command: &str, args: Value) {
        let (gate, engine, _) = gated(false);
        pollster::block_on(gate.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"));
        assert!(reached(&engine, command), "{command} did not reach the engine");
    }

    fn waits(command: &str, args: Value) {
        let (gate, engine, _) = gated(true);
        assert_eq!(
            pollster::block_on(gate.call(command, args)),
            Err(aurora_save_gate::CLOSE_THE_OTHER.to_string()),
            "{command}"
        );
        assert!(!reached(&engine, command), "{command} reached the engine while locked");
    }

    macro_rules! action {
        ($through:ident, $locked:ident, $command:literal, $args:expr) => {
            #[test]
            fn $through() {
                goes_through($command, $args);
            }

            #[test]
            fn $locked() {
                waits($command, $args);
            }
        };
    }

    action!(a_shell_can_be_added, adding_a_shell_waits, "shell_profiles_add", json!({"path": "x"}));
    action!(a_shell_can_be_removed, removing_a_shell_waits, "shell_profiles_remove", json!({"id": "x"}));
    action!(shells_can_be_scanned, scanning_shells_waits, "shell_profiles_scan", json!({}));
    action!(a_shell_can_be_switched, switching_a_shell_waits, "shell_profiles_set_enabled", json!({"id": "x", "enabled": true}));
    action!(a_shell_can_be_checked, checking_a_shell_waits, "shell_profiles_verify", json!({"id": "x"}));
    action!(an_index_can_be_built, building_an_index_waits, "code_index_start_build", json!({"workspacePath": "x"}));
    action!(a_build_can_be_stopped, stopping_a_build_waits, "code_index_cancel_build", json!({"workspacePath": "x"}));
    action!(an_index_can_be_deleted, deleting_an_index_waits, "code_index_delete_storage", json!({"projectId": "x"}));
    action!(the_log_can_be_cleared, clearing_the_log_waits, "logs_clear", json!({}));
    action!(reports_can_be_cleared, clearing_reports_waits, "aurora_issues_clear", json!({}));
    action!(lights_can_be_looked_for, looking_for_lights_waits, "lights_scan", json!({}));
    action!(a_moment_can_be_tried, trying_a_moment_waits, "lights_test", json!({"moment": "done"}));
    action!(a_strip_can_be_found, finding_a_strip_waits, "lights_identify", json!({"stripId": "x"}));
    action!(refine_can_be_checked, checking_refine_waits, "prompt_refine_validate", json!({"config": {}}));
    action!(a_server_can_be_connected, connecting_waits, "mcp_connect_server", json!({"id": "x"}));
    action!(a_server_can_be_disconnected, disconnecting_waits, "mcp_disconnect_server", json!({"id": "x"}));
    action!(a_server_can_be_restarted, restarting_waits, "mcp_restart_server", json!({"id": "x"}));
    action!(servers_can_be_reread, rereading_servers_waits, "mcp_load_servers", json!({}));
    action!(a_skill_can_be_deleted, deleting_a_skill_waits, "delete_path", json!({"path": "E:/repo/.aurora/skills/tidy"}));

    /// Changes to this PC wait for today's Aurora like every save. Only the
    /// locked side is tried: unlocked, they would change this PC.
    #[test]
    fn changes_to_this_pc_wait_for_the_other_aurora() {
        for command in [
            "claude_link_install",
            "native_command_install",
            "native_command_remove",
            "native_menu_install",
            "native_menu_remove",
        ] {
            assert!(super::allowed_saving(command), "{command}");
            assert!(!allowed_reading(command), "{command} from a look-only page");
            assert!(!super::open::RUN.contains(&command), "{command} from the chat");
            waits(command, json!({}));
        }
    }

    /// The delete that the page asks for reaches only a skill.
    #[test]
    fn deleting_anything_but_a_skill_is_refused() {
        let (gate, engine, _) = gated(false);
        for path in ["E:/repo/src", "C:/made/.agent/skills", "E:/repo/.aurora/skills/../.."] {
            let refused = pollster::block_on(gate.call("delete_path", json!({"path": path})));
            assert_eq!(refused, Err(super::NOT_A_SKILL.to_string()), "{path}");
        }
        assert!(!reached(&engine, "delete_path"));
        pollster::block_on(gate.call("delete_path", json!({"path": "C:/made/.agent/skills/tidy"})))
            .expect("a skill of his own");
    }

    /// Plan picked in the message box is kept in this window; once a page saves
    /// the same setting, the saved one is what counts and what is shown.
    #[test]
    fn a_pages_save_replaces_the_choice_the_window_kept() {
        let (gate, engine, root) = gated(false);
        let local = Local::in_folder(Some(root.join("window")));
        let plan = json!({"entries": [["agentExecutionMode", "plan"]]});
        local.keep("save_app_settings_entries", &plan).expect("kept");
        engine.answer("get_app_settings", json!({"agentExecutionMode": "agent"}));
        let read = || pollster::block_on(gate.call("get_app_settings", json!({}))).expect("read");
        assert_eq!(read()["agentExecutionMode"], "plan", "the page shows what the window does");
        let agent = json!({"entries": [["agentExecutionMode", "agent"]]});
        pollster::block_on(gate.call("save_app_settings_entries", agent)).expect("saved");
        assert!(reached(&engine, "save_app_settings_entries"), "the save is the shared one");
        assert_eq!(read()["agentExecutionMode"], "agent");
    }

    #[test]
    fn an_open_host_runs_nothing_that_changes_a_shared_setting() {
        for write in [
            "save_provider", "upsert_provider_model", "delete_provider", "delete_provider_model",
            "replace_provider_models", "set_tool_approval", "mcp_add_server", "mcp_toggle_server",
            "mcp_set_workspace", "lights_signal", "lights_save_settings", "phone_setup_save",
            "shell_profiles_add", "code_index_start_build", "code_index_save_settings",
            "chat_memory_add_fact",
        ] {
            assert!(!super::open::RUN.contains(&write), "{write}");
            assert!(!super::open::KEPT_HERE.contains(&write), "{write}");
        }
        for name in super::open::RUN {
            assert!(!name.starts_with("save_") && !name.starts_with("set_"), "{name}");
        }
    }

    /// Every command the packages name is sorted: run, kept here, or refused
    /// on purpose.
    #[test]
    fn every_command_the_packages_name_is_sorted() {
        const REFUSED_HERE: &[&str] = &[
            "chat_memory_rebuild_index", "delete_provider", "delete_provider_model", "lights_signal",
            "replace_provider_models", "save_provider", "upsert_provider_model",
            // Named only by a package's own tests.
            "file_edit", "file_write", "other",
            // The editor's own, answered on this PC without the engine.
            "editor_read_file", "editor_write_file",
            // Answered by `desktop::Desktop`, which stands before this one.
            "reveal_in_explorer",
        ];
        let packages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates");
        let mut folders = vec![packages];
        let mut unsorted = Vec::new();
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("the packages").flatten() {
                let path = entry.path();
                // The engine link itself and the test stand-ins are not callers.
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    // The Settings, Providers and Plugins pages only ever get the
                    // look-only host (their own test is below).
                    let looks_only = ["settings", "providers", "plugins", "save-gate"];
                    if !["engine-link", "host", "browser", "tests", "examples", "target"].contains(&name.as_str())
                        && !looks_only.contains(&name.as_str())
                    {
                        folders.push(path);
                    }
                    continue;
                }
                if !name.ends_with(".rs") || name.contains("test") || name == "sample.rs" {
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a source file");
                for after in source.split(".call(").skip(1) {
                    let Some(command) = after.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    let command = command.split('"').next().unwrap_or_default();
                    seen += 1;
                    let known = super::open::RUN.contains(&command)
                        || super::open::KEPT_HERE.contains(&command)
                        || REFUSED_HERE.contains(&command)
                        // Looked at only, by the Settings pages.
                        || allowed_reading(command)
                        || WRITES.contains(&command);
                    if !known {
                        unsorted.push(format!("{command} ({})", path.display()));
                    }
                }
            }
        }
        assert!(seen > 40, "the calls were not found: {seen}");
        assert!(unsorted.is_empty(), "in no list: {unsorted:#?}");
    }

    #[test]
    fn a_choice_is_kept_here_and_read_back_over_the_saved_one() {
        let folder = std::env::temp_dir().join(format!("aurora-window-prefs-{}", std::process::id()));
        let local = Local::in_folder(Some(folder));
        local
            .keep("save_app_settings_entries", &json!({"entries": [["agentExecutionMode", "plan"]]}))
            .expect("kept");
        local
            .keep("client_prefs_save", &json!({"entries": [["diff", "split"]]}))
            .expect("kept");
        // Fast would not reach a request: refused. The thinking flag stays
        // what is saved.
        let fast = json!({"entries": [["agw:cursor-fast", "{}"]]});
        assert!(local.keep("client_prefs_save", &fast).is_err());
        local
            .keep("save_app_settings_entries", &json!({"entries": [["thinkingEnabled", true]]}))
            .expect("kept");
        let settings = local.over("get_app_settings", json!({"agentExecutionMode": "agent", "other": 1}));
        assert_eq!(settings, json!({"agentExecutionMode": "plan", "other": 1}));
        let prefs = local.over("client_prefs_get", json!({"values": {"theme": "x"}}));
        assert_eq!(prefs, json!({"values": {"theme": "x", "diff": "split"}}));
    }

    #[test]
    fn every_command_the_picture_pages_call_is_sorted() {
        let sources = [
            include_str!("../../../crates/gallery/src/page.rs"),
            include_str!("../../../crates/gallery/src/make.rs"),
            include_str!("../../../crates/gallery/src/wall.rs"),
            include_str!("../../../crates/gallery/src/viewer.rs"),
            include_str!("../../../crates/gallery/src/video.rs"),
        ];
        let mut seen = 0;
        for source in sources {
            for after in source.split(".call(").skip(1) {
                let Some(name) = after.trim_start().strip_prefix('"') else {
                    continue;
                };
                let name = name.split('"').next().unwrap_or_default();
                seen += 1;
                assert!(allowed_reading(name) || WRITES.contains(&name), "{name} is in neither list");
            }
        }
        assert!(seen >= 3, "the calls were not found: {seen}");
    }

    /// A command the pages gain must be sorted into one list or the other.
    #[test]
    fn every_command_the_settings_pages_name_is_sorted() {
        // The files of the package that name engine commands.
        let sources = [
            include_str!("../../../crates/settings/src/commands.rs"),
            include_str!("../../../crates/settings/src/pages/tools/shells.rs"),
            include_str!("../../../crates/plugins/src/commands.rs"),
        ];
        for source in sources {
            // Quoted words with an underscore.
            let named = source.split('"').skip(1).step_by(2).filter(|word| {
                word.contains('_') && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            });
            for name in named {
                // Events, not commands.
                let known = allowed_reading(name)
                    || super::CLICKED.contains(&name)
                    || aurora_save_gate::WRITES.contains(&name)
                    || WRITES.contains(&name)
                    || name == "lights_changed"
                    || name == "mcp_servers_changed";
                assert!(known, "{name} is in neither list");
            }
        }
    }
}
