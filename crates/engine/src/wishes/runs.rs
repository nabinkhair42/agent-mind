//! When a session is done with its work, the top wish of its list goes to it as the next message of the person (ADR 0041).

use crate::agents::{Agents, Folders};
use crate::app::told;
use crate::error::Res;
use crate::graph::agents_working;
use agentmind::live::now;
use agentmind::store::{End, Store, held};
use agentmind_messaging::{self as messaging, Standstill};
use std::collections::HashMap;

/// So long after a session closed its transcript can still bring the end of its last turn. In seconds.
const LATE: i64 = 30;

/// Until when the ends of turns are dealt with, by the agent's own id of the session, in seconds since 1970. Only in memory
/// and only for a session with wishes: so neither a start of AgentMind nor a new wish for one that rests begins anything.
#[derive(Default)]
pub(crate) struct Runs(HashMap<String, i64>);

struct Look {
    /// Also while it waits for the person, or nobody can say what it does.
    works: bool,
    open: bool,
    /// Its sub-agents work, or the person still edits the next wish. The end of the turn counts after that.
    goes_on: bool,
    end: End,
    queue: Standstill,
    /// Its list has one that may go, and the session takes it.
    able: bool,
}

impl Runs {
    /// Each end of a turn counts once, also when nothing could go then.
    fn goes(&mut self, session: &str, look: &Look, now: i64) -> bool {
        let done = self.0.entry(session.into()).or_insert_with(|| match look.end {
            _ if !look.works => now,
            // The words that began this turn were not read yet.
            End::Well(before) => before,
            _ => 0,
        });
        if look.works {
            return false;
        }
        let end = match look.end {
            End::Well(end) => end,
            End::Badly => {
                *done = now;
                return false;
            }
            End::None => {
                if !look.open {
                    // Cut off. When the person opens it again, that is no end of a turn.
                    *done = (*done).max(now - LATE);
                }
                return false;
            }
        };
        if end <= *done || look.goes_on || look.queue == Standstill::Leaving {
            return false;
        }
        *done = end;
        look.able && look.queue == Standstill::Empty
    }

    /// Only once the transcripts were read, or what happened before the start would look new.
    pub fn look(&mut self, folders: &Folders, store: &Store, agents: &Agents) -> Res<()> {
        let lists = store.wish_lists()?;
        self.0.retain(|session, _| lists.iter().any(|list| list.session == *session));
        if lists.is_empty() {
            return Ok(());
        }
        let live = agents.keeper.live();
        let helpers = agents_working(&store.conn, &live)?;
        let held = held(&agents.held_wishes).clone();
        for list in lists {
            let (id, node) = (list.session.as_str(), format!("session:{}", list.session));
            if let Some(wish) = list.wishes.iter().find(|wish| wish.now && !held.contains(&wish.id)) {
                run(folders, store, agents, id, &wish.id, true)?;
                continue;
            }
            let open = live.get(&node);
            let next = list.wishes.iter().find(|wish| wish.may_run());
            let look = Look {
                works: match open {
                    Some(open) => open.works() || open.stopping,
                    None => agents.unknown(store, id),
                },
                open: open.is_some(),
                goes_on: helpers.contains_key(&node) || next.is_some_and(|wish| held.contains(&wish.id)),
                end: store.last_end(id, open.is_some_and(|open| open.busy == Some(false)))?,
                queue: messaging::standstill(store, id)?,
                able: next.is_some() && !list.paused && !list.archived && agents.takes(store, id)?,
            };
            if self.goes(id, &look, now())
                && let Some(next) = next
            {
                run(folders, store, agents, id, &next.id, false)?;
            }
        }
        Ok(())
    }
}

/// With the note about the skills that the person names in it.
pub(crate) fn run_wish(
    folders: &Folders,
    store: &Store,
    agents: &Agents,
    session: &str,
    wish: &str,
    by_person: bool,
) -> messaging::Res<bool> {
    messaging::run_wish(store, session, wish, by_person, |words| {
        told(folders, agents, &format!("session:{session}"), words).unwrap_or_else(|_| words.into())
    })
}

/// One that the queue refuses stays on the list.
fn run(folders: &Folders, store: &Store, agents: &Agents, session: &str, wish: &str, by_person: bool) -> Res<()> {
    match run_wish(folders, store, agents, session, wish, by_person) {
        Ok(_) => agents.wake(),
        Err(e) => {
            eprintln!("agentmind: a wish stays on its list: {e}");
            store.want_wish(wish, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
