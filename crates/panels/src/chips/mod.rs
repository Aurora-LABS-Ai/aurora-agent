//! Not tabs: the chips the window places. The checklist, the sub-agent
//! indicator and the project's code index sit in the chat's
//! header, the background runs on the message box.
mod agents;
mod background;
mod beside;
mod checklist;
mod code_index;
mod popup;
mod rail;
mod rail_layout;

pub use agents::{AgentsEvent, SubAgents};
pub use background::{BackgroundRuns, Run, RunStatus, RunsEvent};
pub use checklist::Checklist;
pub use code_index::CodeIndex;
pub use rail::SubagentRail;
