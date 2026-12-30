//! The tasks that a session suggests, in its conversation (ADR 0042). The device with the session keeps them and starts them. With
//! them come the sessions that its answers link by an id of Claude's app.

use super::{App, Reply, text};
use crate::agents::bare;
use crate::graph;
use agentmind::suggested::{Plan, Stage, Suggestion};
use agentmind::team::Peer;
use rusqlite::OptionalExtension;
use std::collections::HashMap;

/// A plan of the device `peer`, which calls itself "this device" in it.
pub(super) fn on(peer: &Peer, plan: Plan) -> Plan {
    match plan.computer.is_empty() {
        true => Plan { computer: peer.id.clone(), device: peer.name.clone(), ..plan },
        false => plan,
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Suggested {
    /// Of the message below which it stands.
    pub key: i64,
    pub session: String,
    pub one: Suggestion,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct InConversation {
    pub tasks: Vec<Suggested>,
    /// By the id in the link: the session, with `session:`.
    pub links: HashMap<String, String>,
}

impl App {
    /// Those of a session and of the earlier ones of its chat. `open` has the ids of those whose plan is wanted, which can take
    /// seconds. Empty while the other device cannot be reached.
    pub fn suggestions(&self, session: &str, open: &[String]) -> Reply<InConversation> {
        let chain = graph::chain(&self.graph()?.store().conn, session).map_err(text)?;
        let (mut all, mut links) = (Vec::new(), HashMap::new());
        for session in chain {
            let Some((computer, there)) = self.elsewhere(&session)? else {
                let found = self.starter().suggestions(bare(&session), open)?;
                links.extend(found.links);
                all.extend(found.tasks.into_iter().map(|one| (session.clone(), one)));
                continue;
            };
            let able = |near: &agentmind_sync::Near| near.link.online() && near.live.suggests;
            let Some(near) = self.team.one(&computer).filter(able) else { continue };
            let found = self.team.ask(&computer, async |team| team.suggestions(&computer, &there, open).await)?;
            let store = self.graph()?.store();
            let here = |id: &str, kind: &str| {
                let id = id.strip_prefix(kind).unwrap_or(id);
                store.theirs(&computer, id).map(|id| id.replacen("session:", kind, 1)).map_err(text)
            };
            for (id, session) in found.links {
                links.insert(id, here(&session, "session:")?);
            }
            for mut one in found.tasks {
                one.after = here(&one.after, "message:")?;
                if let Stage::Began(id) = &mut one.stage {
                    *id = here(id, "session:")?;
                }
                one.plan = one.plan.map(|plan| on(&near.peer, plan));
                all.push((session.clone(), one));
            }
        }
        let store = self.graph()?.store();
        let mut key = store.conn.prepare_cached("SELECT rowid FROM node WHERE id = ?1").map_err(text)?;
        let mut placed = Vec::new();
        for (session, one) in all {
            // The message can still be on its way from the other device.
            if let Some(key) = key.query_row([&one.after], |r| r.get(0)).optional().map_err(text)? {
                placed.push(Suggested { key, session, one });
            }
        }
        Ok(InConversation { tasks: placed, links })
    }

    /// Only after the click of the person. Can take half a minute. Nothing happens when it was started or put away before.
    pub fn start_suggestion(&self, session: &str, id: &str) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.suggested(&computer, &there, id, true).await)
            }
            None => self.starter().start_suggestion(bare(session), id),
        }
    }

    pub fn drop_suggestion(&self, session: &str, id: &str) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.suggested(&computer, &there, id, false).await)
            }
            None => self.starter().drop_suggestion(bare(session), id),
        }
    }
}
