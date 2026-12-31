use crate::app::shown_path;
use crate::error::{Error, Res};
use crate::graph::Agent;
use agentmind::ingest::session_of;
use rusqlite::{Connection, OptionalExtension};
use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Import {
    pub agents: Vec<Imported>,
    /// Everything is being looked at: for the first time since the start, or because the person asked.
    pub reading: bool,
    /// How many were checked, and how many there are. None until they were counted.
    pub progress: Option<(usize, usize)>,
    /// For the last look that the person asked for, once it ended.
    pub found: Option<usize>,
    pub unread: Vec<Unread>,
    /// The question that waits for the person, about which agents may be read on this device.
    pub ask: Option<Ask>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// Nothing was read yet, and nothing is until the answer.
    First,
    /// The graph is from before the question, and everything is read as before until the answer.
    Keep,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Imported {
    pub agent: Agent,
    /// How many of its sessions were imported here, also those whose files are gone.
    pub sessions: usize,
    /// When something new was last imported, in seconds since 1970. None when nobody noted it.
    pub at: Option<i64>,
    /// Whether it may be read on this device. None while nobody said it.
    pub on: Option<bool>,
    /// None when it is not on this device.
    pub found: Option<Found>,
}

/// What would be read of an agent, known from the names of its files.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    /// None where the names do not say it, as in OpenCode's database.
    pub sessions: Option<usize>,
    /// As it may be drawn.
    pub folder: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Unread {
    /// As it may be drawn, and without their names.
    pub folder: String,
    pub why: &'static str,
    pub files: usize,
}

#[derive(Default)]
pub struct Reading {
    pub asked: bool,
    pub before: Option<usize>,
    pub progress: Option<(usize, usize)>,
    pub found: Option<usize>,
    pub failed: BTreeMap<PathBuf, Failed>,
    /// From the last look. Empty until the first.
    pub here: Vec<(Agent, Found)>,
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

/// Never the words of the error, which can repeat what is in the file. None for a file that is gone.
pub fn why(error: &Error) -> Option<&'static str> {
    let error = match error {
        Error::Graph(agentmind::Error::GitSilent) => return Some("Git did not answer in its project."),
        Error::Graph(agentmind::Error::Io(error)) | Error::Io(error) => error,
        _ => return Some("AgentMind had a problem with it."),
    };
    Some(match error.kind() {
        ErrorKind::NotFound => return None,
        ErrorKind::PermissionDenied => "AgentMind is not allowed to open it.",
        ErrorKind::InvalidData => DAMAGED,
        _ => "It could not be opened.",
    })
}

pub fn unread(failed: &BTreeMap<PathBuf, Failed>) -> Vec<Unread> {
    let mut all: BTreeMap<(String, &'static str), usize> = BTreeMap::new();
    for (path, failed) in failed {
        *all.entry((shown(path.parent().unwrap_or(path)), failed.why)).or_default() += 1;
    }
    all.into_iter().map(|((folder, why), files)| Unread { folder, why, files }).collect()
}

/// Below the home folder with `~`.
pub fn shown(folder: &Path) -> String {
    let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
    let folder = match home.as_ref().and_then(|home| folder.strip_prefix(home).ok()) {
        Some(below) => format!("~{MAIN_SEPARATOR}{}", below.display()),
        None => folder.display().to_string(),
    };
    shown_path(&folder)
}

/// The question that waits, if any.
pub fn asks(conn: &Connection) -> Res<Option<Ask>> {
    let asked: Option<String> =
        conn.query_row("SELECT value FROM meta WHERE key = 'import'", [], |r| r.get(0)).optional()?;
    Ok(match asked.as_deref() {
        Some("ask") => Some(Ask::First),
        Some("old") => Some(Ask::Keep),
        _ => None,
    })
}

/// The agents that may be read on this device, by the person's choice in the graph. `found` are those here now.
pub fn allowed(conn: &Connection, found: &[Agent]) -> Res<Vec<Agent>> {
    match asks(conn)? {
        Some(Ask::First) => return Ok(Vec::new()),
        Some(Ask::Keep) => return Ok(found.to_vec()),
        None => {}
    }
    let mut on = Vec::new();
    for agent in Agent::ALL {
        if choice(conn, agent)? == Some(true) {
            on.push(agent);
        }
    }
    Ok(on)
}

/// None for an agent that nobody was asked about.
fn choice(conn: &Connection, agent: Agent) -> rusqlite::Result<Option<bool>> {
    let sql = "SELECT value = '1' FROM meta WHERE key = 'import:' || ?1";
    conn.query_row(sql, [agent.name()], |r| r.get(0)).optional()
}

/// The answer to the question at the first start: `on` of those that were `found`.
pub fn answer(conn: &Connection, found: &[Agent], on: &[Agent]) -> Res<()> {
    let tx = conn.unchecked_transaction()?;
    for agent in found {
        choose(&tx, *agent, on.contains(agent))?;
    }
    tx.execute("INSERT OR REPLACE INTO meta VALUES ('import', 'answered')", [])?;
    tx.commit()?;
    Ok(())
}

/// What was imported of it stays when it is off: only nothing new is read. On, what Remove took out is read again.
pub fn choose(conn: &Connection, agent: Agent, on: bool) -> Res<()> {
    if on {
        agentmind::store::import_again(conn, agent.name())?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO meta VALUES ('import:' || ?1, ?2)",
        (agent.name(), if on { "1" } else { "0" }),
    )?;
    Ok(())
}

/// What the names of the files say, for each agent that has any.
pub fn found(files: &[(Agent, PathBuf)], homes: &[(Agent, &Path)], opencode: &Path) -> Vec<(Agent, Found)> {
    let mut sessions: BTreeMap<&str, (Agent, HashSet<String>)> = BTreeMap::new();
    for (agent, path) in files {
        sessions.entry(agent.name()).or_insert((*agent, HashSet::new())).1.insert(session_of(*agent, path));
    }
    let home =
        |agent: Agent| homes.iter().find(|(own, _)| *own == agent).map_or(String::new(), |(_, home)| shown(home));
    let mut all: Vec<_> = sessions
        .into_values()
        .map(|(agent, sessions)| (agent, Found { sessions: Some(sessions.len()), folder: home(agent) }))
        .collect();
    if opencode.join("opencode.db").is_file() {
        all.push((Agent::OpenCode, Found { sessions: None, folder: shown(opencode) }));
    }
    all.sort_by_key(|(agent, _)| Agent::ALL.iter().position(|one| one == agent));
    all
}

pub fn agents(conn: &Connection) -> rusqlite::Result<Vec<Imported>> {
    // A sub-agent has a file too, but no session.
    let sessions = conn
        .prepare("SELECT path, session FROM source WHERE EXISTS (SELECT 1 FROM node WHERE id = 'session:' || session)")?
        .query_map([], |r| Ok((Agent::of_source(&r.get::<_, String>(0)?).name(), r.get(1)?)))?
        .collect::<rusqlite::Result<HashSet<(&str, String)>>>()?;
    let mut at = conn.prepare("SELECT max(CAST(value AS INTEGER)) FROM meta WHERE key = 'imported:' || ?1")?;
    Agent::ALL
        .into_iter()
        .map(|agent| {
            let sessions = sessions.iter().filter(|(name, _)| *name == agent.name()).count();
            let at = at.query_row([agent.name()], |r| r.get(0))?;
            Ok(Imported { agent, sessions, at, on: choice(conn, agent)?, found: None })
        })
        .collect()
}

pub fn sessions(conn: &Connection) -> rusqlite::Result<usize> {
    Ok(agents(conn)?.iter().map(|agent| agent.sessions).sum())
}

pub fn note(conn: &Connection, new: &mut HashSet<&'static str>) -> Res<()> {
    for agent in new.drain() {
        conn.execute("INSERT INTO meta VALUES ('imported:' || ?1, unixepoch()) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [agent])?;
    }
    Ok(())
}

/// How far each file was read stays, so nothing is stored twice, and what was imported from files that are gone stays
/// too.
pub fn forget_looks(conn: &Connection) -> Res<()> {
    // OpenCode's sessions have no size. How far their messages were read is in `offset`, like for a file.
    conn.execute("UPDATE source SET size = -1, modified = -1", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn what_cannot_be_read_is_told_in_plain_words_and_by_folder() {
        let why = |kind| super::why(&io::Error::new(kind, "made-up words of a file").into());
        assert_eq!(
            [ErrorKind::NotFound, ErrorKind::PermissionDenied, ErrorKind::InvalidData].map(why),
            [None, Some("AgentMind is not allowed to open it."), Some(DAMAGED)]
        );
        assert_eq!(super::why(&"made-up words of a file".into()), Some("AgentMind had a problem with it."));
        let graph = |error: agentmind::Error| super::why(&error.into());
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
