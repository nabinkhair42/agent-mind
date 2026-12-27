//! A chat that went on with another agent. Each part stays a session of its own agent, and the newest one stands for all of them
//! in every list. This is the only place that decides it.

use super::{Graph, Session, Speaks, State};
use agentmind::store::{began_before, held};
use rusqlite::{Connection, Result};
use std::collections::HashMap;
use std::sync::Arc;

/// How much a session has to say about the state of its chat: the smaller, the more urgent.
fn urgent(session: &Session) -> u8 {
    match session {
        _ if session.needs_you.is_some() || session.failed.is_some() => 0,
        _ if session.state == State::Working => 1,
        _ if matches!(session.state, State::Ready | State::Open) && session.agents_working > 0 => 1,
        _ if session.queued > 0 => 2,
        _ => 3,
    }
}

impl Graph {
    /// Leaves only the newest session of each chat, with the title of the first one. An earlier session stands on its own
    /// again once the person wrote in it after another one went on. Of two that go on with the same one, the later one has it.
    pub(crate) fn chats(&self, conn: &Connection, mut sessions: Vec<Session>) -> Result<Vec<Session>> {
        let known = held(&self.latest);
        let before = |id: &str| known.get(id).and_then(|known| known.before.as_ref());
        // Which one goes on with a session, and since when.
        let mut next: HashMap<String, (String, String)> = HashMap::new();
        for session in &sessions {
            if let Some((earlier, since)) = before(&session.id)
                && began_before(conn, earlier, since)?
            {
                let new = (since.clone(), session.id.clone());
                let now = next.entry(earlier.clone()).or_insert_with(|| new.clone());
                *now = new.max(now.clone());
            }
        }
        if next.is_empty() {
            held(&self.chats).clear();
            return Ok(sessions);
        }
        let wrote = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at > ?2 AND n.label = 'user' LIMIT 1";
        let mut wrote = conn.prepare_cached(wrote)?;
        let mut folded: HashMap<String, Arc<Session>> = HashMap::new();
        for session in &sessions {
            let Some((since, _)) = next.get(&session.id) else { continue };
            if !known.get(&session.id).is_some_and(|known| known.at > *since) || !wrote.exists([&session.id, since])? {
                folded.insert(session.id.clone(), Arc::new(session.clone()));
            }
        }
        sessions.retain(|session| !folded.contains_key(&session.id));
        let mut newest = HashMap::new();
        for session in &mut sessions {
            let mut now = session.id.clone();
            while let Some((earlier, _)) =
                before(&now).filter(|(earlier, _)| folded.contains_key(earlier) && next[earlier].1 == now)
            {
                now = earlier.clone();
                newest.insert(now.clone(), session.id.clone());
                session.earlier.push(now.clone());
            }
            let Some(first) = session.earlier.last() else { continue };
            session.title = folded[first].title.clone();
            let Some(earlier) = session
                .earlier
                .iter()
                .map(|id| &folded[id])
                .min_by_key(|earlier| urgent(earlier))
                .filter(|earlier| urgent(earlier) < urgent(session))
            else {
                continue;
            };
            let newest = session.clone();
            let speaks = Speaks { newest: newest.clone(), earlier: earlier.clone() };
            let Session {
                id,
                title,
                project,
                at,
                account,
                folder,
                worktree,
                removed,
                model,
                effort,
                earlier: chat,
                ..
            } = newest;
            *session = Session {
                id,
                title,
                project,
                at,
                account,
                folder,
                worktree,
                removed,
                model,
                effort,
                earlier: chat,
                speaks: Some(Arc::new(speaks)),
                ..Session::clone(earlier)
            };
        }
        *held(&self.chats) = newest;
        Ok(sessions)
    }
}
