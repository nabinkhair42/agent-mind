//! When the system tells the person about a session, and in which words.

use crate::app::{Overview, hide};
use crate::board::Column;
use crate::graph::{Paused, Session, State};
use crate::kept::Kept;
use crate::layout::{Layout, Tell};
use crate::words;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a session has to stay as it is before that is told. An agent often stops for a moment between two turns, and a
/// permission can be given at once.
pub const STILL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    Works,
    /// For the person: a permission or an answer.
    Waits,
    /// Also with an error or without credit.
    Finished,
    /// The person stopped it, so they know.
    Stopped,
}

/// None while nobody knows, because its agent or its computer does not answer. Not the column of the board: that is Needs you
/// also for a follow-up that failed, which says nothing about the agent.
pub fn does(session: &Session) -> Option<Does> {
    Some(match session.state {
        State::NeedsYou => Does::Waits,
        State::Elsewhere | State::Looking | State::Unknown => return None,
        State::Starting | State::Working | State::Stopping => Does::Works,
        State::Ready if session.agents_working > 0 => Does::Works,
        _ if session.paused == Some(Paused::Stopped) => Does::Stopped,
        State::Ready | State::Limit | State::Failed | State::Closed => Does::Finished,
    })
}

/// Whether the system tells that a session went from `before` to `now`. `front` says that the person is in the window, where
/// the board shows it.
pub fn tells(before: Does, now: Does, wants: &Layout, front: bool) -> bool {
    match (before, now) {
        (Does::Waits, Does::Waits) => false,
        (_, Does::Waits) => wants.tell_needs && !front,
        (Does::Works, Does::Finished) => match wants.tell_finished {
            Tell::Never => false,
            Tell::Behind => !front,
            Tell::Always => true,
        },
        _ => false,
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Notice {
    pub session: String,
    pub title: String,
    pub body: String,
}

/// Never what the agent said or wants to run: a locked screen shows it too.
fn notice(session: &Session, today: &str) -> Notice {
    let what = match &session.needs_you {
        Some(what) => words::asks_openly(what).into(),
        None if session.state == State::Failed => words::BROKE.into(),
        None => words::out_of_credit(session, today).unwrap_or_else(|| Column::Finished.name().into()),
    };
    Notice {
        session: session.id.clone(),
        title: hide(&session.title),
        body: hide(&format!("{what} · {}", words::project(&session.project))),
    }
}

struct Seen {
    /// What it did when that was last told, or would have been.
    settled: Does,
    now: Does,
    since: Instant,
    session: Arc<Session>,
}

/// What the sessions of this person did last. One that is seen for the first time is never told.
#[derive(Default)]
pub struct Notices {
    seen: HashMap<String, Seen>,
    today: String,
}

impl Notices {
    /// Says whether `settle` has something to look at after `STILL`.
    pub fn see(&mut self, overview: &Overview, at: Instant) -> bool {
        self.today.clone_from(&overview.today);
        let mut before = std::mem::take(&mut self.seen);
        let mut new = false;
        for session in overview.sessions.iter().filter(|session| overview.is_mine(session)) {
            // It stands there once for each of its projects.
            if self.seen.contains_key(&session.id) {
                continue;
            }
            let seen = match (before.remove(&session.id), does(session)) {
                (None, None) => continue,
                (Some(was), None) => was,
                (None, Some(now)) => Seen { settled: now, now, since: at, session: session.clone() },
                (Some(was), Some(now)) => {
                    // Work is nothing to tell, so what comes after it is always news.
                    let settled = if now == Does::Works { now } else { was.settled };
                    new |= now != was.now && now != settled;
                    Seen { settled, now, since: if now == was.now { was.since } else { at }, session: session.clone() }
                }
            };
            self.seen.insert(session.id.clone(), seen);
        }
        new
    }

    /// What to tell of the sessions that stayed as they are for `STILL`.
    pub fn settle(&mut self, at: Instant, wants: &Layout, front: bool, kept: &Kept) -> Vec<Notice> {
        let still = |seen: &&mut Seen| seen.now != seen.settled && at.saturating_duration_since(seen.since) >= STILL;
        let mut told = Vec::new();
        for seen in self.seen.values_mut().filter(still) {
            if tells(std::mem::replace(&mut seen.settled, seen.now), seen.now, wants, front) {
                told.push(seen.session.clone());
            }
        }
        kept.named(&told).iter().map(|session| notice(session, &self.today)).collect()
    }
}

#[cfg(test)]
mod tests;
