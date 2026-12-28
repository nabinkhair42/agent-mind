//! Tasks without a project, each in a new folder of its own. Only the person at this computer can ask for one.

use crate::app::{App, Reply, text};
use crate::graph::Agent;
use agentmind::alone::HOME;
use agentmind::models::Choice;
use agentmind::secrets::clean;
use agentmind::store::Store;
use agentmind_messaging::{RUNNING, note_made};
use std::io::ErrorKind;
use std::path::PathBuf;

impl App {
    /// Starts a task on this computer that belongs to no project. Its folder is made only now, and goes again when the start
    /// failed and nothing is in it.
    pub fn start_alone(&self, agent: Agent, account: Option<&str>, task: &str, choice: &Choice) -> Reply<String> {
        let account = self.account(agent, account)?;
        let folder = self.new_folder()?;
        // Codex only reads in a folder that nobody trusts yet. This is what it may do in one that somebody does.
        let own = Choice { mode: Some("workspace".into()), ..choice.clone() };
        let choice = if agent == Agent::Codex && choice.mode.is_none() { &own } else { choice };
        let started = note_made(&self.folders.data, &folder)
            .map_err(text)
            .and_then(|()| {
                self.agents.start_in(&self.folders, agent, account.as_ref(), &folder, task, choice).map_err(text)
            })
            .map_err(|why| clean(&why));
        if started.as_ref().is_err_and(|why| !why.contains(RUNNING)) {
            let _ = std::fs::remove_dir(&folder); // Refuses while there is something in it.
        }
        started
    }

    /// `<Documents>/AgentMind/2026-01-31-1`, with the first number that is free.
    fn new_folder(&self) -> Reply<PathBuf> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let today: String = store.conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0)).map_err(text)?;
        let home = &self.folders.documents;
        let make = || {
            if !home.is_absolute() {
                return Err(ErrorKind::NotFound.into());
            }
            std::fs::create_dir_all(home.join(HOME))?;
            let mut count = 1;
            loop {
                let folder = home.join(HOME).join(format!("{today}-{count}"));
                match std::fs::create_dir(&folder) {
                    Err(why) if why.kind() == ErrorKind::AlreadyExists => count += 1,
                    made => return made.map(|()| folder),
                }
            }
        };
        make().map_err(|why: std::io::Error| {
            format!("AgentMind could not make a folder for this task in {}. {why}", home.display())
        })
    }
}
