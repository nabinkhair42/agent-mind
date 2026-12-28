//! The commands that an agent has in the background, for a session of this computer.

use super::{App, Reply, text};
use crate::graph::Agent;
use agentmind::steps::{self, file};
use agentmind::store::held;
use agentmind_messaging as messaging;

pub use agentmind::background::{State as TaskState, Task as BackgroundTask};

impl App {
    /// The latest first. Its transcript is read from where the last look ended. The first look at a long one takes a second.
    pub fn background(&self, session: &str) -> Reply<Vec<BackgroundTask>> {
        let path = steps::transcript(&self.graph()?.store().conn, session).map_err(text)?.0;
        let Some((agent, path)) = path.and_then(|path| Some((Agent::of_source(&path), file(&path)?))) else {
            return Ok(Vec::new());
        };
        let since = self.agents.keeper.open(session).map(|open| open.started_at.unwrap_or_default());
        let mut all = held(&self.background).read(agent, &path, since).map_err(text)?;
        let ended = messaging::tasks_ended(&self.folders.data, session.trim_start_matches("session:"));
        for task in all.iter_mut().filter(|task| task.state == TaskState::Runs && ended.contains(&task.id)) {
            task.state = TaskState::Stopped;
        }
        Ok(all)
    }

    /// Ends one of them. Can take ten seconds.
    pub fn end_background(&self, session: &str, task: &str) -> Reply<()> {
        messaging::end_task(&self.folders.data, session.trim_start_matches("session:"), task).map_err(text)?;
        self.agents.wake();
        Ok(())
    }
}
