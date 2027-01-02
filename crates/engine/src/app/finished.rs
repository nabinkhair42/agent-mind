//! A session that another one began goes to the archive by itself once its work is over (issue 119), and so does every
//! session whose folder is gone (issue 142). It is the archive and no delete: a message brings it back, see
//! `marks::wake`.

use super::{App, Compare, Reply, text};
use crate::graph::{Session, State};
use crate::marks::now_s;
use agentmind::store::{Given, Marked, Store, held};
use agentmind_changes as changes;
use agentmind_messaging::{self as messaging, What};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Component, Path, Prefix};

/// In seconds, how long all of it has to hold without a break. An end that was only guessed from the quiet waits longer,
/// so that a sub-agent that says nothing has its chance.
const QUIET: (i64, i64) = (600, 1800);
/// In seconds. A longer break between two looks, as while the computer slept, begins the time anew: nobody saw it. The
/// engine looks once a minute.
const GAP: i64 = 120;
/// In `meta`, present while the person switched it off.
const KEEPS: &str = "finished tasks stay";
/// In `meta`, the ids with `session:` that the person pinned in the window here, as JSON. Until the window wrote them
/// once, nothing goes: a pinned task would.
const PINNED: &str = "pinned";

/// By the id: since when all held, and when that was seen last, in seconds since 1970.
pub(super) type Clock = HashMap<String, (i64, i64)>;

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
    /// Pinned, or the window has it in hand: a draft in its box, or its page in front.
    pub pinned: bool,
    /// It was taken out of the archive once, so it is kept.
    pub taken_out: bool,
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

/// None when a session whose folder is gone goes once this held long enough, else why it stays. A message that failed
/// keeps nothing: it can never go out there.
pub(crate) fn gone_stays(session: &Session, facts: &Facts) -> Option<&'static str> {
    let rests =
        matches!(session.state, State::Ready | State::Closed) && !session.works() && session.agents_working == 0;
    let goes_on = facts.queued || !session.behind.is_empty() || session.waits.is_some() || session.lead.is_some();
    Some(match () {
        _ if session.computer.is_some() => "its own device decides",
        _ if facts.taken_out => "it was taken out of the archive",
        _ if !rests || session.paused.is_some() => "it does not rest",
        _ if goes_on || facts.awaits => "something of it goes on",
        _ if facts.pinned => "it is pinned",
        _ => return None,
    })
}

/// Whether `folder` is gone, and not only away for now: on an external disk, in a network folder, of another account or
/// one that cannot be read. So it is missing, the nearest folder above it that exists can be read, and that one lies on
/// the disk of `main`. When in doubt, it is not.
pub(crate) fn folder_gone(folder: &Path, main: &Path) -> bool {
    // Where macOS and Linux mount external disks and network folders.
    const AWAY: [&str; 6] = ["/Volumes", "/media", "/mnt", "/run/media", "/net", "/Network"];
    let disk = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(Some(letter.to_ascii_uppercase())),
            // \\server and the like.
            _ => None,
        },
        _ => Some(None),
    };
    if !folder.is_absolute()
        || AWAY.iter().any(|top| folder.starts_with(top))
        || disk(folder).flatten() != disk(main).flatten()
    {
        return false;
    }
    for up in folder.ancestors() {
        match std::fs::metadata(up) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => return false,
            Ok(_) => return up != folder && std::fs::read_dir(up).is_ok() && same_disk(up, main),
        }
    }
    false
}

#[cfg(unix)]
fn same_disk(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    matches!((std::fs::metadata(one), std::fs::metadata(other)), (Ok(one), Ok(other)) if one.dev() == other.dev())
}

/// The drive letters were compared already, and a network folder never counts.
#[cfg(not(unix))]
fn same_disk(_: &Path, _: &Path) -> bool {
    true
}

/// Whether it held since at least `wait` seconds before `now`, and after `last`, when the session last did something.
/// Notes that it holds now.
fn held_long(clock: &mut Clock, id: &str, (now, last, wait): (i64, i64, i64)) -> bool {
    let kept = clock.get(id).filter(|(_, seen)| (0..=GAP).contains(&(now - seen)));
    let first = kept.map_or(now, |(first, _)| *first);
    clock.insert(id.into(), (first, now));
    now - first.max(last) >= wait
}

/// `session` without `session:`.
fn queued(store: &Store, session: &str) -> rusqlite::Result<bool> {
    let sql = "SELECT 1 FROM follow_up WHERE session = ?1 AND status IN ('waiting', 'sending', 'given', 'there')";
    store.conn.prepare_cached(sql)?.exists([session])
}

impl App {
    /// The switch "Put finished and gone sessions away" in Settings. It counts also without a window.
    pub fn put_finished_away(&self, on: bool) -> Reply<()> {
        let store = self.graph()?.store();
        let done = if on {
            store.conn.execute("DELETE FROM meta WHERE key = ?1", [KEEPS]).map(drop)
        } else {
            store.set_meta(KEEPS, "1").map(drop)
        };
        done.map_err(text)
    }

    /// What the window has in hand now: the sessions with a draft in their box and the one whose page is in front. Those
    /// stay, like the pinned ones. Only in memory, so until a window said it since the start, nothing goes.
    pub fn note_in_hand(&self, ids: &[String]) {
        *held(&self.in_hand) = Some(ids.to_vec());
    }

    /// What the person pinned in the window here: those stay. A pin on another device does not count.
    pub fn note_pins(&self, pinned: &[String]) -> Reply<()> {
        let pinned = serde_json::to_string(pinned).map_err(text)?;
        self.graph()?.store().set_meta(PINNED, &pinned).map(drop).map_err(text)
    }

    /// Puts away what is finished here, and what cannot go on because its folder is gone. The engine calls it where it
    /// looks at the ends of work, never on the window's thread. Returns how many whose folder is gone went now.
    pub(crate) fn put_away_finished(&self) -> Reply<usize> {
        let graph = self.graph()?;
        let pinned: Vec<String> = {
            let store = graph.store();
            if store.meta(KEEPS).map_err(text)?.is_some() {
                return Ok(0);
            }
            let pins = store.meta(PINNED).map_err(text)?.and_then(|pins| serde_json::from_str(&pins).ok());
            let Some(pins) = pins else { return Ok(0) };
            pins
        };
        let Some(in_hand) = held(&self.in_hand).clone() else { return Ok(0) };
        let overview = self.overview()?;
        let Some(marks) = overview.marks.as_ref() else { return Ok(0) };
        let taken_out = self.team.marks.taken_out();
        let now = now_s();
        // Many sessions share a few folders.
        let mut gone: HashMap<&Path, bool> = HashMap::new();
        let mut going = Vec::new();
        let candidates = overview
            .sessions
            .iter()
            .filter(|session| session.computer.is_none() && !marks.archived.contains_key(&session.id));
        for session in candidates {
            let bare = session.id.trim_start_matches("session:");
            let folder_gone = session
                .folder
                .as_deref()
                .is_some_and(|folder| *gone.entry(folder).or_insert_with(|| folder_gone(folder, &self.folders.data)));
            let taken_out = taken_out.contains(bare);
            let folder_gone = folder_gone && !taken_out;
            if !folder_gone && session.started_by.is_none() {
                held(&self.finished).remove(&session.id);
                continue;
            }
            let facts = {
                let store = graph.store();
                Facts {
                    given: if folder_gone { Vec::new() } else { store.work_given(bare).map_err(text)? },
                    wrote: if folder_gone { None } else { store.person_wrote(&session.id).map_err(text)? },
                    awaits: store.awaits(bare).map_err(text)?,
                    queued: queued(&store, bare).map_err(text)?,
                    pinned: pinned.contains(&session.id) || in_hand.contains(&session.id),
                    taken_out,
                }
            };
            let why = if folder_gone { gone_stays(session, &facts) } else { stays(session, &facts) };
            if why.is_some() {
                held(&self.finished).remove(&session.id);
                continue;
            }
            let wait = if facts.given.iter().any(|one| one.guessed) { QUIET.1 } else { QUIET.0 };
            if !held_long(&mut held(&self.finished), &session.id, (now, session.at, wait)) {
                continue;
            }
            // So git is asked at most once in that time.
            if !folder_gone && self.leaves_behind(session, &facts)? {
                held(&self.finished).insert(session.id.clone(), (now, now));
                continue;
            }
            going.push((session, folder_gone));
        }
        if going.is_empty() {
            return Ok(0);
        }
        let store = graph.store();
        // A tell that came meanwhile keeps it here: it waits, and nothing can be queued while this holds the lock. All go
        // in one step, also hundreds after the first start.
        store.conn.execute_batch("BEGIN IMMEDIATE").map_err(text)?;
        let mut went = 0;
        let put = going.into_iter().try_for_each(|(session, folder_gone)| {
            let bare = session.id.trim_start_matches("session:");
            if queued(&store, bare) != Ok(false) {
                return Ok(());
            }
            self.mark(&session.id, Marked::Archived(Some(now.max(session.at))))?;
            messaging::note(&store.conn, bare, if folder_gone { What::FolderGone } else { What::PutAway }, "");
            held(&self.finished).remove(&session.id);
            went += usize::from(folder_gone);
            Ok(())
        });
        store.conn.execute_batch("COMMIT").map_err(text)?;
        *held(&self.gone_news) += went;
        put.map(|()| went)
    }

    /// How many sessions whose folder is gone went to the archive since the last call, for one quiet line in the window
    /// and not one for each.
    pub fn gone_put_away(&self) -> usize {
        std::mem::take(&mut held(&self.gone_news))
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
