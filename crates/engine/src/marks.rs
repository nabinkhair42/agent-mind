//! The name of a session, the project that it was moved to, and whether it is archived are the same on every connected
//! device. The device with the session keeps them, the others tell it, and the later change wins. Until it has a
//! change, this device shows it already.

use crate::graph::Session;
use agentmind::store::{MARKS, MarkThere, Marked, Marks as Kept, SessionMark, Store, held};
use agentmind::team::from_computer;
use agentmind_sync::{self as sync, Error, Near};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use tokio::sync::Notify;

/// What the window shows, by the ids of the graph here.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SessionMarks {
    pub names: BTreeMap<String, String>,
    pub projects: BTreeMap<String, String>,
    /// In seconds since 1970.
    pub archived: BTreeMap<String, i64>,
    /// `Marks::changes` when this was read.
    pub changes: u64,
}

#[derive(Default)]
struct All {
    kept: Kept,
    /// Grows with every change here, also of another device's sessions. Only in memory.
    changes: u64,
    loaded: bool,
    unsaved: bool,
}

impl All {
    fn changed(&mut self, here: bool) {
        if here {
            self.kept.at = now_ms().max(self.kept.at + 1);
        }
        self.changes += 1;
        self.unsaved = true;
    }
}

#[derive(Default)]
pub(crate) struct Marks {
    all: Mutex<All>,
    pub news: Notify,
}

/// The window kept them in `sessions.json` before 0.9.0, also those of the sessions of other devices.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Before {
    names: BTreeMap<String, String>,
    projects: BTreeMap<String, String>,
    archived: BTreeMap<String, i64>,
}

impl Marks {
    pub fn load(&self, store: &Store, data: &Path) {
        let mut all = held(&self.all);
        if all.loaded {
            return;
        }
        let kept = store.marks().unwrap_or_default();
        let before = match std::fs::read(data.join("sessions.json")) {
            // It can be read only once, and taking over nothing would lose all names and the archive.
            Err(e) if !kept.begun && e.kind() != std::io::ErrorKind::NotFound => {
                return eprintln!("agentmind: the names and the archive were not taken over: {e}");
            }
            before => before.ok(),
        };
        // Also when the row was lost, a number is never one from before.
        let at = now_ms().max(kept.at + 1);
        let early = std::mem::replace(&mut all.kept, Kept { at, ..kept });
        all.loaded = true;
        for one in early.here {
            one.put_in(&mut all.kept.here);
        }
        all.kept.there.extend(early.there);
        if !all.kept.begun {
            let before: Before = before.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
            let computers = store.computers().unwrap_or_default();
            let names = before.names.into_iter().map(|(id, name)| (id, Marked::Name(Some(name))));
            let projects = before.projects.into_iter().map(|(id, project)| (id, Marked::Project(Some(project))));
            let archived = before.archived.into_iter().map(|(id, at)| (id, Marked::Archived(Some(at))));
            for (id, marked) in names.chain(projects).chain(archived) {
                let computer = from_computer(&id).map(|n| computers.get(&n).map(|(computer, _)| computer.as_str()));
                let Some(bare) = id.strip_prefix("session:") else { continue };
                let session = if computer.is_some() { bare.split_once('/').map_or(bare, |(_, id)| id) } else { bare };
                // Any change of the person since is later, and so is what the device with the session has already.
                let mark = SessionMark { session: session.into(), marked, at: 0 };
                match computer {
                    None => {
                        mark.put_in(&mut all.kept.here);
                    }
                    Some(Some(computer)) => {
                        all.kept.there.push(MarkThere { computer: computer.into(), mark, told: None })
                    }
                    Some(None) => {}
                }
            }
            all.kept.begun = true;
            all.changed(true);
        }
    }

    /// Returns whether there was something new.
    pub fn save(&self, store: &Store) -> bool {
        let kept = {
            let mut all = held(&self.all);
            if !std::mem::take(&mut all.unsaved) {
                return false;
            }
            serde_json::to_string(&all.kept)
        };
        if let Err(e) =
            kept.map_err(|e| e.to_string()).and_then(|kept| store.set_meta(MARKS, &kept).map_err(|e| e.to_string()))
        {
            eprintln!("agentmind: names and the archive were not saved: {e}");
            held(&self.all).unsaved = true;
        }
        true
    }

    /// A change of the person. `computer` has the session, None is this one. Returns `SessionMarks::changes` after it.
    pub fn set(&self, computer: Option<&str>, session: &str, marked: Marked) -> u64 {
        let mut mark = SessionMark { session: session.into(), marked, at: now_ms() }.tidy();
        let mut all = held(&self.all);
        match computer {
            None => {
                // The person saw what is here, so theirs is later, also within one millisecond.
                let same = |one: &&SessionMark| one.session == session && one.marked.is_like(&mark.marked);
                mark.at = all.kept.here.iter().filter(same).map(|one| one.at + 1).fold(mark.at, i64::max);
                mark.put_in(&mut all.kept.here);
                all.changed(true);
            }
            Some(computer) => {
                let same = |one: &MarkThere| {
                    one.computer == computer && one.mark.session == session && one.mark.marked.is_like(&mark.marked)
                };
                all.kept.there.retain(|one| !same(one));
                all.kept.there.push(MarkThere { computer: computer.into(), mark, told: None });
                all.changed(false);
            }
        }
        let changes = all.changes;
        drop(all);
        self.news.notify_one();
        changes
    }

    /// From another device, for a session here. Returns the number that `Live::marks` has after it.
    pub fn take(&self, mark: SessionMark) -> i64 {
        let mut all = held(&self.all);
        if mark.put_in(&mut all.kept.here) {
            all.changed(true);
            self.news.notify_one();
        }
        all.kept.at
    }

    pub fn of_here(&self) -> Option<(i64, Vec<SessionMark>)> {
        let all = held(&self.all);
        all.loaded.then(|| (all.kept.at, all.kept.here.clone()))
    }

    /// Takes what the devices say of theirs, and forgets what they have from here, or what a removed one would get.
    pub fn hear(&self, near: &[Near]) {
        let mut all = held(&self.all);
        let mut changed = false;
        for near in near.iter().filter(|near| near.link.online()) {
            let Some((at, theirs)) = &near.live.marks else { continue };
            changed |= all.kept.hear(&near.peer.id, theirs);
            let before = all.kept.there.len();
            all.kept.there.retain(|one| one.computer != near.peer.id || one.told.is_none_or(|told| *at < told));
            changed |= all.kept.there.len() != before;
        }
        // Without any it is not known yet who is connected.
        if !near.is_empty() {
            let known = |computer: &str| near.iter().any(|near| near.peer.id == computer);
            let before = (all.kept.heard.len(), all.kept.there.len());
            all.kept.heard.retain(|computer, _| known(computer));
            all.kept.there.retain(|one| known(&one.computer));
            changed |= before != (all.kept.heard.len(), all.kept.there.len());
        }
        if changed {
            all.changed(false);
        }
    }

    /// An older AgentMind keeps its own, so it gets nothing until it is updated.
    pub fn to_tell(&self, near: &[Near]) -> Vec<MarkThere> {
        let all = held(&self.all);
        let takes = |computer: &str| {
            near.iter().any(|near| near.peer.id == computer && near.link.online() && near.live.marks.is_some())
        };
        all.kept.there.iter().filter(|one| one.told.is_none() && takes(&one.computer)).cloned().collect()
    }

    /// One that was not reached is told again.
    pub fn told(&self, one: &MarkThere, said: sync::Res<i64>) {
        let mut all = held(&self.all);
        let same = |other: &MarkThere| other.computer == one.computer && other.mark == one.mark;
        match said {
            Ok(at) => all.kept.there.iter_mut().filter(|other| same(other)).for_each(|other| other.told = Some(at)),
            Err(Error::Told(_)) => all.kept.there.retain(|other| !same(other)),
            Err(_) => return,
        }
        all.unsaved = true;
    }

    /// A session here that did something after it was archived, or works now, is out of the archive. `did` gives
    /// when it last did something, in seconds, and whether it works.
    pub fn wake(&self, did: impl Fn(&str) -> (i64, bool)) {
        let mut all = held(&self.all);
        let archived: Vec<(String, i64, i64)> = all
            .kept
            .here
            .iter()
            .filter_map(|one| match one.marked {
                Marked::Archived(Some(at)) => Some((one.session.clone(), at, one.at)),
                _ => None,
            })
            .collect();
        let mut woke = false;
        for (session, archived, changed) in archived {
            let (last, works) = did(&session);
            if last > archived || works {
                let at = now_ms().max(changed + 1);
                woke |= SessionMark { session, marked: Marked::Archived(None), at }.put_in(&mut all.kept.here);
            }
        }
        if woke {
            all.changed(true);
            drop(all);
            self.news.notify_one();
        }
    }

    /// The sessions here, without `session:`, that were taken out of the archive once: the mark stays as `None`.
    pub fn taken_out(&self) -> std::collections::HashSet<String> {
        let all = held(&self.all);
        all.kept.here.iter().filter(|one| one.marked == Marked::Archived(None)).map(|one| one.session.clone()).collect()
    }

    /// What was given to an earlier session of a chat goes to the one that stands for it now, see `Session::earlier`.
    pub fn follow(&self, sessions: &[std::sync::Arc<Session>]) {
        let mut all = held(&self.all);
        let mut some = false;
        for session in sessions.iter().filter(|session| session.computer.is_none()) {
            let new = session.id.trim_start_matches("session:");
            for old in &session.earlier {
                let old = old.trim_start_matches("session:");
                let (moving, staying): (Vec<_>, Vec<_>) =
                    std::mem::take(&mut all.kept.here).into_iter().partition(|one| one.session == old);
                all.kept.here = staying;
                for one in moving {
                    some = true;
                    // Work goes on, so the chat is out of the archive.
                    if matches!(one.marked, Marked::Archived(_)) {
                        continue;
                    }
                    if !all.kept.here.iter().any(|other| other.session == new && other.marked.is_like(&one.marked)) {
                        all.kept.here.push(SessionMark { session: new.into(), ..one });
                    }
                }
            }
        }
        if some {
            all.changed(true);
        }
    }

    /// Of this device, without `session:`.
    pub fn forget(&self, sessions: &[String]) {
        let mut all = held(&self.all);
        all.kept.here.retain(|one| !sessions.contains(&one.session));
        all.changed(true);
    }

    /// `numbers` gives the number of each connected device. None until it was read.
    pub fn said(&self, numbers: &BTreeMap<String, i64>) -> Option<SessionMarks> {
        let all = held(&self.all);
        if !all.loaded {
            return None;
        }
        let mut said = SessionMarks { changes: all.changes, ..SessionMarks::default() };
        for (id, one) in all.kept.shown(numbers) {
            match &one.marked {
                Marked::Name(Some(name)) => {
                    said.names.insert(id, name.clone());
                }
                Marked::Project(Some(project)) => {
                    said.projects.insert(id, project.clone());
                }
                Marked::Archived(Some(at)) => {
                    said.archived.insert(id, *at);
                }
                Marked::Name(None) | Marked::Project(None) | Marked::Archived(None) => {}
            }
        }
        Some(said)
    }
}

/// When a session here last did something, in seconds since 1970. None for one that the graph does not know.
pub(crate) fn last_did(store: &Store, session: &str) -> Option<i64> {
    let sql = "SELECT coalesce(unixepoch(at), 0) FROM node WHERE id = ?1";
    let id = format!("session:{session}");
    store.conn.prepare_cached(sql).and_then(|mut stmt| stmt.query_row([id], |r| r.get(0)).optional()).ok().flatten()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

pub(crate) fn now_s() -> i64 {
    now_ms() / 1000
}

#[cfg(test)]
mod tests;
