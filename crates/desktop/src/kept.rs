//! What the person pinned, left unread or folded, only on this computer and never in an agent's files. Names, moved
//! projects and the archive belong to the session, and the engine keeps them for every device: here they are what it
//! said last, with the person's newest changes.

use crate::app::{Marked, SessionMarks, hide};
use crate::board::Column;
use crate::graph::{Session, State};
use agentmind_engine::start::{VERSION, newer};
use agentmind_engine::{Folders, NO_PROJECT};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
    /// The project that the person moved a session to. Only what is shown goes along, never its folder.
    pub projects: BTreeMap<String, String>,
    /// When each was archived, in seconds since 1970.
    pub archived: BTreeMap<String, i64>,
    /// None of these works or needs the person: that has a sign of its own.
    pub unread: BTreeSet<String>,
    /// The projects, by name, whose sessions the sidebar does not list, and the sessions, by id, whose children it does
    /// not list.
    pub folded: BTreeSet<String>,
    /// The version whose news the person has seen. Empty before `begin`, and in a file from up to 0.8.9.
    pub news: String,
    /// The newest version of AgentMind, as `agentmind`, and of each provider, by its name, that was out when the person
    /// opened the window for updates.
    pub seen: BTreeMap<String, String>,
    /// The one on the page, when it finished while the person was in another app. Coming back is as good as opening it.
    #[serde(skip)]
    missed: Option<String>,
    /// `SessionMarks::changes` after the last change of the person. What the engine says from before it waits.
    #[serde(skip)]
    sent: u64,
}

/// The names, moved projects and archive, see `Kept::marks_since`.
pub type Three = (BTreeMap<String, String>, BTreeMap<String, String>, BTreeMap<String, i64>);

/// A project among the pins. No id of a session begins like this.
pub fn project_pin(name: &str) -> String {
    format!("project:{name}")
}

/// Why this session can be neither archived nor marked as unread now.
pub fn stays(session: &Session) -> Option<&'static str> {
    match Column::of(session) {
        Column::NeedsYou => Some("It needs you"),
        Column::Working => Some("It is working"),
        Column::Ready | Column::Finished => None,
    }
}

/// A damaged file is put aside, not written over.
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

    /// `first` says that no AgentMind ran here before, so nothing is new.
    pub fn begin(&mut self, first: bool) {
        if self.news.is_empty() {
            self.news = if first { VERSION } else { "0.0.0" }.into();
        }
    }

    /// Whether this version runs after an update, and the person has not seen what came with it.
    pub fn has_news(&self) -> bool {
        newer(VERSION, &self.news)
    }

    pub fn save(kept: &Mutex<Self>) {
        save(FILE, || kept.lock().unwrap_or_else(PoisonError::into_inner).clone());
    }

    /// What was kept for an earlier session of a chat goes to the one that stands for it now. Says whether some was.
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
                for by_id in [&mut self.names, &mut self.projects] {
                    if let Some(kept) = by_id.remove(old) {
                        by_id.entry(new.clone()).or_insert(kept);
                        some = true;
                    }
                }
                for marks in [&mut self.unread, &mut self.folded] {
                    if marks.remove(old) {
                        marks.insert(new.clone());
                        some = true;
                    }
                }
                // Work goes on, so the chat is out of the archive.
                some |= self.archived.remove(old).is_some();
            }
        }
        some
    }

    /// A folder that gets a git remote is a project with another name from then on. Says whether there was any.
    pub fn moved(&mut self, before: &[Arc<Session>], now: &[Arc<Session>]) -> bool {
        fn names(sessions: &[Arc<Session>]) -> BTreeSet<&str> {
            sessions.iter().map(|s| s.project.as_str()).collect()
        }
        let (were, are) = (names(before), names(now));
        let mut some = false;
        // Where the first session of each project that still is there stands now, in one go: a device that goes away takes
        // many projects and their sessions (issue 130).
        let ids: HashMap<_, _> = now.iter().rev().map(|s| (s.id.as_str(), &s.project)).collect();
        let mut moves = HashMap::new();
        for s in before {
            if let Some(new) = ids.get(s.id.as_str()) {
                moves.entry(s.project.as_str()).or_insert(*new);
            }
        }
        // Tasks without a project are no folder that moves.
        for old in were.difference(&are).filter(|old| **old != NO_PROJECT) {
            let Some(new) = moves.get(old).copied() else { continue };
            if let Some(at) = self.pinned.iter().position(|pin| *pin == project_pin(old)) {
                let pin = project_pin(new);
                if self.pinned.contains(&pin) {
                    drop(self.pinned.remove(at))
                } else {
                    self.pinned[at] = pin
                }
                some = true;
            }
            for chosen in self.projects.values_mut().filter(|chosen| **chosen == **old) {
                chosen.clone_from(new);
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
        self.projects.retain(|id, _| !ids.contains(id));
        self.archived.retain(|id, _| !ids.contains(id));
        self.unread.retain(|id| !ids.contains(id));
        self.folded.retain(|id| !ids.contains(id));
    }

    pub fn pin(&mut self, id: &str) {
        if self.pinned.iter().any(|pinned| pinned == id) {
            self.pinned.retain(|pinned| pinned != id);
        } else {
            self.pinned.push(id.into());
        }
    }

    /// The name of a project, or the id of a session.
    pub fn fold(&mut self, what: &str) {
        if !self.folded.remove(what) {
            self.folded.insert(what.into());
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

    /// Marks what finished since `before`, but not the session on the page while the person is `here`. Those that work
    /// or need the person lose their mark. Says whether anything changed.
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

    /// The person is back in the window. A mark that they set themselves stays. Says whether one went away.
    pub fn back(&mut self, page: Option<&str>) -> bool {
        self.missed.take().is_some_and(|id| page == Some(&id) && self.unread.remove(&id))
    }

    /// `session` has the title of its agent, which comes back with an empty name.
    pub fn rename(&mut self, session: &Session, name: &str) {
        let name = hide(&name.split_whitespace().collect::<Vec<_>>().join(" "));
        if name.is_empty() || name == session.title {
            self.names.remove(&session.id);
        } else {
            self.names.insert(session.id.clone(), name);
        }
    }

    /// For sessions that did something since, or need the person. Says whether there were any.
    pub fn wake(&mut self, sessions: &[Arc<Session>]) -> bool {
        let before = self.archived.len();
        for session in sessions {
            if self.archived.get(&session.id).is_some_and(|at| session.at > *at || stays(session).is_some()) {
                self.archived.remove(&session.id);
            }
        }
        self.archived.len() < before
    }

    /// Back to its own project with that one.
    pub fn move_to(&mut self, session: &Session, project: &str) {
        if project == session.own_project() {
            self.projects.remove(&session.id);
        } else {
            self.projects.insert(session.id.clone(), project.into());
        }
    }

    /// A chosen project that is no longer known: neither a folder nor a session has it. Says whether there was one.
    pub fn known(&mut self, sessions: &[Arc<Session>], projects: &[String]) -> bool {
        let before = self.projects.len();
        let known = |p: &String| *p == NO_PROJECT || projects.contains(p) || sessions.iter().any(|s| s.project == *p);
        self.projects.retain(|_, chosen| known(chosen));
        self.projects.len() < before
    }

    /// With the title and the project that the person gave it.
    pub fn named(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        let mut moved = BTreeSet::new();
        let name = |s: &Arc<Session>| {
            let (name, own) = (self.names.get(&s.id), s.own_project());
            let to = self.projects.get(&s.id).filter(|to| **to != own);
            if name.is_none() && to.is_none() {
                return Some(s.clone());
            }
            // A session in two projects stands once in the chosen one.
            if to.is_some() && !moved.insert(s.id.clone()) {
                return None;
            }
            Some(Arc::new(Session {
                title: name.unwrap_or(&s.title).clone(),
                project: to.unwrap_or(&s.project).clone(),
                moved_from: to.map(|_| own.to_string()),
                ..Session::clone(s)
            }))
        };
        sessions.iter().filter_map(name).collect()
    }

    pub fn three(&self) -> Three {
        (self.names.clone(), self.projects.clone(), self.archived.clone())
    }

    /// What the person changed since `before`, by the ids of the sessions, for the engine.
    pub fn marks_since(&self, (names, projects, archived): &Three) -> Vec<(String, Marked)> {
        fn changed<'a, T: PartialEq + Clone>(
            before: &'a BTreeMap<String, T>,
            now: &'a BTreeMap<String, T>,
            marked: impl Fn(Option<T>) -> Marked + 'a,
        ) -> impl Iterator<Item = (String, Marked)> + 'a {
            let ids: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
            let ids = ids.into_iter().filter(|id| before.get(*id) != now.get(*id));
            ids.map(move |id| (id.clone(), marked(now.get(id).cloned())))
        }
        let names = changed(names, &self.names, Marked::Name);
        let projects = changed(projects, &self.projects, Marked::Project);
        names.chain(projects).chain(changed(archived, &self.archived, Marked::Archived)).collect()
    }

    pub fn sent(&mut self, changes: u64) {
        self.sent = self.sent.max(changes);
    }

    /// What the engine says for all devices, unless it is from before the person's last change. Says whether it
    /// changed something.
    pub fn take(&mut self, marks: &SessionMarks) -> bool {
        if marks.changes < self.sent {
            return false;
        }
        let now = (marks.names.clone(), marks.projects.clone(), marks.archived.clone());
        if self.three() == now {
            return false;
        }
        (self.names, self.projects, self.archived) = now;
        true
    }

    pub fn listed(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        sessions.iter().filter(|s| !self.archived.contains_key(&s.id)).cloned().collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
