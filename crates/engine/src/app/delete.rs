//! See decision 0021.

use super::{App, Reply, text};
use crate::agents::{Agents, Folders};
use crate::choices::Choices;
use crate::graph;
use crate::marks::Marks;
use agentmind::pictures;
use agentmind::store::{Store, held};
use agentmind::team::from_computer;
use agentmind_messaging as messaging;
use agentmind_sync::Deed;
use std::collections::BTreeMap;
use std::sync::Mutex;

impl App {
    /// The agents keep their transcripts, and the reader leaves these sessions out from now on. The team hears it with
    /// the next exchange. Other devices delete theirs, and all of them have to be there for that.
    pub fn delete(&self, sessions: &[String]) -> Reply<()> {
        let (mut here, mut there) = (Vec::new(), BTreeMap::<_, Vec<_>>::new());
        for session in sessions {
            match self.elsewhere(session)? {
                Some((computer, id)) => there.entry(computer).or_default().push(id),
                None => here.push(session.clone()),
            }
        }
        // First, so that nothing is gone here when another device cannot do it.
        for computer in there.keys() {
            self.does_all(computer)?;
        }
        if !here.is_empty() {
            delete(&self.folders, &self.graph()?.main, &self.agents, (&self.choices, &self.team.marks), &here)?;
            held(&self.known).take_if(|(of, ..)| here.contains(of));
        }
        for (computer, sessions) in there {
            self.act(&computer, Deed::Delete { sessions })?;
        }
        Ok(())
    }
}

/// `sessions` are of this device, with `session:`.
pub(crate) fn delete(
    folders: &Folders,
    store: &Mutex<Store>,
    agents: &Agents,
    (choices, marks): (&Choices, &Marks),
    sessions: &[String],
) -> Reply<()> {
    if sessions.iter().any(|id| from_computer(id).is_some()) {
        return Err("Only the device that a session is on can delete it.".into());
    }
    let live = agents.keeper.live();
    let mut store = held(store);
    let helpers = graph::agents_working(&store.conn, &live).map_err(text)?;
    if sessions.iter().any(|id| helpers.contains_key(id) || live.get(id).is_some_and(|open| open.works())) {
        return Err("It is still working. Stop it first, then delete it.".into());
    }
    let sources = graph::sources(&store.conn).map_err(text)?;
    if sessions.iter().any(|id| sources.get(id).is_some_and(|(agent, _)| agents.may_be_open(*agent, id))) {
        return Err("Its agent does not say yet whether it still works. Try again in a moment.".into());
    }
    let ids: Vec<String> = sessions.iter().map(|id| id.trim_start_matches("session:").into()).collect();
    let mut copies = Vec::new();
    for id in sessions {
        copies.extend(pictures::copies_of(&store.conn, id).map_err(text)?);
    }
    store.delete(&ids).map_err(text)?;
    for id in &ids {
        let waited = messaging::forget(&store, id).map_err(text)?;
        copies.extend(
            waited
                .iter()
                .flat_map(|said| pictures::taken(said).1)
                .filter_map(|path| pictures::copy(&folders.data, &path)),
        );
    }
    drop(store);
    choices.forget(&ids);
    marks.forget(&ids);
    ids.iter().for_each(|id| messaging::delete_ours(&folders.data, id));
    for copy in copies {
        // One that cannot go now goes with the old ones, see `pictures::clean_up`.
        let _ = std::fs::remove_file(copy);
    }
    agents.wake();
    Ok(())
}
