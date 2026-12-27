//! Everything AgentMind does on one computer, with or without a window.

mod agents;
pub mod app;
mod awake;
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

pub use agentmind::models;
pub use agentmind::store::BODY;
pub use agentmind::{attached, pictures};
pub use agentmind_messaging::github;
pub use agentmind_sync::Network;
pub use agents::Folders;
pub use error::{Error, Res};
