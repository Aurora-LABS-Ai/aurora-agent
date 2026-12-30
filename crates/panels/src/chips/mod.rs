//! Not tabs: the chips the window places. The checklist and the sub-agent
//! indicator sit in the chat's
//! header, the background runs on the message box.
mod agents;
mod background;
mod beside;
mod checklist;
mod popup;
mod rail;
mod rail_layout;

pub use agents::{AgentsEvent, SubAgents};
pub use background::{BackgroundRuns, Run, RunStatus, RunsEvent};
pub use checklist::Checklist;
pub use rail::SubagentRail;
