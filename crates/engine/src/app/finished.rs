//! A session that another one began goes to the archive by itself once its work is over (issue 119). It is the archive
//! and no delete: a message brings it back, see `marks::wake`.

use super::{App, Compare, Reply, text};
use crate::graph::{Session, State};
use crate::marks::now_s;
use agentmind::store::{Given, Marked, Store};
use agentmind_changes as changes;
use agentmind_messaging::{self as messaging, What};

/// In seconds, how long all of it has to hold without a break. An end that was only guessed from the quiet waits longer,
/// so that a sub-agent that says nothing has its chance.
const QUIET: (i64, i64) = (600, 1800);
/// In seconds. A longer break between two looks, as while AgentMind did not run, begins the time anew: nobody saw it.
const GAP: i64 = 120;
/// In `meta`, present while the person switched it off.
const KEEPS: &str = "finished tasks stay";
/// In `meta`, the ids with `session:` that the person pinned in the window here, as JSON.
const PINNED: &str = "pinned";
/// In `meta`, with the id: since when all held, and when that was seen last, in seconds since 1970.
const SINCE: &str = "finished:";

/// Why a session cannot be put away now, for `put_away` and `stays` alike.
#[derive(PartialEq, Debug)]
pub(super) enum Busy {
    Unknown,
    NeedsYou,
    Works,
}

pub(super) fn busy(session: &Session) -> Option<Busy> {
    match () {
        _ if matches!(session.state, State::Elsewhere | State::Looking | State::Unknown) => Some(Busy::Unknown),
        _ if session.state == State::NeedsYou || session.failed.is_some() => Some(Busy::NeedsYou),
        _ if session.works() || session.agents_working > 0 => Some(Busy::Works),
        _ => None,
    }
}

/// What the graph says of a session, besides what the overview has.
#[derive(Default)]
pub(crate) struct Facts {
    pub given: Vec<Given>,
    /// None when that cannot be read now.
    pub wrote: Option<bool>,
    /// It still hears of work that it gave, or of a question.
    pub awaits: bool,
    /// Something waits in its queue, also words of an agent, which `Session::queued` does not count (issue 118).
    pub queued: bool,
    pub pinned: bool,
}

/// None when it goes once this held long enough, else the first reason why it stays. Git is not asked here.
pub(crate) fn stays(session: &Session, facts: &Facts) -> Option<&'static str> {
    let rests = busy(session).is_none() && matches!(session.state, State::Ready | State::Closed);
    let goes_on = facts.queued || !session.behind.is_empty() || session.waits.is_some() || session.lead.is_some();
    Some(match () {
        _ if session.computer.is_some() => "its own device decides",
        _ if session.started_by.is_none() => "no session began it",
        _ if !rests || session.paused.is_some() => "it does not rest",
        _ if goes_on || facts.awaits => "something of it goes on",
        _ if facts.given.is_empty() || facts.given.iter().any(|one| one.state != "Answered") => {
            "not all of its work was answered"
        }
        _ if facts.given.iter().any(|one| one.handed.is_none()) => "the one that gave it did not have the end yet",
        _ if facts.wrote != Some(false) => "its person wrote in it, or that cannot be read now",
        _ if facts.pinned => "it is pinned",
        _ => return None,
    })
}

/// Whether it held since at least `wait` seconds before `now`, and after `last`, when the session last did something.
/// Notes that it holds now.
fn held_long(store: &Store, id: &str, (now, last, wait): (i64, i64, i64)) -> Reply<bool> {
    let key = format!("{SINCE}{id}");
    let kept = store.meta(&key).map_err(text)?;
    let kept = kept.as_deref().and_then(|kept| kept.split_once(' ')).and_then(|(first, seen)| {
        Some((first.parse::<i64>().ok()?, seen.parse::<i64>().ok()?))
            .filter(|(_, seen)| (0..=GAP).contains(&(now - seen)))
    });
    let first = kept.map_or(now, |(first, _)| first);
    store.set_meta(&key, &format!("{first} {now}")).map_err(text)?;
    Ok(now - first.max(last) >= wait)
}

/// `session` without `session:`.
fn queued(store: &Store, session: &str) -> rusqlite::Result<bool> {
    let sql = "SELECT 1 FROM follow_up WHERE session = ?1 AND status IN ('waiting', 'sending', 'given', 'there')";
    store.conn.prepare_cached(sql)?.exists([session])
}

fn forget(store: &Store, id: &str) -> Reply<()> {
    store.conn.execute("DELETE FROM meta WHERE key = ?1", [format!("{SINCE}{id}")]).map_err(text)?;
    Ok(())
}

impl App {
    /// The switch "Put finished tasks away" in Settings. It counts also without a window.
    pub fn put_finished_away(&self, on: bool) -> Reply<()> {
        let store = self.graph()?.store();
        let done = if on {
            store.conn.execute("DELETE FROM meta WHERE key = ?1", [KEEPS]).map(drop)
        } else {
            store.set_meta(KEEPS, "1").map(drop)
        };
        done.map_err(text)
    }

    /// What the person pinned in the window here: those stay. A pin on another device does not count.
    pub fn note_pins(&self, pinned: &[String]) -> Reply<()> {
        let pinned = serde_json::to_string(pinned).map_err(text)?;
        self.graph()?.store().set_meta(PINNED, &pinned).map(drop).map_err(text)
    }

    /// Puts away what is finished here. The engine calls it where it looks at the ends of work, never on the window's
    /// thread.
    pub(crate) fn put_away_finished(&self) -> Reply<()> {
        let graph = self.graph()?;
        let pinned: Vec<String> = {
            let store = graph.store();
            if store.meta(KEEPS).map_err(text)?.is_some() {
                return Ok(());
            }
            store.meta(PINNED).map_err(text)?.and_then(|pins| serde_json::from_str(&pins).ok()).unwrap_or_default()
        };
        let overview = self.overview()?;
        let Some(marks) = overview.marks.as_ref() else { return Ok(()) };
        let now = now_s();
        let candidates = overview.sessions.iter().filter(|session| {
            session.computer.is_none() && session.started_by.is_some() && !marks.archived.contains_key(&session.id)
        });
        for session in candidates {
            let bare = session.id.trim_start_matches("session:");
            let facts = {
                let store = graph.store();
                Facts {
                    given: store.work_given(bare).map_err(text)?,
                    wrote: store.person_wrote(&session.id).map_err(text)?,
                    awaits: store.awaits(bare).map_err(text)?,
                    queued: queued(&store, bare).map_err(text)?,
                    pinned: pinned.contains(&session.id),
                }
            };
            if stays(session, &facts).is_some() {
                forget(&graph.store(), &session.id)?;
                continue;
            }
            let wait = if facts.given.iter().any(|one| one.guessed) { QUIET.1 } else { QUIET.0 };
            let long = held_long(&graph.store(), &session.id, (now, session.at, wait))?;
            if !long || self.leaves_behind(session, &facts)? {
                continue;
            }
            let store = graph.store();
            // A tell that came meanwhile keeps it here: it waits, and nothing can be queued while this holds the lock.
            store.conn.execute_batch("BEGIN IMMEDIATE").map_err(text)?;
            let put = match queued(&store, bare) {
                Ok(false) => self.mark(&session.id, Marked::Archived(Some(now.max(session.at)))).map(|_| {
                    messaging::note(&store.conn, bare, What::PutAway, "");
                    let _ = forget(&store, &session.id);
                }),
                _ => Ok(()),
            };
            store.conn.execute_batch("COMMIT").map_err(text)?;
            put?;
        }
        Ok(())
    }

    /// Whether something of its work would be left behind. Asks git, with its hooks and helpers off.
    fn leaves_behind(&self, session: &Session, facts: &Facts) -> Reply<bool> {
        let Some(folder) = session.folder.as_ref().filter(|_| session.worktree.is_some()) else {
            let store = self.graph()?.store();
            for one in &facts.given {
                let went_on = one.handed.map(|at| store.said_since(&one.by, at)).transpose().map_err(text)?;
                if went_on != Some(true) {
                    return Ok(true);
                }
            }
            return Ok(false);
        };
        if session.removed.is_some() || !folder.is_dir() {
            return Ok(false);
        }
        if !self.changed_files(&session.id, &Compare::Uncommitted)?.is_empty() {
            return Ok(true);
        }
        Ok(changes::merged(folder).ok().flatten() != Some(true))
    }
}

#[cfg(test)]
mod tests;
