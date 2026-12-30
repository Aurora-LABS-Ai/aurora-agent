//! What an open host may run: everything a chat needs and writes to the chat
//! itself, and nothing that changes a setting today's Aurora shares. A
//! preference the message box or a panel saves (Agent / Plan, the picked model,
//! how a diff is shown) is kept in this window's own folder and read back over
//! the saved one. What is not named here is refused and its name logged.
//!
//! Worker 3's save gate, when the person allows it, goes around
//! [`super::Guarded::open`]: it is the one place these writes are decided.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// Reads, writes to a chat, and things the person asks to run.
pub const RUN: &[&str] = &[
    // The ring's plan limits, like Codex's and Cursor's below.
    "anthropic_console_account",
    "antigravity_quota_get",
    "claude_code_usage_get",
    "agent_cancel_queued_message",
    "agent_enqueue_message",
    "agent_stop_waiting",
    "agent_subagent_kill",
    "agent_subagent_list",
    "agent_subagent_load",
    // The pinned agent cards, kept with their own chat.
    "agent_subagent_rail_get",
    "agent_subagent_rail_set",
    // Asked by the editor's "Open in File Explorer"; `desktop.rs` answers it
    // on the way here.
    "reveal_in_explorer",
    // The New tab page's "Running" list: reads logs and asks the addresses.
    "browser_local_servers",
    "cancel_command_stream",
    "chat_gallery_delete",
    "chat_gallery_list",
    "chat_gallery_set_hidden",
    "chat_gallery_thumbnail",
    // "Check status" on a video still being made.
    "chat_video_refresh",
    "chat_memory_list_facts",
    "chat_memory_stats",
    "client_prefs_get",
    "codex_usage_get",
    "commandcode_usage_get",
    "conversation_stats_get",
    "cursor_models_list",
    "cursor_usage_get",
    "explorer_list_files",
    "file_read",
    "get_all_providers",
    "get_all_tool_settings",
    "get_app_settings",
    "get_global_skills_path",
    "get_provider",
    "get_system_info",
    "git_get_file_versions",
    "git_get_status",
    "git_is_repository",
    "has_providers",
    "image_direct_generate",
    "kenari_usage",
    "lights_feature_get",
    "list_provider_models",
    "list_provider_models_for",
    "mcp_get_config_path",
    "mcp_get_servers",
    "minimax_usage_get",
    "models_dev_catalog",
    "native_context",
    "native_enqueue",
    "native_prompt_catalog",
    "native_refine_cloud",
    "native_queued",
    // Starter rows and quick replies the person switched on.
    "native_starters_write",
    "native_suggest",
    "native_take_queued",
    "opencode_usage",
    "phone_panel_button",
    "phone_panel_cancel_start",
    "phone_panel_keyboard",
    "phone_panel_restart",
    "phone_panel_screenshot",
    "phone_panel_start",
    "phone_panel_state",
    "phone_panel_stop",
    "phone_panel_touch",
    "phone_setup_get",
    "plan_get_active",
    "plan_set_step_status",
    "project_run_scripts",
    "project_stats_get",
    "prompt_refine_cancel",
    "prompt_refine_dictation",
    "prompt_refine_run",
    "provider_catalog_get_presets",
    "read_aloud_release",
    "read_aloud_speak",
    "read_aloud_validate",
    "read_directory",
    "read_file_content",
    "shell_background_run_dismiss",
    "shell_background_runs",
    "shell_profiles_get",
    "shell_read_output",
    "starter_prompts_cached",
    "starter_prompts_outcome",
    // Typing help: the dictionaries and the learned words on this PC.
    "typing_assist_correct",
    "typing_assist_ensure_ready",
    "typing_assist_flush",
    "typing_assist_learn",
    "typing_assist_query",
    "typing_assist_undo_correct",
    "speech_stream_arm",
    "speech_stream_cancel",
    "speech_stream_shutdown",
    "speech_stream_stop",
    "speech_stream_validate",
    "speech_stream_write",
    "speech_transcribe_pcm",
    "speech_validate_config",
    "start_fs_watcher",
    "subagent_thread_load",
    "terminal_pty_attach_events",
    "terminal_pty_kill",
    "terminal_pty_open_events",
    "terminal_pty_resize",
    "terminal_pty_running",
    "terminal_pty_write",
    "thread_artifact_list",
    "thread_artifact_select",
    "thread_create",
    "thread_delete",
    "thread_duplicate",
    "thread_folder",
    "thread_list_summaries",
    "thread_load",
    "thread_move_to_project",
    "thread_set_archived",
    "thread_set_execution_mode",
    "thread_set_model",
    "thread_set_pinned",
    "thread_update_title",
    "thread_usage_breakdown",
    "todo_list_for_thread",
    "usage_stats_get",
];

/// Saves of a preference: kept here, not in the shared settings.
pub const KEPT_HERE: &[&str] = &["client_prefs_save", "save_app_settings_entries"];

/// Said when something that would change a shared setting is asked for.
pub const SWITCHED_OFF: &str =
    "Not changed: this window does not change the settings it shares with Aurora yet.";

/// Choices the engine reads from the saved settings only: kept here they would
/// show a state no request has. Fast is refused; the thinking flag that comes
/// with a model pick is left as saved.
const FAST: &str = "agw:cursor-fast";
const THINKING: &str = "thinkingEnabled";

const FILE: &str = "native-prefs.json";

/// The preferences kept in this window's folder.
pub struct Local {
    file: Option<PathBuf>,
}

impl Local {
    pub fn in_folder(folder: Option<PathBuf>) -> Self {
        Self {
            file: folder.map(|folder| folder.join(FILE)),
        }
    }

    fn kept(&self) -> Map<String, Value> {
        self.file
            .as_deref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|words| serde_json::from_str(&words).ok())
            .unwrap_or_default()
    }

    /// Take in the `[[key, value], …]` of a save.
    pub fn keep(&self, command: &str, args: &Value) -> Result<(), String> {
        let file = self
            .file
            .as_deref()
            .ok_or("The choice was not kept: this window has no folder of its own.")?;
        let entries = args["entries"]
            .as_array()
            .ok_or("The choice was not kept: it could not be read.")?;
        if entries.iter().any(|entry| entry[0] == FAST) {
            return Err(SWITCHED_OFF.to_string());
        }
        let mut all = self.kept();
        let part = all.entry(command).or_insert_with(|| json!({}));
        for entry in entries {
            if let Some(key) = entry[0].as_str().filter(|key| *key != THINKING) {
                part[key] = entry[1].clone();
            }
        }
        write(file, &Value::Object(all))
            .map_err(|error| format!("The choice was not kept: {error}"))
    }

    /// A page's save of these keys reached the shared settings: from now on that
    /// is the choice, so the one kept here must not lie over it.
    pub fn forget(&self, command: &str, args: &Value) -> Result<(), String> {
        let (Some(file), Some(entries)) = (self.file.as_deref(), args["entries"].as_array()) else {
            return Ok(());
        };
        let mut all = self.kept();
        let Some(part) = all.get_mut(command).and_then(Value::as_object_mut) else {
            return Ok(());
        };
        let before = part.len();
        for entry in entries {
            if let Some(key) = entry[0].as_str() {
                part.remove(key);
            }
        }
        if part.len() == before {
            return Ok(());
        }
        write(file, &Value::Object(all))
            .map_err(|error| format!("Saved, but this window's older choice stays: {error}"))
    }

    /// The saved answer to a read, with this window's choices over it.
    pub fn over(&self, command: &str, mut saved: Value) -> Value {
        let all = self.kept();
        let (save, at) = match command {
            "get_app_settings" => ("save_app_settings_entries", None),
            "client_prefs_get" => ("client_prefs_save", Some("values")),
            _ => return saved,
        };
        let Some(mine) = all.get(save).and_then(Value::as_object) else {
            return saved;
        };
        let target = match at {
            Some(at) => {
                if !saved[at].is_object() {
                    saved[at] = json!({});
                }
                &mut saved[at]
            }
            None => &mut saved,
        };
        for (key, value) in mine {
            target[key.as_str()] = value.clone();
        }
        saved
    }
}

fn write(file: &Path, all: &Value) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("json.writing");
    std::fs::write(&part, all.to_string())?;
    std::fs::rename(part, file)
}
