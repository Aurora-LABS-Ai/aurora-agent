//! Every sign-in and account command that changes something: a sign-in, an
//! account added, removed or made main, a key made or deleted, a model switched
//! on an account, money or a usage reset spent.
//!
//! The Providers page runs them (Alvan, 2026-12-29). They are listed here so that
//! none goes past the checks a save goes through (today's Aurora closed, asked at
//! the moment): both programs keep the same sign-in files. A gate that holds a
//! page by itself (`SaveGate::new`) refuses them outright.
//!
//! The day's copy holds the settings database and `mcp.json`, not the sign-in
//! files these write.

pub const ACCOUNT_WRITES: &[&str] = &[
    "claude_code_auth_begin",
    "claude_code_auth_complete",
    "claude_code_auth_cancel",
    "claude_code_auth_logout",
    "claude_code_account_set_main",
    "claude_code_account_remove",
    "claude_code_account_import_cli",
    "codex_auth_login_begin",
    "codex_auth_login_wait",
    "codex_auth_cancel_login",
    "codex_auth_logout",
    "codex_account_set_main",
    "codex_account_remove",
    "codex_account_import_cli",
    "codex_account_clear_limit",
    "codex_reset_use",
    "cursor_auth_connect",
    "cursor_auth_login_begin",
    "cursor_auth_login_wait",
    "cursor_auth_login_cancel",
    "cursor_auth_sign_out",
    "cursor_models_refresh",
    "cursor_models_set_enabled_bulk",
    "commandcode_auth_login_begin",
    "commandcode_auth_login_wait",
    "commandcode_auth_cancel_login",
    "commandcode_auth_logout",
    "commandcode_auth_store_key",
    "verda_account_add",
    "verda_account_add_from_row",
    "verda_account_edit",
    "verda_account_remove",
    "verda_account_set_main",
    "verda_account_reorder",
    "verda_account_retry",
    "verda_account_enable_model",
    "verda_account_disable_model",
    "verda_account_new_key",
    "verda_account_delete_key",
    "verda_account_import_cli",
    "modal_use_workspace",
    "modal_save_workspace",
    "modal_forget_workspace",
    "modal_cli_create_proxy_token",
    "modal_cli_sign_in",
    "antigravity_auth_login_begin",
    "antigravity_auth_login_wait",
    "antigravity_auth_cancel_login",
    "antigravity_auth_logout",
    "antigravity_account_set_main",
    "antigravity_account_remove",
    "antigravity_account_import_ide",
    "anthropic_console_connect",
    "anthropic_console_disconnect",
    "ark_connect",
    "ark_disconnect",
];
