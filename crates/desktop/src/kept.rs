//! The sessions that the person pinned, named, archived or left unread, and the projects they pinned or folded. Kept on
//! this computer only, never in the files of an agent.

use crate::app::hide;
use crate::board::Column;
use crate::graph::{Session, State};
use agentmind_engine::{Folders, NO_PROJECT};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

const FILE: &str = "sessions.json";

/// Everything here is by the id of the session.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The newest pin last. A project stands here as `project_pin` names it.
    pub pinned: Vec<String>,
    pub names: BTreeMap<String, String>,
    /// When each was archived, in seconds since 1970.
    pub archived: BTreeMap<String, i64>,
    /// None of these works or needs the person: that has a sign of its own.
    pub unread: BTreeSet<String>,
    /// The projects, by name, whose sessions the sidebar does not list.
    pub folded: BTreeSet<String>,
    /// The one on the page, when it finished while the person was in another app. Coming back is as good as opening it.
    #[serde(skip)]
    missed: Option<String>,
}

/// A project among the pins. No id of a session begins like this.
pub fn project_pin(name: &str) -> String {
    format!("project:{name}")
}

/// Why this session can be neither archived nor marked as unread now: it already says that it wants or will want the person.
pub fn stays(session: &Session) -> Option<&'static str> {
    match Column::of(session) {
        Column::NeedsYou => Some("It needs you"),
        Column::Working => Some("It is working"),
        Column::Ready | Column::Finished => None,
    }
}

/// Reads a file of this computer's own. A damaged one is put aside, not written over.
pub(crate) fn read<T: Default + DeserializeOwned>(path: &Path) -> T {
    let read = match fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return T::default(),
        read => {
            read.map_err(|e| e.to_string()).and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        }
    };
    read.unwrap_or_else(|e| {
        eprintln!("agentmind: could not read {}: {e}", path.file_name().unwrap_or_default().display());
        let _ = fs::rename(path, path.with_extension("damaged"));
        T::default()
    })
}

/// Through a second file, so that a crash leaves the old one or the new one.
pub(crate) fn write(path: &Path, what: &impl Serialize) -> std::io::Result<()> {
    let next = path.with_extension("next");
    let mut file = fs::File::create(&next)?;
    file.write_all(&serde_json::to_vec(what)?)?;
    file.sync_all()?;
    fs::rename(next, path)
}

/// For the background. Two of these can run in any order, so each one writes the newest that anybody gave for its file.
pub(crate) fn later<T: Serialize>(file: &'static str, what: &T) -> impl FnOnce() + Send + use<T> {
    let newest = newest(file, what);
    move || save(file, newest)
}

fn newest<T: Serialize>(file: &'static str, what: &T) -> impl FnOnce() -> Option<Value> + Send + use<T> {
    static NEWEST: Mutex<BTreeMap<&str, Value>> = Mutex::new(BTreeMap::new());
    let all = || NEWEST.lock().unwrap_or_else(PoisonError::into_inner);
    all().extend(serde_json::to_value(what).ok().map(|what| (file, what)));
    move || all().get(file).cloned()
}

/// Writes what `what` gives at that moment, so of two savings the last one is always the newest.
pub(crate) fn save<T: Serialize>(file: &str, what: impl FnOnce() -> T) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let now = what();
    let write = || Ok::<_, Box<dyn std::error::Error>>(write(&Folders::find()?.data.join(file), &now)?);
    if let Err(e) = write() {
        eprintln!("agentmind: could not save {file}: {e}");
    }
}

impl Kept {
    pub fn load() -> Self {
        Folders::find().map(|folders| read(&folders.data.join(FILE))).unwrap_or_default()
    }

    pub fn save(kept: &Mutex<Self>) {
        save(FILE, || kept.lock().unwrap_or_else(PoisonError::into_inner).clone());
    }

    /// What was kept for an earlier session of a chat goes over to the one that stands for it now. Says whether there was any.
    pub fn follow(&mut self, sessions: &[Arc<Session>]) -> bool {
        let mut some = false;
        for session in sessions {
            for old in &session.earlier {
                let (new, pinned) = (&session.id, self.pinned.contains(&session.id));
                if let Some(at) = self.pinned.iter().position(|id| id == old) {
                    if pinned {
                        drop(self.pinned.remove(at))
                    } else {
                        self.pinned[at].clone_from(new)
                    }
                    some = true;
                }
                if let Some(name) = self.names.remove(old) {
                    self.names.entry(new.clone()).or_insert(name);
                    some = true;
                }
                if self.unread.remove(old) {
                    self.unread.insert(new.clone());
                    some = true;
                }
                // Work goes on, so the chat is out of the archive.
                some |= self.archived.remove(old).is_some();
            }
        }
        some
    }

    /// A folder that gets a git remote is a project with another name from then on. Its pin goes along, and it stays folded.
    /// Says whether there was any.
    pub fn moved(&mut self, before: &[Arc<Session>], now: &[Arc<Session>]) -> bool {
        fn names(sessions: &[Arc<Session>]) -> BTreeSet<&str> {
            sessions.iter().map(|s| s.project.as_str()).collect()
        }
        let (were, are) = (names(before), names(now));
        let mut some = false;
        // Tasks without a project are no folder that moves.
        for old in were.difference(&are).filter(|old| **old != NO_PROJECT) {
            let new = before.iter().filter(|s| s.project == *old).find_map(|s| now.iter().find(|n| n.id == s.id));
            let Some(new) = new.map(|s| &s.project) else { continue };
            if let Some(at) = self.pinned.iter().position(|pin| *pin == project_pin(old)) {
                let pin = project_pin(new);
                if self.pinned.contains(&pin) {
                    drop(self.pinned.remove(at))
                } else {
                    self.pinned[at] = pin
                }
                some = true;
            }
            if self.folded.remove(*old) {
                if !were.contains(new.as_str()) {
                    self.folded.insert(new.clone());
                }
                some = true;
            }
        }
        some
    }

    pub fn forget(&mut self, ids: &[String]) {
        self.pinned.retain(|id| !ids.contains(id));
        self.names.retain(|id, _| !ids.contains(id));
        self.archived.retain(|id, _| !ids.contains(id));
        self.unread.retain(|id| !ids.contains(id));
    }

    pub fn pin(&mut self, id: &str) {
        if self.pinned.iter().any(|pinned| pinned == id) {
            self.pinned.retain(|pinned| pinned != id);
        } else {
            self.pinned.push(id.into());
        }
    }

    pub fn fold(&mut self, project: &str) {
        if !self.folded.remove(project) {
            self.folded.insert(project.into());
        }
    }

    pub fn archive(&mut self, session: &Session, now: i64) {
        if self.archived.remove(&session.id).is_none() && stays(session).is_none() {
            // The clock of a teammate's computer can be ahead of this one.
            self.archived.insert(session.id.clone(), now.max(session.at));
            self.pinned.retain(|pinned| *pinned != session.id);
            self.unread.remove(&session.id);
        }
    }

    pub fn mark(&mut self, session: &Session) {
        if !self.unread.remove(&session.id) && stays(session).is_none() {
            self.unread.insert(session.id.clone());
        }
    }

    /// Marks the sessions of this computer that finished their work since `before`, and takes the mark from those that work or
    /// need the person again. The one on the page gets no mark while the person is `here` and sees it. Says whether there
    /// were any.
    pub fn notice(&mut self, before: &[Arc<Session>], now: &[Arc<Session>], page: Option<&str>, here: bool) -> bool {
        let works = |s: &Session| Column::of(s) == Column::Working || s.was == Some(State::Working);
        let worked = |s: &&Arc<Session>| s.computer.is_none() && works(s);
        let worked: BTreeSet<&str> = before.iter().filter(worked).map(|s| s.id.as_str()).collect();
        let was = self.unread.clone();
        for session in now {
            if stays(session).is_some() {
                self.unread.remove(&session.id);
            } else if worked.contains(session.id.as_str()) && session.state != State::Unknown {
                let open = page == Some(&session.id);
                if !(open && here) {
                    self.unread.insert(session.id.clone());
                }
                if open && !here {
                    self.missed = Some(session.id.clone());
                }
            }
        }
        self.unread != was
    }

    /// The person is back in the window, with this session on the page. Says whether that took a mark away. One that they
    /// set themselves stays.
    pub fn back(&mut self, page: Option<&str>) -> bool {
        self.missed.take().is_some_and(|id| page == Some(&id) && self.unread.remove(&id))
    }

    /// `session` has the title that its agent gave it. That one comes back with an empty name.
    pub fn rename(&mut self, session: &Session, name: &str) {
        let name = hide(&name.split_whitespace().collect::<Vec<_>>().join(" "));
        if name.is_empty() || name == session.title {
            self.names.remove(&session.id);
        } else {
            self.names.insert(session.id.clone(), name);
        }
    }

    /// Takes sessions out of the archive that did something since, or need the person. Says whether there were any.
    pub fn wake(&mut self, sessions: &[Arc<Session>]) -> bool {
        let before = self.archived.len();
        for session in sessions {
            if self.archived.get(&session.id).is_some_and(|at| session.at > *at || stays(session).is_some()) {
                self.archived.remove(&session.id);
            }
        }
        self.archived.len() < before
    }

    pub fn named(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        let name = |s: &Arc<Session>| match self.names.get(&s.id) {
            Some(name) => Arc::new(Session { title: name.clone(), ..Session::clone(s) }),
            None => s.clone(),
        };
        sessions.iter().map(name).collect()
    }

    pub fn listed(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        sessions.iter().filter(|s| !self.archived.contains_key(&s.id)).cloned().collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
