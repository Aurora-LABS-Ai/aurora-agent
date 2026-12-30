//! What only this program can answer about itself and this PC: the `aurora`
//! command, Explorer's menu, what another agent's configuration should run, and
//! whether this window takes outside work.

use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::{json, Value};

use super::os_integration::{Installed, Place};

/// Says which window takes outside work; given by `outside.rs` once it runs.
static OUTSIDE: OnceLock<fn() -> &'static str> = OnceLock::new();

// The test that includes this folder by path has no watcher to give it.
#[cfg_attr(test, allow(dead_code))]
pub fn outside_status_from(note: fn() -> &'static str) {
    // Set once per program; a second time would say the same.
    let _ = OUTSIDE.set(note);
}

/// Commands answered here and nowhere else.
pub const ANSWERED: &[&str] = &[
    "aurora_mcp_client_config",
    "native_command_install",
    "native_command_remove",
    "native_command_status",
    "native_menu_install",
    "native_menu_remove",
    "native_menu_status",
    "native_outside_status",
];

const NO_CONSOLE: &str = "The console program aurora.exe is not beside this window, so there is nothing \
                          that would answer the “aurora” command.";

fn window_program() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("Could not find Aurora's own program: {e}"))
}

/// The console `aurora` beside this window: the program that answers the
/// `aurora` command, MCP included.
pub fn console_program() -> Result<PathBuf, String> {
    let console = window_program()?.with_file_name("aurora.exe");
    if console.is_file() {
        Ok(console)
    } else {
        Err(NO_CONSOLE.to_string())
    }
}

fn answer(installed: Installed, place: &Place) -> Value {
    json!({ "state": installed.state, "program": installed.program, "folder": place.bin })
}

fn command(change: Option<bool>) -> Result<Value, String> {
    let place = Place::here()?;
    let ours = console_program()?;
    match change {
        Some(true) => place.install_command(&ours)?,
        Some(false) => place.remove_command(&ours)?,
        None => {}
    }
    Ok(answer(place.command(&ours)?, &place))
}

fn menu(change: Option<bool>) -> Result<Value, String> {
    let place = Place::here()?;
    let ours = window_program()?;
    match change {
        Some(true) => place.install_menu(&ours)?,
        Some(false) => place.remove_menu(&ours)?,
        None => {}
    }
    Ok(answer(place.menu(&ours)?, &place))
}

fn client_config() -> Result<Value, String> {
    let console = console_program()?.to_string_lossy().into_owned();
    let snippet = serde_json::to_string_pretty(&json!({
        "mcpServers": { "aurora": { "command": console, "args": ["mcp"] } }
    }))
    .map_err(|e| e.to_string())?;
    Ok(json!({ "command": console, "args": ["mcp"], "snippet": snippet }))
}

fn now(name: &str) -> Result<Value, String> {
    match name {
        "aurora_mcp_client_config" => client_config(),
        "native_command_status" => command(None),
        "native_command_install" => command(Some(true)),
        "native_command_remove" => command(Some(false)),
        "native_menu_status" => menu(None),
        "native_menu_install" => menu(Some(true)),
        "native_menu_remove" => menu(Some(false)),
        "native_outside_status" => Ok(json!({ "note": OUTSIDE.get().map_or("", |note| note()) })),
        _ => Err(format!("`{name}` is not something this window does.")),
    }
}

/// On a thread of its own: telling Windows about a change can take a moment.
pub async fn run(name: &str) -> Result<Value, String> {
    let name = name.to_string();
    let (answer, answered) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("aurora-system".into())
        .spawn(move || {
            // The page that asked may be gone.
            let _ = answer.send_blocking(now(&name));
        })
        .map_err(|error| format!("Windows could not be asked: {error}"))?;
    answered
        .recv()
        .await
        .map_err(|_| "The question stopped before it was answered.".to_string())?
}
