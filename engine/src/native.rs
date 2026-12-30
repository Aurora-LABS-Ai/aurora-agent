//! What the native window (`crates`) needs from the engine.
//!
//! Re-exports only. The terminal app does that job from inside this crate;
//! the native window is its own crate, so it can reach only what is public.
//! Named one by one: add an item here when the window needs it.

pub use crate::agent_runtime::host::{
    start_engine, AgentRegistry, Engine, EngineHost, EngineTurn, HostEmitter, NATIVE_WINDOW_CLIENT,
};
pub use crate::agent_runtime::turn_build::context::compose_message_context;
pub use crate::agent_runtime::turn_build::context_with_required_skills;
pub use crate::agent_runtime::turn_build::inputs::TurnFacts;
pub use crate::agent_runtime::turn_build::project_rules::load_project_rules;
pub use crate::agent_runtime::turn_build::skills::load_all_skills;
pub use crate::agent_runtime::title::strip_aurora_image_blocks;
pub use crate::api::aurora_image::{encode_for_vision, find_marker};
pub use crate::db::{Database, DatabaseAccess, Message, ThreadState, ToolCall};
pub use crate::host_commands::agent::engine_turn;
pub use crate::host_commands::{dispatch, CommandContext, CommandError};
pub use crate::host_commands::threads::{thread_list_summaries, thread_load, ThreadSummary};
pub use crate::host_events::{observe, EventSink, Events};
pub use crate::logging::{init as init_logging, log_info, log_warn};
pub use crate::mcp::manager::MCP_MANAGER;
/// What `canvas_screenshot` draws a canvas with, out of sight: the window
/// implements it and says so once.
pub use crate::services::canvas_picture::{
    set_camera as set_canvas_camera, CanvasCamera, CanvasCapture, MAX_HEIGHT as CANVAS_MAX_HEIGHT,
};
/// The browser the agent's `browser_*` tools drive: the window implements it
/// and hands it to [`EngineHost`] as `browser`.
pub use crate::services::browser_pages::{
    caller as browser_caller, each_caller_has_its_own_page,
    BrowserPages, BrowserResult, DeviceSpec, BROWSER_INIT_SCRIPT,
};
/// The person typed an address on the page recorded under `page`: the size the
/// agent gave it is over (`clear_emulation`, said for that page, as outside a
/// tool call there is no caller to read it from).
pub fn forget_browser_size(page: &str) {
    crate::services::browser_pages::CALLER
        .sync_scope(page.to_owned(), crate::tools::browser::state::clear_emulation);
}
/// Enough to run the engine's tools directly against that browser.
pub use crate::agent_runtime::api_client::ToolSchema;
pub use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor, ToolRegistry};
/// The Phone tab's live picture (`phone_panel_watch` for a window with no IPC).
pub use crate::phone::stream::{watch_frames as phone_watch, PhoneWatch};
/// `/compact` and `/suggest` from the composer.
pub use crate::agent_runtime::host::{engine_compact, engine_suggest, engine_suggest_with};
/// Reasoning, thinking and Fast for one turn (`EngineTurn.values`).
pub use crate::agent_runtime::turn_build::provider::values::TurnValues;
/// Voice. Dictation on stop, dictation as you speak (its words arrive on the
/// `speech_stream_*` events given to `speech_arm`), and reading aloud
/// (`read_aloud_speak`: 16-bit mono samples at 24 kHz).
pub use crate::read_aloud::{
    release as read_aloud_release, speak as read_aloud_speak, validate as read_aloud_validate,
    ReadAloudConfig, ReadAloudValidation,
};
pub use crate::speech::{
    transcribe_pcm as speech_transcribe, validate_runtime as speech_validate,
    SpeechRuntimeRequest, SpeechTranscribeRequest, SpeechTranscriptionResult,
    SpeechValidationResult,
};
pub use crate::speech_stream::{
    arm as speech_arm, cancel as speech_cancel, shutdown_all as speech_shutdown,
    stop as speech_stop, validate as speech_stream_validate, write_pcm as speech_write,
    StreamConfig, StreamValidation,
};
/// Retry and editing a sent message (`ChatStamp`: the chat as it was shown).
pub use crate::agent_runtime::host::{engine_chat_stamp, engine_recover_resend, engine_resend};
pub use crate::agent_runtime::resend::ChatStamp;
/// The settings of a saved `provider:model`, for a chat's title and the
/// prompt rewriter.
pub use crate::agent_runtime::host::saved_model_config;
/// "Copy chat as Markdown": the text of a chat's visible messages.
pub use crate::host_commands::threads::thread_markdown;
/// Typing help: the engine the composer asks, and what loads it.
pub use crate::typing_assist::{
    ensure_loaded as load_typing_assist, Engine as TypingEngine, Ghost, GhostKind, TypingAssistState,
};
/// The live picture of a phone's screen.
pub use crate::phone::panel::{watch as watch_phone, Frame as PhoneFrame};
/// Settings → Agent → Claude Code: what is there, install, on / off, remove.
/// The mod runs a program that answers the `aurora` command, so install takes
/// that program's path (the console `aurora` beside the native window).
#[cfg(not(feature = "desktop"))]
pub use crate::claude_code_link::{
    claude_link_install_for, claude_link_set_enabled, claude_link_status, claude_link_uninstall,
    ClaudeLinkStatus,
};
/// Work sent from outside (`aurora agent`, MCP, Claude Code), run by a window
/// that is not the desktop app's.
pub use crate::cli_delegate::{
    bridge::BridgeState,
    inbox::Inbox,
    mirror::close_unstarted,
    outside::{Outside, Shown, TaskWindow, Turns},
    presence,
    task::{ResultKind, TaskMode, TaskRequest},
};
