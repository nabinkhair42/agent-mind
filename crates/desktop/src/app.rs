//! Everything the window can ask for. These calls touch the disk, so never make them on the window's thread.

use crate::agents::{self, Agents};
use crate::graph::{self, Commit, Folder, Graph, Hit, Page, Place, Project};
use std::sync::OnceLock;

pub type Reply<T> = Result<T, String>;

pub struct App {
    graph: OnceLock<Reply<Graph>>,
    agents: Agents,
}

/// What happens to a follow-up for a session.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sending {
    Now,
    /// The agent is busy, so it is delivered when it finishes.
    Later,
    Stopped,
    /// The session runs, but cannot be reached.
    Unreachable,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Followup {
    pub id: i64,
    pub text: String,
    /// Why it was not delivered; none while it waits.
    pub failed: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Detail {
    pub commits: Vec<Commit>,
    pub files: Vec<String>,
    pub sending: Sending,
    pub queue: Vec<Followup>,
}

impl App {
    /// Starts the background work. `changed` is called from its thread whenever the window is out of date.
    pub fn start(changed: impl Fn() + Send + 'static) -> Self {
        Self { graph: OnceLock::new(), agents: Agents::start(changed) }
    }

    /// Opened by the first call rather than at launch, so a locked file cannot freeze the window.
    fn graph(&self) -> Reply<&Graph> {
        let open = || Graph::open(&agents::graph_path().map_err(text)?).map_err(text);
        self.graph.get_or_init(open).as_ref().map_err(String::clone)
    }

    pub fn overview(&self) -> Reply<Vec<Project>> {
        graph::overview(&self.graph()?.store().conn, &self.agents.live()).map_err(text)
    }

    pub fn detail(&self, session: &str) -> Reply<Detail> {
        let store = self.graph()?.store();
        Ok(Detail {
            commits: graph::commits(&store.conn, session).map_err(text)?,
            files: graph::files(&store.conn, session).map_err(text)?,
            sending: self.agents.sending(session),
            queue: self.agents.queue(&store, session).map_err(text)?,
        })
    }

    pub fn messages(&self, session: &str, place: Place) -> Reply<Page> {
        graph::messages(&self.graph()?.store().conn, session, place).map_err(text)
    }

    pub fn search(&self, query: &str) -> Reply<Vec<Hit>> {
        self.graph()?.search(query).map_err(text)
    }

    pub fn folders(&self) -> Reply<Vec<Folder>> {
        graph::folders(&self.graph()?.store().conn).map_err(text)
    }

    pub fn send(&self, session: &str, message: &str) -> Reply<()> {
        self.agents.send(&self.graph()?.store(), session, message).map_err(text)
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
