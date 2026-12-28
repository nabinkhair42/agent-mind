//! Everything AgentMind does on one computer, with or without a window.

mod agents;
mod alone;
pub mod app;
mod awake;
mod choices;
mod error;
pub mod files;
pub mod graph;
pub mod import;
pub mod keeper;
pub mod live;
pub mod start;
mod states;
mod team;
pub mod worktrees;

pub use agentmind::alone::PROJECT as NO_PROJECT;
pub use agentmind::models;
pub use agentmind::store::BODY;
pub use agentmind::{attached, folder, pictures};
pub use agentmind_messaging::github;
pub use agentmind_sync::Network;
pub use agents::Folders;
pub use error::{Error, Res};
