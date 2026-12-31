//! See decision 0021, and issue 91 for Remove in Settings > Import.

use super::{App, Reply, text};
use crate::agents::{Agents, Folders};
use crate::choices::Choices;
use crate::graph::{self, Agent};
use crate::marks::Marks;
use agentmind::pictures;
use agentmind::store::{Store, held};
use agentmind::team::from_computer;
use agentmind_messaging as messaging;
use agentmind_sync::Deed;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What Remove takes of the sessions of an agent on this device, and what stays.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Removal {
    pub goes: usize,
    /// Begun or gone on with in AgentMind.
    pub begun: usize,
    pub works: usize,
}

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
            delete(&self.folders, &self.graph()?.main, &self.agents, (&self.choices, &self.team.marks), &here, None)?;
            held(&self.known).take_if(|(of, ..)| here.contains(of));
        }
        for (computer, sessions) in there {
            self.act(&computer, Deed::Delete { sessions })?;
        }
        Ok(())
    }

    pub fn removal(&self, agent: Agent) -> Reply<Removal> {
        let graph = self.graph()?;
        let (goes, begun, works) = removable(&graph.store(), &self.agents, agent)?;
        Ok(Removal { goes: goes.len(), begun, works })
    }

    /// Takes the sessions of `agent` on this device out of AgentMind, as Delete does, except those begun here and those
    /// that work. It switches the agent off first, or the next look would bring them back, and switching it on does.
    /// Each session goes in one piece, so this can stop between two. Returns those that went, with `session:`.
    pub fn remove_imported(&self, agent: Agent) -> Reply<Vec<String>> {
        self.import_agent(agent, false)?;
        let graph = self.graph()?;
        let (goes, ..) = removable(&graph.store(), &self.agents, agent)?;
        for id in &goes {
            let one = std::slice::from_ref(id);
            delete(&self.folders, &graph.main, &self.agents, (&self.choices, &self.team.marks), one, Some(agent))?;
        }
        held(&self.known).take_if(|(of, ..)| goes.contains(of));
        Ok(goes)
    }
}

/// Those of `agent` that Remove takes, with `session:`, how many were begun here, and how many work.
fn removable(store: &Store, agents: &Agents, agent: Agent) -> Reply<(Vec<String>, usize, usize)> {
    let (ours, busy) = (messaging::begun_here(store).map_err(text)?, busy(&store.conn, agents)?);
    let mut all: Vec<String> = graph::sources(&store.conn)
        .map_err(text)?
        .into_iter()
        .filter(|(_, (of, _))| *of == agent)
        .map(|(id, _)| id)
        .collect();
    all.sort_unstable();
    let (mut goes, mut begun, mut works) = (Vec::new(), 0, 0);
    // A sub-agent has a file too, but no session.
    for id in all.into_iter().filter(|id| store.about(id).is_ok_and(|known| known.is_some())) {
        match () {
            _ if ours.contains(id.trim_start_matches("session:")) => begun += 1,
            _ if busy(&id).is_some() => works += 1,
            _ => goes.push(id),
        }
    }
    Ok((goes, begun, works))
}

/// Why a session cannot go now.
fn busy<'a>(conn: &Connection, agents: &'a Agents) -> Reply<impl Fn(&str) -> Option<&'static str> + 'a> {
    let live = agents.keeper.live();
    let helpers = graph::agents_working(conn, &live).map_err(text)?;
    let sources = graph::sources(conn).map_err(text)?;
    Ok(move |id: &str| {
        if helpers.contains_key(id) || live.get(id).is_some_and(|open| open.works()) {
            Some("It is still working. Stop it first, then delete it.")
        } else if sources.get(id).is_some_and(|(agent, _)| agents.may_be_open(*agent, id)) {
            Some("Its agent does not say yet whether it still works. Try again in a moment.")
        } else {
            None
        }
    })
}

/// `sessions` are of this device, with `session:`. With `until`, the reader leaves them out only until that agent is
/// switched on again for the import; without, for good.
pub(crate) fn delete(
    folders: &Folders,
    store: &Mutex<Store>,
    agents: &Agents,
    (choices, marks): (&Choices, &Marks),
    sessions: &[String],
    until: Option<Agent>,
) -> Reply<()> {
    if sessions.iter().any(|id| from_computer(id).is_some()) {
        return Err("Only the device that a session is on can delete it.".into());
    }
    let mut store = held(store);
    let busy = busy(&store.conn, agents)?;
    if let Some(why) = sessions.iter().find_map(|id| busy(id)) {
        return Err(why.into());
    }
    let ids: Vec<String> = sessions.iter().map(|id| id.trim_start_matches("session:").into()).collect();
    let mut copies = Vec::new();
    for id in sessions {
        copies.extend(pictures::copies_of(&store.conn, id).map_err(text)?);
    }
    match until {
        Some(agent) => ids.iter().try_for_each(|id| store.take_out(id, agent.name())).map_err(text)?,
        None => store.delete(&ids).map_err(text)?,
    }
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
