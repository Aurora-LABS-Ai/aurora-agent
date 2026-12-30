//! This install's device id for Claude requests.
//!
//! Claude Code sends `metadata.user_id` on every request as a JSON string of
//! `{device_id, account_uuid, session_id}` (`services/api/claude.ts`,
//! `getAPIMetadata`), where `device_id` is 64 hex characters it makes once
//! and keeps (`getOrCreateUserID`). Aurora sends the same three fields with
//! its own true values: a device id made once on this machine and kept at
//! `<root>/auth/claude-code-device-id`, the signed-in account's real uuid,
//! and the conversation's id. Nothing is derived from a token or copied from
//! Claude Code's own config.

use std::path::PathBuf;
use std::sync::OnceLock;

fn device_path() -> PathBuf {
    crate::paths::auth_dir().join("claude-code-device-id")
}

fn is_device_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn new_device_id() -> String {
    rand::random::<[u8; 32]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The stored id, or a new one written for next time. A failed read or write
/// is logged and the id is still used for this run: a missing device id must
/// never stop a request.
fn load_or_create() -> String {
    let path = device_path();
    match std::fs::read_to_string(&path) {
        Ok(raw) if is_device_id(raw.trim()) => return raw.trim().to_string(),
        Ok(_) => crate::logging::log_warn(
            "claude_code.device",
            &format!("{} is not a device id; writing a new one", path.display()),
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => crate::logging::log_warn(
            "claude_code.device",
            &format!("could not read {}: {err}; writing a new one", path.display()),
        ),
    }
    let id = new_device_id();
    let written = path
        .parent()
        .map(std::fs::create_dir_all)
        .unwrap_or(Ok(()))
        .and_then(|_| std::fs::write(&path, &id));
    if let Err(err) = written {
        crate::logging::log_warn(
            "claude_code.device",
            &format!(
                "could not save the device id to {}: {err}; using it for this run only",
                path.display()
            ),
        );
    }
    id
}

/// This install's device id, read once per run.
pub fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(load_or_create)
}

/// `metadata.user_id` in Claude Code's format. `account_uuid` is empty when
/// the account's uuid is unknown, as Claude Code sends it; `session_id` is
/// the conversation, or a fresh id for a one-off request.
pub fn user_id_metadata(device_id: &str, account_uuid: Option<&str>, session_id: &str) -> String {
    // Written by hand so the keys keep Claude Code's order; a `json!` map
    // sorts them unless serde_json's `preserve_order` is on.
    let quote = |s: &str| serde_json::Value::String(s.to_string()).to_string();
    format!(
        r#"{{"device_id":{},"account_uuid":{},"session_id":{}}}"#,
        quote(device_id),
        quote(account_uuid.unwrap_or("")),
        quote(session_id),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_device_id_is_64_hex_and_differs_each_time() {
        let a = new_device_id();
        let b = new_device_id();
        assert!(is_device_id(&a), "{a}");
        assert_ne!(a, b);
    }

    #[test]
    fn user_id_carries_the_three_fields_in_order() {
        let value = user_id_metadata("d".repeat(64).as_str(), Some("acc-uuid"), "thread-1");
        assert_eq!(
            value,
            format!(
                r#"{{"device_id":"{}","account_uuid":"acc-uuid","session_id":"thread-1"}}"#,
                "d".repeat(64)
            )
        );
    }

    #[test]
    fn an_unknown_account_uuid_is_sent_empty() {
        let value = user_id_metadata("d", None, "s");
        assert!(value.contains(r#""account_uuid":"""#), "{value}");
    }
}
