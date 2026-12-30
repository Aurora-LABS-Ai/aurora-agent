//! Settings → Agent → Claude Code, answered here: the engine has no command for
//! it, only the functions (`claude plugin …`). They run on a thread of their
//! own, since each one waits for Claude Code's program. Install and update give
//! the mod the console `aurora` beside this window to run: the window itself
//! does not answer that command.

use aurora_lib::native;
use serde_json::Value;

pub async fn run(command: &str, args: &Value) -> Result<Value, String> {
    let (command, enabled) = (command.to_string(), args["enabled"].as_bool());
    let (answer, answered) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("claude-link".into())
        .spawn(move || {
            let done = tokio::runtime::Builder::new_current_thread()
                .build()
                .map_err(|error| format!("Claude Code could not be asked: {error}"))
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let status = match (command.as_str(), enabled) {
                            ("claude_link_status", _) => native::claude_link_status().await,
                            ("claude_link_install", _) => {
                                native::claude_link_install_for(super::system::console_program()?).await
                            }
                            ("claude_link_set_enabled", Some(on)) => {
                                native::claude_link_set_enabled(on).await
                            }
                            ("claude_link_uninstall", _) => native::claude_link_uninstall().await,
                            _ => Err(format!("`{command}` is not something this window does.")),
                        }?;
                        serde_json::to_value(status).map_err(|error| error.to_string())
                    })
                });
            // The page that asked may be gone.
            let _ = answer.send_blocking(done);
        })
        .map_err(|error| format!("Claude Code could not be asked: {error}"))?;
    answered
        .recv()
        .await
        .map_err(|_| "The question to Claude Code stopped before it answered.".to_string())?
}
