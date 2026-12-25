//! What the person did with single sessions: pinned, named and archived. Kept on this computer only, never in the
//! files of an agent.

use crate::app::hide;
use crate::board::Column;
use crate::graph::Session;
use agentmind_engine::Folders;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

const FILE: &str = "sessions.json";

/// Everything here is by the id of the session.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The newest pin last.
    pub pinned: Vec<String>,
    pub names: BTreeMap<String, String>,
    /// When each was archived, in seconds since 1970.
    pub archived: BTreeMap<String, i64>,
}

/// Why this session cannot be archived now: what is out of sight must not wait for the person.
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
        read => read.map_err(|e| e.to_string()).and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string())),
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

impl Kept {
    pub fn load() -> Self {
        Folders::find().map(|folders| read(&folders.data.join(FILE))).unwrap_or_default()
    }

    /// Writes what is kept at that moment, so of two savings the last one is always the newest.
    pub fn save(kept: &Mutex<Self>) {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let now = kept.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let write = || Ok::<_, Box<dyn std::error::Error>>(write(&Folders::find()?.data.join(FILE), &now)?);
        if let Err(e) = write() {
            eprintln!("agentmind: could not save {FILE}: {e}");
        }
    }

    /// Pins a session, or takes the pin away.
    pub fn pin(&mut self, id: &str) {
        if self.pinned.iter().any(|pinned| pinned == id) {
            self.pinned.retain(|pinned| pinned != id);
        } else {
            self.pinned.push(id.into());
        }
    }

    /// Archives a session if that is possible now, or brings it back.
    pub fn archive(&mut self, session: &Session, now: i64) {
        if self.archived.remove(&session.id).is_none() && stays(session).is_none() {
            // The clock of a teammate's computer can be ahead of this one.
            self.archived.insert(session.id.clone(), now.max(session.at));
            self.pinned.retain(|pinned| *pinned != session.id);
        }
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

    /// The sessions with the names that the person gave them.
    pub fn named(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        let name = |s: &Arc<Session>| match self.names.get(&s.id) {
            Some(name) => Arc::new(Session { title: name.clone(), ..Session::clone(s) }),
            None => s.clone(),
        };
        sessions.iter().map(name).collect()
    }

    /// Those that the sidebar and the board list: all but the archived ones.
    pub fn listed(&self, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
        sessions.iter().filter(|s| !self.archived.contains_key(&s.id)).cloned().collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::columns;
    use crate::graph::{Latest, State};
    use crate::sidebar::{Line, lines};

    pub fn session(id: &str, at: i64, state: State) -> Session {
        Session {
            id: id.into(),
            title: id.into(),
            project: "shop".into(),
            at,
            agent: None,
            computer: None,
            state,
            needs_you: None,
            blocked: None,
            folder: None,
            latest: Latest::default(),
            agents_working: 0,
            queued: 0,
            failed: None,
            followup: None,
            model: None,
            effort: None,
            was_open: false,
            goes_on: false,
            needs_app: false,
            rights: None,
            joinable: false,
            paused: None,
        }
    }

    #[test]
    fn an_archived_session_is_out_of_the_lists_until_something_happens() {
        let mut kept = Kept::default();
        let (open, other) = (session("open", 100, State::Ready), session("other", 90, State::Ready));
        kept.pin("open");
        kept.archive(&open, 200);
        assert!(kept.pinned.is_empty(), "the archive takes the pin away");

        let all = [open.clone(), other].map(Arc::new);
        assert!(!kept.wake(&all));
        let listed = kept.listed(&all);
        assert!(!lines(&listed, &[], None).iter().any(|line| matches!(line, Line::Session(s) if s.id == "open")));
        assert_eq!(columns(&listed, None, 300).concat().len(), 1);

        let asks = Session { needs_you: Some("permission".into()), ..open.clone() };
        for back in [session("open", 201, State::Finished), session("open", 100, State::Working), asks] {
            let mut kept = kept.clone();
            assert!(kept.wake(&[Arc::new(back)]) && kept.archived.is_empty());
        }
        kept.archive(&open, 300);
        assert!(kept.archived.is_empty(), "a second time brings it back");
    }

    #[test]
    fn a_session_that_works_or_needs_the_person_cannot_be_archived() {
        let mut kept = Kept::default();
        kept.archive(&session("a", 1, State::Working), 2);
        kept.archive(&Session { failed: Some("made up".into()), ..session("b", 1, State::Finished) }, 2);
        kept.archive(&Session { agents_working: 1, ..session("d", 1, State::Ready) }, 2);
        assert_eq!(kept, Kept::default());
        kept.archive(&session("c", 9, State::Finished), 2);
        assert_eq!(kept.archived["c"], 9, "a teammate's clock can be ahead");
    }

    #[test]
    fn an_empty_name_brings_the_title_back() {
        let (mut kept, old) = (Kept::default(), session("a", 1, State::Ready));
        let title = |kept: &Kept| kept.named(&[Arc::new(old.clone())])[0].title.clone();
        kept.rename(&old, "  My\nname ");
        assert_eq!(title(&kept), "My name");
        kept.rename(&old, "password=zebrafish1");
        assert!(!title(&kept).contains("zebrafish1"));
        kept.rename(&old, " ");
        assert_eq!((title(&kept).as_str(), kept.names.len()), ("a", 0));
    }

    #[test]
    fn it_is_written_whole_and_a_damaged_file_is_put_aside() {
        let folder = std::env::temp_dir().join(format!("agentmind-kept-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE);
        assert_eq!(read::<Kept>(&path), Kept::default());
        let mut kept = Kept::default();
        kept.pin("a");
        kept.pin("b");
        kept.archive(&session("c", 1, State::Ready), 7);
        write(&path, &kept).unwrap();
        assert_eq!(read::<Kept>(&path), kept);
        fs::write(&path, "{\"pinned\":[\"a\"").unwrap();
        assert_eq!(read::<Kept>(&path), Kept::default());
        assert!(!path.exists() && folder.join("sessions.damaged").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
