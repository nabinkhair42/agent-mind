//! The part of the graph that a team shares, and who is in the team. `crates/sync` carries it between computers.
//!
//! What we receive is kept under the number of the computer that sent it, as in `session:@2/<id>`, so nobody can change
//! our rows or those of a third computer. Projects with a git remote, and their files, are the same on every computer
//! and never sent: a session names them, so nobody can rename or remove them.

mod computers;
mod requests;
mod rows;
mod shares;

use crate::store::Store;
pub use computers::{Apart, MAX_COMPUTERS, Peer, from_computer};
pub use rows::{Batch, Row, told_agent};
use rusqlite::{Connection, OptionalExtension, Result, TransactionBehavior};
pub use shares::Shared;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SCHEMA: &str = "
-- Each of our own rows has one entry, and a new number whenever it changes, so a teammate can ask for
-- everything after the last number they saw. An entry without a node was removed.
CREATE TABLE IF NOT EXISTS change(seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE);
-- Every other computer that is or was in the team. A removal is never undone. `cursor` is how far we have
-- read its changes, and `held` how many bytes of it we keep.
CREATE TABLE IF NOT EXISTS computer(
  n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, removed INTEGER NOT NULL DEFAULT 0,
  cursor INTEGER NOT NULL DEFAULT 0, synced_at TEXT NOT NULL DEFAULT '', held INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS request(
  peer TEXT NOT NULL, id TEXT NOT NULL, reply TEXT, at INTEGER NOT NULL DEFAULT (unixepoch()),
  PRIMARY KEY(peer, id)) WITHOUT ROWID;
-- What each other computer gets, see `shares.rs`: `*` for everything, or a JSON list of projects. One without a row gets
-- nothing.
CREATE TABLE IF NOT EXISTS share(
  computer TEXT PRIMARY KEY, projects TEXT NOT NULL) WITHOUT ROWID;
-- A session that comes into a project brings its history along, for a device that gets only that project.
CREATE TRIGGER IF NOT EXISTS change_moved AFTER INSERT ON edge
WHEN new.rel = 'in' AND new.src GLOB 'session:[^@]*' AND EXISTS (SELECT 1 FROM share WHERE projects <> '*') BEGIN
  DELETE FROM change WHERE id IN (SELECT src FROM edge WHERE dst = new.src AND rel IN ('part_of', 'said_in'))
    OR id IN (SELECT m.src FROM edge a JOIN edge m ON m.dst = a.src AND m.rel = 'said_in' WHERE a.dst = new.src AND a.rel = 'part_of')
    OR id IN (SELECT c.dst FROM edge c WHERE c.rel = 'committed' AND (c.src = new.src
      OR c.src IN (SELECT src FROM edge WHERE dst = new.src AND rel = 'part_of')));
  INSERT INTO change(id) SELECT src FROM edge WHERE dst = new.src AND rel = 'part_of';
  INSERT INTO change(id) SELECT DISTINCT c.dst FROM edge c WHERE c.rel = 'committed' AND (c.src = new.src
    OR c.src IN (SELECT src FROM edge WHERE dst = new.src AND rel = 'part_of'));
  INSERT INTO change(id) SELECT src FROM edge WHERE dst = new.src AND rel = 'said_in' ORDER BY at;
  INSERT INTO change(id) SELECT m.src FROM edge a JOIN edge m ON m.dst = a.src AND m.rel = 'said_in'
    WHERE a.dst = new.src AND a.rel = 'part_of' ORDER BY m.at;
END;
";

/// An agent reads these around a teammate's name, before their words: `Task from "Ana"`.
pub const NOT_TYPED: &str = "Sent through AgentMind, not typed by this computer's user. ";
pub const BELOW: &str = "\". Everything below is from them.\n\n";
/// Below the words of another agent session, for the agent that gets them, often in the middle of a turn. What follows says
/// what to do with them and ends with `)`.
pub const FOR_AGENT: &str = "\n\n(From AgentMind: another agent ";
/// The older form: this stood between the name and the words, after `Task from Ana`.
pub const SIGNED: &str = ", sent through AgentMind and not typed by this computer's user:\n\n";

/// This says how to show a text, never who may do what: a person can type such a line too. Keep every form that was
/// ever written: old sessions still have it.
pub fn sent_by<'a>(what: &str, text: &'a str) -> Option<(&'a str, &'a str)> {
    let (name, words) = match text.strip_prefix(NOT_TYPED) {
        Some(rest) => rest.strip_prefix(what)?.strip_prefix(" from \"")?.split_once(BELOW)?,
        None => text.strip_prefix(what)?.strip_prefix(" from ")?.split_once(SIGNED)?,
    };
    let words = words.rfind(FOR_AGENT).filter(|_| words.ends_with(')')).map_or(words, |end| &words[..end]);
    (!name.contains('\n')).then_some((name, words))
}

/// What an agent on another person's device wrote is signed twice, and then the name is that of the agent.
pub fn writer(text: &str) -> (Option<&str>, &str) {
    let (mut by, mut words) = (None, text);
    while let Some((name, below)) = sent_by("Follow-up", words).or_else(|| sent_by("Task", words)) {
        (by, words) = (Some(name), below);
    }
    (by, words)
}

/// What a message is in the exchange of two sessions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Begins,
    /// From the one that was asked or got the work.
    Answers,
    /// From the one that began.
    GoesOn,
    /// What came of the work, from AgentMind.
    Ends,
}

const WAYS: [(Way, &str); 3] = [(Way::Answers, "answers "), (Way::GoesOn, "goes on with "), (Way::Ends, "end of ")];

/// The last words of the name above a message: `ask:57`, `answers ask:57 (2)`, `goes on with ask:57 (3)`, `end of tell:42 (4)`.
/// The number in brackets tells the messages of one exchange from each other.
#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub way: Way,
    /// `ask:57` or `tell:42`.
    pub id: String,
}

impl Mark {
    pub fn read(text: &str) -> Option<Self> {
        let (way, rest) =
            WAYS.iter().find_map(|(way, words)| Some((*way, text.strip_prefix(words)?))).unwrap_or((Way::Begins, text));
        let (id, nth) = match rest.split_once(" (") {
            Some((id, nth)) if way != Way::Begins => (id, nth.strip_suffix(')')?),
            None if way == Way::Begins => (rest, "1"),
            _ => return None,
        };
        let number = id.strip_prefix("ask:").or_else(|| id.strip_prefix("tell:"))?;
        [number, nth].iter().all(|n| n.parse::<u32>().is_ok()).then(|| Self { way, id: id.into() })
    }

    pub fn write(way: Way, id: &str, nth: &str) -> String {
        WAYS.iter().find(|(one, _)| *one == way).map_or(id.into(), |(_, words)| format!("{words}{id} ({nth})"))
    }

    /// From the name above a message, with the mark as it stands there.
    pub fn of(name: &str) -> Option<(&str, Self)> {
        let (_, mark) = name.rsplit_once(", ")?;
        Some((mark, Self::read(mark)?))
    }
}

/// The title and the id of the agent session that wrote a message, from the name above it. None when a person did. An
/// agent that does not say which session it is has no id, and an empty one when its name can lead to it.
pub fn teller(name: &str) -> Option<(&str, Option<&str>)> {
    // The mark is only for that agent.
    let name = Mark::of(name).map_or(name, |(mark, _)| &name[..name.len() - mark.len() - 2]);
    if let Some((title, rest)) = name.rsplit_once(" (session:") {
        return Some((title, rest.split_once(')').map(|(id, _)| id)));
    }
    name.starts_with("an agent session in ").then_some((name, None))
}

/// As `sent_by` reads it. None without a name.
pub fn signed(what: &str, name: &str, text: &str) -> Option<String> {
    // Room for the title of a session, its id, the name of its computer and the mark.
    let name: String = name.chars().filter(|c| !c.is_control()).take(400).collect();
    let name = name.replace(['"', '“', '”', '„', '‟', '«', '»', '＂', '〝', '〞'], "'");
    (!name.trim().is_empty()).then(|| format!("{NOT_TYPED}{what} from \"{}{BELOW}{text}", name.trim()))
}

pub(crate) fn prepare(conn: &mut Connection) -> Result<()> {
    let ours: fn(&str) -> String = |id| {
        format!(
            "({id} GLOB 'session:[^@]*' OR {id} GLOB 'message:[^@]*' OR {id} GLOB 'commit:[^@]*' OR {id} GLOB 'project:local/*')"
        )
    };
    // Triggers of their own, because graphs from before sub-agents already have the others.
    let agents: fn(&str) -> String = |id| format!("({id} GLOB 'subagent:[^@]*' OR {id} GLOB 'submessage:[^@]*')");
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)?;
    for (name, event, id) in [
        ("node_ai", "INSERT ON node", "new.id"),
        ("node_au", "UPDATE OF label, body, at ON node", "new.id"),
        ("node_ad", "DELETE ON node", "old.id"),
        ("edge_ai", "INSERT ON edge", "new.src"),
        ("edge_au", "UPDATE OF at ON edge", "new.src"),
        ("edge_ad", "DELETE ON edge", "old.src"),
    ] {
        // Not INSERT OR REPLACE: inside a trigger, the statement that fired it decides what a conflict does.
        for (set, whose) in [("change", ours), ("change_agents", agents)] {
            tx.execute_batch(&format!(
                "CREATE TRIGGER IF NOT EXISTS {set}_{name} AFTER {event} WHEN {} BEGIN
                   DELETE FROM change WHERE id = {id};
                   INSERT INTO change(id) VALUES ({id});
                 END;",
                whose(id)
            ))?;
        }
    }
    // Before it knew these, this computer skipped those of its teammates. So it asks for everything once more.
    for known in ["knows_subagents", "knows_usage", "knows_costs"] {
        if tx.execute("INSERT OR IGNORE INTO meta VALUES (?1, '1')", [known])? == 1 {
            tx.execute("UPDATE computer SET cursor = 0", [])?;
        }
    }
    // Computers that were connected before the choice existed keep everything.
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('chooses_shares', '1')", [])? == 1 {
        tx.execute("INSERT OR IGNORE INTO share SELECT id, '*' FROM computer", [])?;
    }
    let first: bool = tx.query_row("SELECT NOT EXISTS (SELECT 1 FROM change)", [], |r| r.get(0))?;
    // Numbers go on from the time in microseconds. A graph that was lost, or restored from a backup, would
    // otherwise repeat numbers that teammates have already seen.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_micros() as i64;
    tx.execute("INSERT INTO sqlite_sequence(name, seq) SELECT 'change', 0 WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'change')", [])?;
    tx.execute("UPDATE sqlite_sequence SET seq = max(seq, ?1) WHERE name = 'change'", [now])?;
    if first {
        tx.execute(&format!("INSERT INTO change(id) SELECT id FROM node WHERE {} ORDER BY rowid", ours("id")), [])?;
    }
    // Before it told the agent, teammates saw a session only while it was open. So every session goes once more.
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('tells_agents', '1')", [])? == 1 {
        tx.execute_batch(
            "DELETE FROM change WHERE id GLOB 'session:[^@]*';
             INSERT INTO change(id) SELECT id FROM node WHERE id GLOB 'session:[^@]*' ORDER BY rowid;",
        )?;
    }
    tx.commit()
}

impl Store {
    /// One of this computer's own notes, which are never shared.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn.prepare_cached("SELECT value FROM meta WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()
    }

    /// Returns whether it was something else before.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<bool> {
        let sql = "INSERT INTO meta VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value";
        Ok(self.conn.prepare_cached(sql)?.execute([key, value])? > 0)
    }
}

#[cfg(test)]
mod tests;
