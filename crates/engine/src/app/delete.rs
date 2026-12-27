//! Deleting a chat on this computer, see decision 0021.

use super::{App, Reply, text};
use crate::graph;
use agentmind::pictures;
use agentmind::store::held;
use agentmind::team::from_computer;
use agentmind_messaging as messaging;

impl App {
    /// Takes the sessions of a chat out of AgentMind: the graph, the queue, our copies of their pictures and the transcripts that
    /// AgentMind wrote itself. The agents keep theirs, and the reader leaves these sessions out from now on. Teammates hear it with the next exchange.
    pub fn delete(&self, sessions: &[String]) -> Reply<()> {
        if sessions.iter().any(|id| from_computer(id).is_some()) {
            return Err("Only the device that a session is on can delete it.".into());
        }
        let live = self.agents.live();
        let mut store = self.graph()?.store();
        let helpers = graph::agents_working(&store.conn, &live).map_err(text)?;
        if sessions.iter().any(|id| {
            helpers.contains_key(id)
                || live.get(id).is_some_and(|open| open.busy == Some(true) || open.needs_you.is_some())
        }) {
            return Err("It still works. Stop it first, then delete it.".into());
        }
        let sources = graph::sources(&store.conn).map_err(text)?;
        if sessions.iter().any(|id| sources.get(id).is_some_and(|(agent, _)| self.agents.may_be_open(*agent, id))) {
            return Err("Its agent does not say yet whether it still works. Try again in a moment.".into());
        }
        let ids: Vec<String> = sessions.iter().map(|id| id.trim_start_matches("session:").into()).collect();
        let mut copies = Vec::new();
        for id in sessions {
            copies.extend(pictures::copies_of(&store.conn, id).map_err(text)?);
        }
        store.delete(&ids).map_err(text)?;
        held(&self.known).take_if(|(of, ..)| sessions.contains(of));
        for id in &ids {
            let waited = messaging::forget(&store, id).map_err(text)?;
            copies.extend(
                waited
                    .iter()
                    .flat_map(|said| pictures::taken(said).1)
                    .filter_map(|path| pictures::copy(&self.folders.data, &path)),
            );
        }
        drop(store);
        ids.iter().for_each(|id| messaging::delete_ours(&self.folders.data, id));
        for copy in copies {
            // One that cannot go now goes with the old ones, see `pictures::clean_up`.
            let _ = std::fs::remove_file(copy);
        }
        self.agents.wake();
        Ok(())
    }
}
