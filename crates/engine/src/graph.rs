//! What the window shows, read from the graph.

mod chats;
mod messages;
mod search;
mod sessions;
mod sub_agents;
mod work;

pub use agentmind::live::{Answer, AskedQuestion, Choice, Doing, Permission, Said};
pub use agentmind::steps::{Kind, Step};
use agentmind::store::{Store, held};
pub use agentmind::turns::Rights;
pub use agentmind::worktree::Worktree;
pub use agentmind_messaging::Agent;
pub(crate) use messages::PAGE;
pub(crate) use messages::chain;
pub use messages::{
    Ended, Message, Page, Place, Question, Thought, before, messages, node_id, owner, questions, today,
};
use rusqlite::{InterruptHandle, Result};
pub use search::{Found, Hit};
pub use sessions::{
    Folder, Latest, LiveMap, Paused, Removed, Session, Speaks, State, folder, folders, projects, refusal, sources,
    worktrees,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
pub(crate) use sub_agents::{SILENT, agent_state};
pub use sub_agents::{SubAgent, SubAgentState, agents_working, sub_agents};
pub use work::{Commit, changed, commits, files};

/// What was read of a session, and the time of its last activity then.
struct Known {
    at: String,
    latest: Latest,
    /// The session that its first message goes on with, and since when. That one may not be read yet.
    before: Option<(String, String)>,
}

/// Four connections, so that neither a slow search, nor a list that looks at the folders of all sessions, nor the sums of 90
/// days hold up opening a session.
pub struct Graph {
    pub main: Mutex<Store>,
    finder: Mutex<Store>,
    list: Mutex<Store>,
    adder: Mutex<Store>,
    stop_search: InterruptHandle,
    latest_search: Mutex<u64>,
    /// Kept, because reading it means sorting the session.
    latest: Mutex<HashMap<String, Known>>,
    /// The earlier sessions of every chat, and the one that stands for it, see `chats`.
    chats: Mutex<HashMap<String, String>>,
}

impl Graph {
    pub fn open(path: &Path) -> Result<Self> {
        let (main, finder, list, adder) =
            (Store::open(path)?, Store::open(path)?, Store::open(path)?, Store::open(path)?);
        Ok(Self {
            main: Mutex::new(main),
            stop_search: finder.conn.get_interrupt_handle(),
            finder: Mutex::new(finder),
            list: Mutex::new(list),
            adder: Mutex::new(adder),
            latest_search: Mutex::default(),
            latest: Mutex::default(),
            chats: Mutex::default(),
        })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        held(&self.main)
    }

    pub(crate) fn adder(&self) -> MutexGuard<'_, Store> {
        held(&self.adder)
    }

    /// For what looks at the disk while it reads the graph.
    pub(crate) fn list(&self) -> MutexGuard<'_, Store> {
        held(&self.list)
    }
}

#[cfg(test)]
mod tests;
