//! The engine commands the editor uses, typed.

use std::sync::Arc;

use aurora_host::Host;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};

use crate::disk;

#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    File {
        bytes: Vec<u8>,
        readonly: bool,
        stamp: String,
    },
    TooLarge(u64),
    Missing,
}

#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    /// The file on disk is not the one that was read.
    Changed,
    /// The engine's own words.
    Failed(String),
}

/// File work and base64 of a large file: call from a background thread.
pub async fn read(host: &Arc<dyn Host>, path: &str) -> Result<Read, String> {
    let answer = match host.call(disk::READ, json!({ "path": path })).await {
        Ok(answer) => answer,
        Err(error) if error == disk::NOT_FOUND => return Ok(Read::Missing),
        Err(error) => return Err(error),
    };
    if let Some(size) = answer.get("tooLarge").and_then(Value::as_u64) {
        return Ok(Read::TooLarge(size));
    }
    let bad = || "The engine's answer for this file was not understood.".to_string();
    let data = answer.get("data").and_then(Value::as_str).ok_or_else(bad)?;
    Ok(Read::File {
        bytes: STANDARD.decode(data).map_err(|_| bad())?,
        readonly: answer.get("readonly").and_then(Value::as_bool).unwrap_or(false),
        stamp: answer
            .get("stamp")
            .and_then(Value::as_str)
            .ok_or_else(bad)?
            .to_string(),
    })
}

/// Returns the stamp of what was written. `expect` of `None` creates or
/// overwrites whatever is there.
pub async fn write(
    host: &Arc<dyn Host>,
    path: &str,
    bytes: &[u8],
    expect: Option<&str>,
) -> Result<String, WriteError> {
    let args = json!({ "path": path, "data": STANDARD.encode(bytes), "expect": expect });
    match host.call(disk::WRITE, args).await {
        Ok(answer) => Ok(answer
            .get("stamp")
            .and_then(Value::as_str)
            .map_or_else(|| disk::stamp(bytes), str::to_string)),
        Err(error) if error == disk::CHANGED => Err(WriteError::Changed),
        Err(error) => Err(WriteError::Failed(error)),
    }
}
