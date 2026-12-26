//! What was imported from each agent here, how far the reading is, and what could not be read.

use crate::agents::Res;
use crate::app::shown_path;
use crate::graph::Agent;
use rusqlite::Connection;
use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::io::{self, ErrorKind};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Until a transcript that could not be read is tried again.
pub const RETRY: Duration = Duration::from_secs(60);

pub const AGENTS: [Agent; 8] = [
    Agent::Claude,
    Agent::Codex,
    Agent::OpenCode,
    Agent::Copilot,
    Agent::Antigravity,
    Agent::Kiro,
    Agent::Cursor,
    Agent::Grok,
];

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Import {
    pub agents: Vec<Imported>,
    /// Everything is being looked at: for the first time since the start, or because the person asked.
    pub reading: bool,
    /// How many files of this look were checked, and how many there are. None until they were counted.
    pub progress: Option<(usize, usize)>,
    /// How many sessions were new when the person last asked for another look, once it ended.
    pub found: Option<usize>,
    pub unread: Vec<Unread>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Imported {
    pub agent: Agent,
    /// How many of its sessions were imported here, also those whose files are gone.
    pub sessions: usize,
    /// When something new was last imported, in seconds since 1970. None when nobody noted it.
    pub at: Option<i64>,
}

/// Files that could not be read.
#[derive(Clone, PartialEq, Debug)]
pub struct Unread {
    /// As it may be drawn, and without their names.
    pub folder: String,
    pub why: &'static str,
    pub files: usize,
}

/// What the reader shares with everyone else.
#[derive(Default)]
pub struct Reading {
    /// The person asked for another look, which has not begun.
    pub asked: bool,
    /// How many sessions there were when it began.
    pub before: Option<usize>,
    pub progress: Option<(usize, usize)>,
    pub found: Option<usize>,
    pub failed: BTreeMap<PathBuf, Failed>,
}

pub struct Failed {
    why: &'static str,
    /// None to try it again at once.
    pub tried: Option<Instant>,
    /// What a damaged file looked like. Reading it again gives the same, so it waits until it changes.
    damaged: Option<(u64, SystemTime)>,
}

impl Failed {
    pub fn new(path: &Path, why: &'static str) -> Self {
        Self { why, tried: Some(Instant::now()), damaged: if why == DAMAGED { looks(path) } else { None } }
    }

    pub fn waits(&self, path: &Path) -> bool {
        self.tried.is_some_and(|at| at.elapsed() < RETRY || (self.damaged.is_some() && self.damaged == looks(path)))
    }
}

fn looks(path: &Path) -> Option<(u64, SystemTime)> {
    let about = path.metadata().ok()?;
    Some((about.len(), about.modified().ok()?))
}

const DAMAGED: &str = "It is damaged.";

/// In plain words, and never the words of the error, which can repeat what is in the file. None for a file that was
/// deleted before its turn came.
pub fn why(error: &(dyn Error + 'static)) -> Option<&'static str> {
    let error = match error.downcast_ref::<agentmind::Error>() {
        Some(agentmind::Error::GitSilent) => return Some("Git did not answer in its project."),
        Some(agentmind::Error::Io(error)) => error,
        _ => error,
    };
    Some(match error.downcast_ref::<io::Error>().map(io::Error::kind) {
        Some(ErrorKind::NotFound) => return None,
        Some(ErrorKind::PermissionDenied) => "AgentMind is not allowed to open it.",
        Some(ErrorKind::InvalidData) => DAMAGED,
        Some(_) => "It could not be opened.",
        None => "AgentMind had a problem with it.",
    })
}

/// By folder and reason.
pub fn unread(failed: &BTreeMap<PathBuf, Failed>) -> Vec<Unread> {
    let mut all: BTreeMap<(String, &'static str), usize> = BTreeMap::new();
    let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
    for (path, failed) in failed {
        let folder = path.parent().unwrap_or(path);
        let folder = match home.as_ref().and_then(|home| folder.strip_prefix(home).ok()) {
            Some(below) => format!("~{MAIN_SEPARATOR}{}", below.display()),
            None => folder.display().to_string(),
        };
        *all.entry((shown_path(&folder), failed.why)).or_default() += 1;
    }
    all.into_iter().map(|((folder, why), files)| Unread { folder, why, files }).collect()
}

pub fn agents(conn: &Connection) -> rusqlite::Result<Vec<Imported>> {
    // A sub-agent has a file too, but no session.
    let sessions = conn
        .prepare("SELECT path, session FROM source WHERE EXISTS (SELECT 1 FROM node WHERE id = 'session:' || session)")?
        .query_map([], |r| Ok((Agent::of_source(&r.get::<_, String>(0)?).name(), r.get(1)?)))?
        .collect::<rusqlite::Result<HashSet<(&str, String)>>>()?;
    let mut at = conn.prepare("SELECT max(CAST(value AS INTEGER)) FROM meta WHERE key = 'imported:' || ?1")?;
    AGENTS
        .into_iter()
        .map(|agent| {
            let sessions = sessions.iter().filter(|(name, _)| *name == agent.name()).count();
            Ok(Imported { agent, sessions, at: at.query_row([agent.name()], |r| r.get(0))? })
        })
        .collect()
}

pub fn sessions(conn: &Connection) -> rusqlite::Result<usize> {
    Ok(agents(conn)?.iter().map(|agent| agent.sessions).sum())
}

/// Notes that these agents had something new just now.
pub fn note(conn: &Connection, new: &mut HashSet<&'static str>) -> Res<()> {
    for agent in new.drain() {
        conn.execute("INSERT INTO meta VALUES ('imported:' || ?1, unixepoch()) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [agent])?;
    }
    Ok(())
}

/// Has every file checked again, though it looks as before. How far each was read stays, so nothing is stored twice, and
/// what was imported from files that are gone stays too.
pub fn forget_looks(conn: &Connection) -> Res<()> {
    // OpenCode's sessions have no size. How far their messages were read is in `offset`, like for a file.
    conn.execute("UPDATE source SET size = -1, modified = -1", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_is_told_in_plain_words_and_by_folder() {
        let why = |kind| super::why(&*Box::<dyn Error>::from(io::Error::new(kind, "made-up words of a file")));
        assert_eq!(
            [ErrorKind::NotFound, ErrorKind::PermissionDenied, ErrorKind::InvalidData].map(why),
            [None, Some("AgentMind is not allowed to open it."), Some(DAMAGED)]
        );
        assert_eq!(
            super::why(&*Box::<dyn Error>::from("made-up words of a file")),
            Some("AgentMind had a problem with it.")
        );
        let graph = |error: agentmind::Error| super::why(&*Box::<dyn Error>::from(error));
        assert_eq!(graph(io::Error::from(ErrorKind::InvalidData).into()), Some(DAMAGED));
        assert_eq!(graph(agentmind::Error::GitSilent), Some("Git did not answer in its project."));
        assert_eq!(graph("made-up words of a file".into()), Some("AgentMind had a problem with it."));

        let folder = std::env::home_dir().unwrap().join("made-up-agent");
        let failed = ["a", "b", "c"].map(|name| {
            (
                folder.join(name),
                Failed::new(&folder.join(name), if name == "c" { DAMAGED } else { "It could not be opened." }),
            )
        });
        let all = unread(&BTreeMap::from(failed));
        let below = format!("~{MAIN_SEPARATOR}made-up-agent");
        assert_eq!(
            all.iter().map(|u| (u.folder.as_str(), u.why, u.files)).collect::<Vec<_>>(),
            [(&*below, "It could not be opened.", 2), (&*below, DAMAGED, 1)]
        );
    }
}
