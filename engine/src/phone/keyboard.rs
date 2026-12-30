//! Typing text that `adb input text` cannot: anything outside printable ASCII
//! (Bangla, Chinese, emoji).
//!
//! Measured on the developer's Pixel9_API36 (emulator 36.3, a Flutter search
//! box, 2026-11-24): `adb input text` lands; the control channel's own text
//! and per-key events do NOT (the cursor blinks, the box stays empty); the
//! paste KEY after setting the clipboard does not either. Two ways do work
//! for other scripts:
//!
//! 1. **ADBKeyBoard** (github.com/senzhk/ADBKeyBoard, GPL-2.0): a keyboard
//!    app that types whatever a broadcast hands it, into any field. Aurora
//!    downloads its release once, installs it on the phone the first time it
//!    is needed, switches the phone to it for the one call, and switches back
//!    to the keyboard that was in use.
//! 2. **Paste by hand**: the text on the clipboard, a long press on the
//!    focused field, then its "Paste" button. Needs no install, but only
//!    works where the field offers Paste, and replaces the clipboard. The
//!    fallback when (1) cannot be installed.

use std::path::PathBuf;
use std::time::Duration;

use super::adb::Adb;

/// The keyboard's package and input method id.
const PACKAGE: &str = "com.android.adbkeyboard";
const IME_ID: &str = "com.android.adbkeyboard/.AdbIME";

/// The release with the Android 16 fix (README, "v2.5-dev").
const APK_URL: &str = "https://github.com/senzhk/ADBKeyBoard/releases/download/v2.5-dev/keyboardservice-debug.apk";
const APK_FILE: &str = "ADBKeyBoard-v2.5-dev.apk";

/// Where the downloaded APK is kept, so it is fetched once per machine.
fn cached_apk() -> PathBuf {
    crate::paths::cache_dir().join("phone").join(APK_FILE)
}

/// Is this a plausible APK (a zip archive of some size)?
fn looks_like_apk(bytes: &[u8]) -> bool {
    bytes.len() > 10_000 && bytes.starts_with(b"PK")
}

/// The APK on disk, downloading it the first time.
async fn apk() -> Result<PathBuf, String> {
    let path = cached_apk();
    if std::fs::read(&path).is_ok_and(|bytes| looks_like_apk(&bytes)) {
        return Ok(path);
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(APK_URL)
        .send()
        .await
        .map_err(|e| format!("could not download ADBKeyBoard ({APK_URL}): {e}"))?;
    if !response.status().is_success() {
        return Err(format!("could not download ADBKeyBoard: {} answered {}", APK_URL, response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| format!("the ADBKeyBoard download broke off: {e}"))?;
    if !looks_like_apk(&bytes) {
        return Err(format!("{APK_URL} did not return an APK ({} bytes)", bytes.len()));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, &bytes).map_err(|e| format!("could not save {}: {e}", path.display()))?;
    crate::logging::log_info("phone", &format!("downloaded ADBKeyBoard to {}", path.display()));
    Ok(path)
}

/// Install ADBKeyBoard on this phone if it is not there yet.
async fn ensure_installed(adb: &Adb) -> Result<(), String> {
    let listed = adb.shell(&format!("pm list packages {PACKAGE}"), Duration::from_secs(15)).await?;
    if listed.lines().any(|l| l.trim() == format!("package:{PACKAGE}")) {
        return Ok(());
    }
    let apk = apk().await?;
    let shown = apk.to_string_lossy().to_string();
    let out = adb.run(&["install", "-r", "-t", &shown], Duration::from_secs(120)).await?;
    let printed = format!("{}{}", out.text(), out.stderr);
    if out.success && printed.contains("Success") {
        crate::logging::log_info("phone", &format!("installed ADBKeyBoard on {}", adb.serial()));
        Ok(())
    } else {
        Err(format!("ADBKeyBoard did not install: {}", printed.trim()))
    }
}

/// Type `text` into the focused field through ADBKeyBoard: switch to it,
/// send the text (base64, so any script survives the shell), switch back to
/// the keyboard that was in use.
pub async fn type_with_adb_keyboard(adb: &Adb, text: &str) -> Result<(), String> {
    use base64::Engine;
    ensure_installed(adb).await?;
    let short = Duration::from_secs(15);
    let previous = adb
        .shell("settings get secure default_input_method", short)
        .await
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    adb.shell(&format!("ime enable {IME_ID} >/dev/null; ime set {IME_ID}"), short).await?;
    // The field rebinds to the new keyboard, and text sent before that is
    // lost: measured live, 0.4 s after `ime set` the text vanished, 1.5 s
    // after it landed. Wait until the system names ADBKeyBoard as the
    // keyboard, then give the field a moment to attach to it.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        let current = adb.shell("settings get secure default_input_method", short).await.unwrap_or_default();
        if current.trim() == IME_ID {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    tokio::time::sleep(Duration::from_millis(900)).await;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    // Addressed to the keyboard's package: newer Android drops more and more
    // unaddressed broadcasts.
    let sent = adb
        .shell(&format!("am broadcast -a ADB_INPUT_B64 -p {PACKAGE} --es msg {encoded}"), short)
        .await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    // Always give the phone its own keyboard back, whatever happened above.
    let restore = if previous.is_empty() || previous == "null" || previous == IME_ID {
        "ime reset".to_string()
    } else {
        format!("ime set {previous}")
    };
    let restored = adb.shell(&restore, short).await;
    sent?;
    restored.map(|_| ()).map_err(|e| format!("the text was typed, but the phone's own keyboard was not switched back ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_zip_of_some_size_counts_as_the_apk() {
        assert!(!looks_like_apk(b"<html>Not Found</html>"));
        assert!(!looks_like_apk(b"PK\x03\x04"));
        let mut apk = b"PK\x03\x04".to_vec();
        apk.resize(20_000, 0);
        assert!(looks_like_apk(&apk));
    }
}
