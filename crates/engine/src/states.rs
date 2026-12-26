//! What the commands of agents, which are programs of their own, get to know from the engine: the graph has a note of it.

use crate::agents::{Agents, Res};
use crate::graph::{self, Session};
use agentmind::secrets::clean;
use agentmind::store::{States, Store};
use agentmind_sync::{LiveSession, Near};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// What every session of the team does now. Once a minute also when nothing changed, because a note counts only while the
/// engine runs.
pub(crate) fn note_states(store: &Store, agents: &Agents, near: &[Near], noted: &mut Option<(States, Instant)>) -> Res<()> {
    let state = |open: &LiveSession| match open.busy {
        _ if open.needs_you.is_some() => "Needs you",
        Some(true) => "Working",
        Some(false) => "Ready",
        None => "Open",
    };
    let mut now = States { silent: agents.silent().into_keys().map(String::from).collect(), ..States::default() };
    let note = |now: &mut States, id: String, open: &LiveSession| {
        now.waits.extend(open.needs_you.as_deref().map(|why| (id.clone(), clean(why))));
        now.blocked.extend(graph::refusal(open).map(|why| (id.clone(), clean(&why))));
        now.open.insert(id, state(open).into());
    };
    agents.live().iter().for_each(|(id, open)| note(&mut now, id.clone(), open));
    for (n, (computer, _)) in store.computers()? {
        match near.iter().find(|near| near.peer.id == computer && near.link.online()) {
            Some(near) => near.live.sessions.iter().for_each(|open| note(&mut now, format!("session:@{n}/{}", open.session), open)),
            None => drop(now.silent.insert(format!("@{n}"))),
        }
    }
    if noted.as_ref().is_none_or(|(before, at)| *before != now || at.elapsed() > Duration::from_secs(60)) {
        store.note_states(&now)?;
        *noted = Some((now, Instant::now()));
    }
    Ok(())
}

/// Why finished sessions cannot go on, as the board shows it.
pub(crate) fn note_blocked(store: &Store, sessions: &[Session]) -> rusqlite::Result<()> {
    let mut all: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (session, why) in sessions.iter().filter_map(|session| Some((session, session.blocked.as_deref()?))) {
        all.entry(clean(why)).or_default().push(&session.id);
    }
    store.note_blocked(&all)
}
