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
use std::collections::{BTreeMap, HashSet};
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
            delete(&self.folders, &self.graph()?.main, &self.agents, (&self.choices, &self.team.marks), &here)?;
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
    /// that work, also one that begins to work meanwhile. It switches the agent off first, or the next look would bring
    /// them back, and switching it on does. Returns those that went, with `session:`, also when it failed after them.
    pub fn remove_imported(&self, agent: Agent) -> (Vec<String>, Reply<()>) {
        let mut went = Vec::new();
        let done = (|| {
            self.import_agent(agent, false)?;
            let graph = self.graph()?;
            let (goes, ..) = removable(&graph.store(), &self.agents, agent)?;
            // The store is let go between them, so that others can write.
            for group in goes.chunks(GROUP) {
                let marks = (&*self.choices, &*self.team.marks);
                let (these, done) = take_out(&self.folders, &graph.main, &self.agents, marks, group, Some(agent));
                went.extend(these);
                done?;
            }
            Ok(())
        })();
        held(&self.known).take_if(|(of, ..)| went.contains(of));
        (went, done)
    }
}

/// Sessions that Remove takes out in one transaction.
const GROUP: usize = 50;

/// Those of `agent` that Remove takes, with `session:`, how many were begun here, and how many work.
fn removable(store: &Store, agents: &Agents, agent: Agent) -> Reply<(Vec<String>, usize, usize)> {
    let (ours, busy) = (messaging::begun_here(store).map_err(text)?, busy(&store.conn, agents)?);
    // A sub-agent has a file too, but no session.
    let sessions: HashSet<String> = store
        .conn
        .prepare("SELECT id FROM node WHERE kind = 'session'")
        .and_then(|mut stmt| stmt.query_map([], |r| r.get(0))?.collect())
        .map_err(text)?;
    let mut all: Vec<String> = graph::sources(&store.conn)
        .map_err(text)?
        .into_iter()
        .filter(|(id, (of, _))| *of == agent && sessions.contains(id))
        .map(|(id, _)| id)
        .collect();
    all.sort_unstable();
    let (mut goes, mut begun, mut works) = (Vec::new(), 0, 0);
    for id in all {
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

/// `sessions` are of this device, with `session:`.
pub(crate) fn delete(
    folders: &Folders,
    store: &Mutex<Store>,
    agents: &Agents,
    marks: (&Choices, &Marks),
    sessions: &[String],
) -> Reply<()> {
    take_out(folders, store, agents, marks, sessions, None).1
}

/// Without `until`, for good, and nothing goes when one of them works. With it, only until that agent is switched on again
/// for the import, and one that works stays. Returns those that went, and after that what failed.
pub(super) fn take_out(
    folders: &Folders,
    store: &Mutex<Store>,
    agents: &Agents,
    (choices, marks): (&Choices, &Marks),
    sessions: &[String],
    until: Option<Agent>,
) -> (Vec<String>, Reply<()>) {
    if sessions.iter().any(|id| from_computer(id).is_some()) {
        return (Vec::new(), Err("Only the device that a session is on can delete it.".into()));
    }
    let mut store = held(store);
    let taken = (|| {
        let busy = busy(&store.conn, agents)?;
        let went: Vec<String> = match until {
            None => match sessions.iter().find_map(|id| busy(id)) {
                Some(why) => return Err(why.into()),
                None => sessions.to_vec(),
            },
            Some(_) => sessions.iter().filter(|id| busy(id).is_none()).cloned().collect(),
        };
        let mut copies = Vec::new();
        for id in &went {
            copies.extend(pictures::copies_of(&store.conn, id).map_err(text)?);
        }
        let ids: Vec<String> = went.iter().map(|id| id.trim_start_matches("session:").into()).collect();
        match until {
            Some(agent) => store.take_out(&ids, agent.name()),
            None => store.delete(&ids),
        }
        .map_err(text)?;
        Ok((went, ids, copies))
    })();
    let (went, ids, mut copies) = match taken {
        Ok(taken) => taken,
        Err(why) => return (Vec::new(), Err(why)),
    };
    // They are gone from the graph now, so what follows must not lose them.
    let mut done = Ok(());
    for id in &ids {
        match messaging::forget(&store, id) {
            Ok(waited) => copies.extend(
                waited
                    .iter()
                    .flat_map(|said| pictures::taken(said).1)
                    .filter_map(|path| pictures::copy(&folders.data, &path)),
            ),
            Err(e) => done = Err(text(e)),
        }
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
    (went, done)
}
