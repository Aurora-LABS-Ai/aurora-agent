//! The only commands that may change something from the Settings, Providers and
//! Plugins pages: a save of what the person just chose, or an action on this PC
//! that they pressed a button for. All of them wait for today's Aurora to be
//! closed, since it shares what they change or would run beside it.
//!
//! Left off on purpose: the model test (a paid request). Every sign-in and
//! account action is listed in `accounts.rs`: the gate holds them to the same
//! rules.

pub const WRITES: &[&str] = &[
    // Settings
    "save_app_settings_entries",
    "client_prefs_save",
    "set_tool_approval",
    "shell_profiles_add",
    "shell_profiles_remove",
    "shell_profiles_set_enabled",
    "lights_feature_set",
    "lights_save_settings",
    "phone_setup_save",
    "code_index_save_settings",
    // Shells: looking for them saves the list, checking one saves its health.
    "shell_profiles_scan",
    "shell_profiles_verify",
    // Code index
    "code_index_start_build",
    "code_index_cancel_build",
    "code_index_delete_storage",
    // Diagnostics
    "logs_clear",
    "aurora_issues_clear",
    // Lights: these use Bluetooth.
    "lights_scan",
    "lights_test",
    "lights_identify",
    // Starts llama.cpp once.
    "prompt_refine_validate",
    // Claude Code's mod.
    "claude_link_install",
    "claude_link_set_enabled",
    "claude_link_uninstall",
    // The `aurora` command and Explorer's menu, changed on this PC.
    "native_command_install",
    "native_command_remove",
    "native_menu_install",
    "native_menu_remove",
    // A skill deleted from disk; the window's host lets it reach only the
    // skill folders.
    "delete_path",
    // Providers
    "save_provider",
    "delete_provider",
    "upsert_provider_model",
    "delete_provider_model",
    "replace_provider_models",
    "cursor_model_set_enabled",
    // MCP servers
    "mcp_add_server",
    "mcp_update_server",
    "mcp_toggle_server",
    "mcp_remove_server",
    // Starting and stopping servers. A reload starts those set to start.
    "mcp_connect_server",
    "mcp_disconnect_server",
    "mcp_restart_server",
    "mcp_load_servers",
];
