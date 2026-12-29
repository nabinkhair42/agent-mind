use super::{App, Reply, text};
use crate::agents::{Agents, Folders, bare};
use agentmind::background::Tasks;
use agentmind::steps::{self, file};
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_sync::Behind;
use std::path::PathBuf;
use std::sync::Mutex;

pub use agentmind::background::{State as TaskState, Task as BackgroundTask};

impl App {
    /// The latest first, each with its output when its id is in `open`. The first look at a long transcript takes a second.
    pub fn background(&self, session: &str, open: &[String]) -> Reply<Behind> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.shows(&computer)?;
                self.team.ask(&computer, async |team| team.background(&computer, &there, open).await)
            }
            None => behind(&self.graph()?.main, &self.agents, &self.folders, &self.background, session, open),
        }
    }

    /// Can take ten seconds.
    pub fn end_background(&self, session: &str, task: &str) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.shows(&computer)?;
                self.team.ask(&computer, async |team| team.end_background(&computer, &there, task).await)
            }
            None => end_behind(&self.graph()?.main, &self.agents, &self.folders, session, task),
        }
    }
}

/// `known` is what the last look read.
pub(crate) fn behind(
    store: &Mutex<Store>,
    agents: &Agents,
    folders: &Folders,
    known: &Mutex<Tasks>,
    session: &str,
    open: &[String],
) -> Reply<Behind> {
    let Some(path) = transcript(store, session)? else { return Ok(Vec::new()) };
    let since = agents.keeper.open(session).map(|open| open.started_at.unwrap_or_default());
    let all = messaging::behind(&folders.homes(), known, bare(session), &path, since, open).map_err(text)?;
    let with_output = |task: BackgroundTask| {
        let output = open.contains(&task.id).then(|| task.output());
        (task, output)
    };
    Ok(all.into_iter().map(with_output).collect())
}

fn transcript(store: &Mutex<Store>, session: &str) -> Reply<Option<PathBuf>> {
    let path = steps::transcript(&held(store).conn, session).map_err(text)?.0;
    Ok(path.map(|path| file(&path).unwrap_or(path.into())))
}

pub(crate) fn end_behind(
    store: &Mutex<Store>,
    agents: &Agents,
    folders: &Folders,
    session: &str,
    task: &str,
) -> Reply<()> {
    let path = transcript(store, session)?.ok_or("This session is not on this device any more.")?;
    messaging::end_behind(&folders.homes(), bare(session), &path, task).map_err(text)?;
    agents.wake();
    Ok(())
}
