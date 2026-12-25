//! What the window shows, read from the graph.

mod messages;
mod search;
mod sessions;
mod sub_agents;
mod work;

pub use agentmind::live::Doing;
pub use agentmind::steps::{Kind, Step};
use agentmind::store::{Store, held};
pub use agentmind::turns::Rights;
pub use agentmind::worktree::Worktree;
pub use agentmind_messaging::Agent;
pub(crate) use messages::PAGE;
pub use messages::{Ended, Message, Page, Place, Question, Thought, messages, node_id, owner, questions, today};
use rusqlite::{InterruptHandle, Result};
pub use search::{Found, Hit};
pub use sessions::{Folder, Latest, LiveMap, Paused, Session, State, folder, folders, projects, refusal, sources};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::{Mutex, MutexGuard};
pub use sub_agents::{SubAgent, SubAgentState, agents_working, sub_agents};
pub(crate) use sub_agents::{SILENT, agent_state};
pub use work::{Commit, changed, commits, files};

/// Three connections, so that neither a slow search nor a list that looks at the folders of all sessions holds up opening
/// a session.
pub struct Graph {
    pub main: Mutex<Store>,
    finder: Mutex<Store>,
    list: Mutex<Store>,
    stop_search: InterruptHandle,
    latest_search: AtomicU64,
    /// What was read of each session, with the time of its last activity then, because reading it means sorting it.
    latest: Mutex<HashMap<String, (String, Latest)>>,
}

impl Graph {
    pub fn open(path: &Path) -> Result<Self> {
        let (main, finder, list) = (Store::open(path)?, Store::open(path)?, Store::open(path)?);
        Ok(Self {
            main: Mutex::new(main),
            stop_search: finder.conn.get_interrupt_handle(),
            finder: Mutex::new(finder),
            list: Mutex::new(list),
            latest_search: AtomicU64::new(0),
            latest: Mutex::default(),
        })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        held(&self.main)
    }

    /// For what looks at the disk while it reads the graph.
    pub(crate) fn list(&self) -> MutexGuard<'_, Store> {
        held(&self.list)
    }
}

#[cfg(test)]
mod tests;
