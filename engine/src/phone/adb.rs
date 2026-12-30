//! `adb`, for everything the emulator's control channel does not cover:
//! apps, logs, the element tree, device settings, a shell.
//!
//! Every call names its device (`-s <serial>`) and has a time limit. A stuck
//! `adb` is killed with the call rather than left behind, and on Windows it
//! never flashes a console window.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// `adb` bound to one device.
#[derive(Debug, Clone)]
pub struct Adb {
    exe: PathBuf,
    serial: String,
}

/// What a finished `adb` call printed.
#[derive(Debug, Clone)]
pub struct AdbOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub success: bool,
}

impl AdbOutput {
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).replace("\r\n", "\n")
    }
}

impl Adb {
    #[must_use]
    pub fn new(exe: PathBuf, serial: impl Into<String>) -> Self {
        Self { exe, serial: serial.into() }
    }

    #[must_use]
    pub fn serial(&self) -> &str {
        &self.serial
    }

    /// `adb -s <serial> <args…>`, within `limit`.
    pub async fn run(&self, args: &[&str], limit: Duration) -> Result<AdbOutput, String> {
        let mut all: Vec<&str> = vec!["-s", &self.serial];
        all.extend_from_slice(args);
        run_adb(&self.exe, &all, limit).await
    }

    /// `adb shell <command>`, its output as text. A non-zero exit is an error
    /// carrying what the command printed.
    pub async fn shell(&self, command: &str, limit: Duration) -> Result<String, String> {
        let out = self.run(&["shell", command], limit).await?;
        if out.success {
            Ok(out.text())
        } else {
            let printed = format!("{}{}", out.text(), out.stderr).trim().to_string();
            Err(if printed.is_empty() {
                format!("`{command}` failed on the phone")
            } else {
                format!("`{command}` failed on the phone: {printed}")
            })
        }
    }

    /// `adb shell <command>`, whatever its exit code: for commands whose
    /// output IS the answer even when they report failure (`am start`, `pm`).
    pub async fn shell_any(&self, command: &str, limit: Duration) -> Result<AdbOutput, String> {
        self.run(&["shell", command], limit).await
    }
}

/// Run `adb` with explicit arguments (no device), within `limit`.
pub async fn run_adb(exe: &Path, args: &[&str], limit: Duration) -> Result<AdbOutput, String> {
    let mut command = tokio::process::Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("could not run adb ({}): {e}", exe.display()))?;
    match tokio::time::timeout(limit, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(AdbOutput {
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            success: output.status.success(),
        }),
        Ok(Err(e)) => Err(format!("adb failed: {e}")),
        // Dropping the future drops the child, and `kill_on_drop` ends it.
        Err(_) => Err(format!(
            "adb did not finish `{}` within {} s",
            args.iter().filter(|a| **a != "-s").copied().collect::<Vec<_>>().join(" "),
            limit.as_secs()
        )),
    }
}

/// Quote one argument for the phone's `sh`, so a path, a package or a URL
/// with spaces or `&` reaches the command whole.
#[must_use]
pub fn sh_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '=' | ',' | '+' | '@'))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_pass_and_anything_else_is_single_quoted() {
        assert_eq!(sh_quote("com.example.app/.MainActivity"), "com.example.app/.MainActivity");
        assert_eq!(sh_quote("https://shop.test/a?b=1&c=2"), "'https://shop.test/a?b=1&c=2'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote(""), "''");
    }

    #[tokio::test]
    async fn a_missing_adb_is_a_sentence_not_a_panic() {
        let err = run_adb(Path::new("Z:/no/adb.exe"), &["devices"], Duration::from_secs(2)).await.unwrap_err();
        assert!(err.contains("could not run adb"), "{err}");
    }
}
