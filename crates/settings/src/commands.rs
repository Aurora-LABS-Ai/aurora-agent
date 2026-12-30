//! Every engine command Settings uses, typed. Nothing else in this crate calls
//! the host, so this file is the whole of what Settings can read and change.

use std::collections::BTreeMap;

use aurora_host::Host;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Map, Value};

async fn call(host: &dyn Host, command: &str, args: Value) -> Result<Value, String> {
    host.call(command, args).await
}

async fn run(host: &dyn Host, command: &str, args: Value) -> Result<(), String> {
    host.call(command, args).await.map(drop)
}

/// The command's answer, or why it could not be understood.
async fn typed<T: DeserializeOwned>(host: &dyn Host, command: &str, args: Value) -> Result<T, String> {
    let value = call(host, command, args).await?;
    serde_json::from_value(value)
        .map_err(|error| format!("“{command}” answered in an unexpected shape: {error}"))
}

// ── App settings (today's `databaseService`) ──

pub(crate) async fn app_settings(host: &dyn Host) -> Result<Map<String, Value>, String> {
    typed(host, "get_app_settings", json!({})).await
}

/// Writes only these keys, in one transaction.
pub(crate) async fn save_app_settings(
    host: &dyn Host,
    entries: Vec<(String, Value)>,
) -> Result<(), String> {
    run(host, "save_app_settings_entries", json!({ "entries": entries })).await
}

// ── Interface preferences held by the engine (today's `engine-prefs.ts`) ──

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ClientPrefs {
    /// Whether any window has ever handed its preferences to this engine.
    pub seeded: bool,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

pub(crate) async fn client_prefs(host: &dyn Host) -> Result<ClientPrefs, String> {
    typed(host, "client_prefs_get", json!({})).await
}

pub(crate) async fn save_client_pref(
    host: &dyn Host,
    key: &str,
    value: String,
) -> Result<(), String> {
    run(host, "client_prefs_save", json!({ "entries": [[key, value]] })).await
}

// ── Providers, for the "which model does this job" pickers (read only) ──

/// The engine writes a value it does not have as `null`; leaving it out means
/// the same and lets the shared types read the row.
fn without_nulls(mut row: Value) -> Value {
    if let Some(fields) = row.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    row
}

async fn rows<T: DeserializeOwned>(host: &dyn Host, command: &str) -> Result<Vec<T>, String> {
    let rows: Vec<Value> = typed(host, command, json!({})).await?;
    // A row this build cannot read is left out of the picker; the others stay.
    Ok(rows
        .into_iter()
        .filter_map(|row| serde_json::from_value(without_nulls(row)).ok())
        .collect())
}

pub(crate) async fn providers(host: &dyn Host) -> Result<Vec<aurora_models::Provider>, String> {
    rows(host, "get_all_providers").await
}

pub(crate) async fn models(host: &dyn Host) -> Result<Vec<aurora_models::Model>, String> {
    rows(host, "list_provider_models").await
}

// ── Tool approval ──

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolSetting {
    tool_name: String,
    approval_mode: String,
}

/// `tool name -> auto | always_ask | deny`, only the tools ever set.
pub(crate) async fn tool_settings(host: &dyn Host) -> Result<BTreeMap<String, String>, String> {
    let rows: Vec<ToolSetting> = typed(host, "get_all_tool_settings", json!({})).await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.tool_name, row.approval_mode))
        .collect())
}

pub(crate) async fn set_tool_approval(host: &dyn Host, tool: &str, mode: &str) -> Result<(), String> {
    let args = json!({ "toolName": tool, "approvalMode": mode });
    run(host, "set_tool_approval", args).await
}

// ── Shells (today's `services/workspace/shell-profiles.ts`) ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ShellHealth {
    /// `ready`, `degraded` or `failed`.
    pub state: String,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ShellProfile {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub path: String,
    pub enabled: bool,
    pub preferred: bool,
    pub source: String,
    pub version: Option<String>,
    pub health: ShellHealth,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ShellProfiles {
    pub profiles: Vec<ShellProfile>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FoundTool {
    pub name: String,
    pub path: String,
}

/// Every change answers with the whole registry.
pub(crate) async fn shell_profiles(
    host: &dyn Host,
    command: &str,
    args: Value,
) -> Result<ShellProfiles, String> {
    typed(host, command, args).await
}

pub(crate) async fn shell_tools(host: &dyn Host) -> Result<Vec<FoundTool>, String> {
    typed(host, "shell_tools_inventory", json!({})).await
}

// ── Diagnostics (today's `kernel/services/diagnostics.ts`) ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LogEntry {
    pub at: String,
    pub level: String,
    pub component: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LogSnapshot {
    pub path: String,
    /// Oldest first, as in the file.
    pub entries: Vec<LogEntry>,
    pub bytes: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct IssueReport {
    pub path: String,
    pub exists: bool,
    pub content: String,
}

pub(crate) async fn recent_logs(host: &dyn Host, limit: usize) -> Result<LogSnapshot, String> {
    typed(host, "logs_recent", json!({ "limit": limit })).await
}

pub(crate) async fn clear_logs(host: &dyn Host) -> Result<(), String> {
    run(host, "logs_clear", json!({})).await
}

pub(crate) async fn agent_issues(host: &dyn Host) -> Result<IssueReport, String> {
    typed(host, "aurora_issues_read", json!({})).await
}

pub(crate) async fn clear_agent_issues(host: &dyn Host) -> Result<(), String> {
    run(host, "aurora_issues_clear", json!({})).await
}

// ── Lights ──

pub(crate) async fn lights_feature(host: &dyn Host) -> Result<bool, String> {
    typed(host, "lights_feature_get", json!({})).await
}

/// Answers what the switch is afterwards.
pub(crate) async fn set_lights_feature(host: &dyn Host, enabled: bool) -> Result<bool, String> {
    typed(host, "lights_feature_set", json!({ "enabled": enabled })).await
}

// ── Phone control (today's `adapters/phone-setup.ts`) ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PhoneMissing {
    pub id: String,
    pub title: String,
    pub fix: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PhoneAvd {
    pub display_name: String,
    pub runnable: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PhoneReport {
    pub ready: bool,
    pub default_folder: Option<String>,
    pub phones: Vec<PhoneAvd>,
    pub missing: Vec<PhoneMissing>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PhoneConfig {
    pub sdk_path: String,
    pub default_phone: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PhoneSetup {
    pub report: PhoneReport,
    pub config: PhoneConfig,
}

pub(crate) async fn phone_setup(host: &dyn Host) -> Result<PhoneSetup, String> {
    typed(host, "phone_setup_get", json!({})).await
}

pub(crate) async fn save_phone_setup(
    host: &dyn Host,
    sdk_path: &str,
    default_phone: &str,
) -> Result<PhoneSetup, String> {
    let args = json!({ "sdkPath": sdk_path, "defaultPhone": default_phone });
    typed(host, "phone_setup_save", args).await
}

// ── Other agents ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct McpClientConfig {
    pub snippet: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct McpClientSession {
    pub pid: u32,
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub connected_at_ms: i64,
}

pub(crate) async fn mcp_client_config(host: &dyn Host) -> Result<McpClientConfig, String> {
    typed(host, "aurora_mcp_client_config", json!({})).await
}

pub(crate) async fn mcp_clients(host: &dyn Host) -> Result<Vec<McpClientSession>, String> {
    typed(host, "aurora_mcp_clients", json!({})).await
}

// ── Voice input and read aloud: is it ready? ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Ready {
    pub ready: bool,
    pub message: String,
    /// Read aloud only: the voices in the folder.
    pub voices: Vec<String>,
}

/// One of `speech_validate_config`, `speech_stream_validate` and
/// `read_aloud_validate`.
pub(crate) async fn ready(host: &dyn Host, command: &str, args: Value) -> Result<Ready, String> {
    typed(host, command, args).await
}

// ── Claude Code (today's `ClaudeCodeLinkRow.tsx`) ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ClaudeLink {
    pub claude_found: bool,
    pub claude_version: Option<String>,
    pub plugin_installed: bool,
    pub plugin_enabled: bool,
    pub plugin_version: Option<String>,
    pub bundled_version: String,
    pub update_available: bool,
    pub dev_copies: usize,
    pub error: Option<String>,
}

/// The status, or what it is after turning the mod on / off (`Some(on)`).
pub(crate) async fn claude_link(host: &dyn Host, set: Option<bool>) -> Result<ClaudeLink, String> {
    match set {
        None => typed(host, "claude_link_status", json!({})).await,
        Some(on) => typed(host, "claude_link_set_enabled", json!({ "enabled": on })).await,
    }
}

pub(crate) async fn remove_claude_link(host: &dyn Host) -> Result<ClaudeLink, String> {
    typed(host, "claude_link_uninstall", json!({})).await
}

pub(crate) async fn install_claude_link(host: &dyn Host) -> Result<ClaudeLink, String> {
    typed(host, "claude_link_install", json!({})).await
}

// ── This window and this PC (the native window's own) ──

/// What the `aurora` command or Explorer's menu runs now.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Installed {
    /// `none`, `ours` or `other`.
    pub state: String,
}

/// `what` is `command` or `menu`; `change` installs or removes it first.
pub(crate) async fn installed(host: &dyn Host, what: &str, change: Option<bool>) -> Result<Installed, String> {
    let act = match change {
        Some(true) => "install",
        Some(false) => "remove",
        None => "status",
    };
    typed(host, &format!("native_{what}_{act}"), json!({})).await
}

/// Which window takes the work sent from outside, in words.
pub(crate) async fn outside_note(host: &dyn Host) -> Result<String, String> {
    let value = call(host, "native_outside_status", json!({})).await?;
    Ok(value["note"].as_str().unwrap_or_default().to_string())
}

// ── Code index (today's `services/code-index/code-index.ts`) ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct IndexStats {
    pub built: bool,
    pub files: u64,
    pub cache_bytes: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct BuildJob {
    pub phase: String,
    pub completed_files: u64,
    pub total_files: u64,
    pub current_source: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct BuildSnapshot {
    pub index: IndexStats,
    /// Kept whole: a save sends every field back, including ones this build
    /// does not know.
    pub settings: Map<String, Value>,
    pub job: Option<BuildJob>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FolderCount {
    pub path: String,
    pub files: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct FolderList {
    pub total_files: u64,
    pub folders: Vec<FolderCount>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct StoredIndex {
    pub project_id: String,
    pub workspace: String,
    pub bytes: u64,
    pub updated_at: Option<i64>,
    pub building: bool,
    pub workspace_exists: bool,
}

pub(crate) async fn index_status(host: &dyn Host, root: &str) -> Result<BuildSnapshot, String> {
    typed(host, "code_index_build_status", json!({ "workspacePath": root })).await
}

pub(crate) async fn save_index_settings(
    host: &dyn Host,
    root: &str,
    settings: &Map<String, Value>,
) -> Result<(), String> {
    let args = json!({ "workspacePath": root, "settings": settings });
    run(host, "code_index_save_settings", args).await
}

pub(crate) async fn index_folders(host: &dyn Host, root: &str) -> Result<FolderList, String> {
    typed(host, "code_index_list_folders", json!({ "workspacePath": root })).await
}

pub(crate) async fn start_index_build(host: &dyn Host, root: &str) -> Result<(), String> {
    run(host, "code_index_start_build", json!({ "workspacePath": root })).await
}

pub(crate) async fn cancel_index_build(host: &dyn Host, root: &str) -> Result<(), String> {
    run(host, "code_index_cancel_build", json!({ "workspacePath": root })).await
}

pub(crate) async fn index_storage(host: &dyn Host) -> Result<Vec<StoredIndex>, String> {
    typed(host, "code_index_list_storage", json!({})).await
}

pub(crate) async fn delete_index_storage(host: &dyn Host, project_id: &str) -> Result<(), String> {
    run(host, "code_index_delete_storage", json!({ "projectId": project_id })).await
}

/// The event carrying the whole status after any change.
pub(crate) const LIGHTS_CHANGED: &str = "lights_changed";

/// `{settings, status}`. The settings are kept whole: a save sends every field
/// back, including the feature switch the Lights page does not show.
pub(crate) async fn lights(host: &dyn Host) -> Result<Value, String> {
    call(host, "lights_get", json!({})).await
}

pub(crate) async fn save_lights(host: &dyn Host, settings: &Value) -> Result<Value, String> {
    call(host, "lights_save_settings", json!({ "settings": settings })).await
}

pub(crate) async fn scan_lights(host: &dyn Host) -> Result<Value, String> {
    call(host, "lights_scan", json!({})).await
}

pub(crate) async fn test_light_moment(host: &dyn Host, kind: &str) -> Result<(), String> {
    run(host, "lights_test", json!({ "moment": kind })).await
}

pub(crate) async fn identify_strip(host: &dyn Host, id: &str) -> Result<(), String> {
    run(host, "lights_identify", json!({ "stripId": id })).await
}

// ── Profile ──

/// Raised after a request's usage is recorded.
pub(crate) const USAGE_UPDATED: &str = "usage-updated";

pub(crate) async fn usage_stats(
    host: &dyn Host,
) -> Result<crate::pages::profile::data::UsageStats, String> {
    typed(host, "usage_stats_get", json!({})).await
}

// ── Prompt refine ──

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RefineValidation {
    pub ready: bool,
    pub message: String,
}

pub(crate) async fn validate_refine(
    host: &dyn Host,
    llama_dir: &str,
    model_path: &str,
    device: &str,
    chat_format: &str,
) -> Result<RefineValidation, String> {
    let config = json!({
        "llamaDir": llama_dir,
        "modelPath": model_path,
        "device": device,
        "chatFormat": chat_format,
    });
    typed(host, "prompt_refine_validate", json!({ "config": config })).await
}
