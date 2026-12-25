//! The part of the graph that a team shares, and who is in the team. `crates/sync` carries it between computers.
//!
//! A computer sends only its own rows. What we receive is kept under the number of the computer that sent it,
//! as in `session:@2/<id>`, so nobody can change our rows or those of a third computer.
//! Projects with a git remote, and their files, are the same thing on every computer. They are never sent:
//! a session names them, and their label and time follow from that, so nobody can rename or remove them.

use crate::ingest::Agent;
use crate::models::Choice;
use crate::store::{LATEST_TIME, Store, index_later, index_now, put_edge, put_node};
use crate::usage;
use rusqlite::{Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params};
use std::borrow::Cow;
use std::collections::HashMap;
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
";

/// What is shared. A new kind or relation must be added here, or it stays on this computer.
/// An AgentMind that does not know it skips the whole row, so a row it knows must never get a new relation.
const KINDS: [&str; 6] = ["session", "message", "commit", "project", "subagent", "submessage"];
const LINKS: [(&str, &str, &str); 9] = [
    ("message", "said_in", "session"),
    ("session", "in", "project"),
    ("session", "edited", "file"),
    ("session", "committed", "commit"),
    ("submessage", "said_in", "subagent"),
    ("subagent", "part_of", "session"),
    ("subagent", "started_by", "subagent"),
    ("subagent", "edited", "file"),
    ("subagent", "committed", "commit"),
];
const MAX_BATCH_ROWS: usize = 2000;
const MAX_BATCH_BYTES: usize = 512 * 1024;
const MAX_ROW_BYTES: usize = 1024 * 1024;
// shortcut: a session shares only its newest links up to this size, about 2,500 files, send links apart if that is too few.
const MAX_LINK_BYTES: usize = 256 * 1024;
/// Most we keep from one computer. 126,000 messages take about 200 MB.
const MAX_HELD: i64 = 4 << 30;
/// Most computers that are known only because a member named them: so many in the team, and so many removed from it. A
/// member can make them up. One that joins with an invite always gets in, and a known one can always be removed.
pub const MAX_COMPUTERS: i64 = 1000;
/// So many requests of one computer are remembered for longer than a week.
const KEPT_REQUESTS: i64 = 1000;
const UNNAMED: &str = "Unnamed computer";
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
/// How AgentMind calls the computer it runs on, so nobody else can.
const HERE: [&str; 3] = ["This computer", "This Mac", "This PC"];

/// An agent reads these around a teammate's name, before their words: `Task from "Ana"`.
pub const NOT_TYPED: &str = "Sent through AgentMind, not typed by this computer's user. ";
pub const BELOW: &str = "\". Everything below is from them.\n\n";
/// The older form: this stood between the name and the words, after `Task from Ana`.
pub const SIGNED: &str = ", sent through AgentMind and not typed by this computer's user:\n\n";

/// The teammate who sent a "Task" or a "Follow-up", and what they wrote. This says how to show a text, never who may
/// do what: a person can type such a line too.
/// The only place that knows the sentence. Keep every form that was ever written: old sessions still have it.
pub fn sent_by<'a>(what: &str, text: &'a str) -> Option<(&'a str, &'a str)> {
    let (name, words) = match text.strip_prefix(NOT_TYPED) {
        Some(rest) => rest.strip_prefix(what)?.strip_prefix(" from \"")?.split_once(BELOW)?,
        None => text.strip_prefix(what)?.strip_prefix(" from ")?.split_once(SIGNED)?,
    };
    (!name.contains('\n')).then_some((name, words))
}

/// A node together with the edges that start at it: its id, then label, body and time, or None once it was
/// removed, then the relation, target and time of each edge.
pub type Row = (String, Option<[String; 3]>, Vec<[String; 3]>);

#[derive(Debug, Default)]
pub struct Batch {
    pub rows: Vec<Row>,
    /// Where the next batch starts.
    pub cursor: i64,
    pub more: bool,
}

/// Another computer in the team.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// When everything it had was last received; empty if never.
    pub synced_at: String,
}

/// Who broke the connection to a computer that is still in the team. It comes back without an invite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Apart {
    /// The person here, so only they can connect it again.
    Here,
    /// The person there.
    There,
}

pub(crate) fn prepare(conn: &mut Connection) -> Result<()> {
    let ours: fn(&str) -> String = |id| {
        format!("({id} GLOB 'session:[^@]*' OR {id} GLOB 'message:[^@]*' OR {id} GLOB 'commit:[^@]*' OR {id} GLOB 'project:local/*')")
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
    // Before it knew sub-agents, this computer skipped those of its teammates. So it asks for everything once more.
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('knows_subagents', '1')", [])? == 1 {
        tx.execute("UPDATE computer SET cursor = 0", [])?;
    }
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('knows_usage', '1')", [])? == 1 {
        tx.execute("UPDATE computer SET cursor = 0", [])?;
    }
    let first: bool = tx.query_row("SELECT NOT EXISTS (SELECT 1 FROM change)", [], |r| r.get(0))?;
    // Numbers go on from the time in microseconds. A graph that was lost, or restored from a backup, would
    // otherwise repeat numbers that teammates have already seen.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_micros() as i64;
    tx.execute("INSERT INTO sqlite_sequence(name, seq) SELECT 'change', 0 WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'change')", [])?;
    tx.execute("UPDATE sqlite_sequence SET seq = max(seq, ?1) WHERE name = 'change'", [now])?;
    if first {
        // A graph from before it could be shared.
        tx.execute(&format!("INSERT INTO change(id) SELECT id FROM node WHERE {} ORDER BY rowid", ours("id")), [])?;
    }
    // Before it told the agent of a session, teammates saw it only while the session was open. So every session goes once more.
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('tells_agents', '1')", [])? == 1 {
        tx.execute_batch(
            "DELETE FROM change WHERE id GLOB 'session:[^@]*';
             INSERT INTO change(id) SELECT id FROM node WHERE id GLOB 'session:[^@]*' ORDER BY rowid;",
        )?;
    }
    tx.commit()
}

impl Store {
    /// The computer a session came from: its id, its name, and the session's id there without `session:`.
    /// None for a session of this computer.
    pub fn owner(&self, session: &str) -> Result<Option<(String, String, String)>> {
        let Some((n, there)) = session.strip_prefix("session:@").and_then(|s| s.split_once('/')) else { return Ok(None) };
        let owner = n.parse().ok().and_then(|n: i64| self.computers().map(|mut all| all.remove(&n)).transpose()).transpose()?;
        Ok(owner.map(|(id, name)| (id, name, there.into())))
    }

    /// The same for anything that came from another computer, such as a sub-agent or a message: the id of that computer, and
    /// the whole id there.
    pub fn origin(&self, id: &str) -> Result<Option<(String, String)>> {
        let Some((kind, rest)) = id.split_once(":@") else { return Ok(None) };
        Ok(self.owner(&format!("session:@{rest}"))?.map(|(computer, _, there)| (computer, format!("{kind}:{there}"))))
    }

    /// Every computer that is or was in the team, by its number: its id and its name. A name that does not tell a
    /// computer from the others gets the start of its id, which nobody can choose.
    pub fn computers(&self) -> Result<HashMap<i64, (String, String)>> {
        let mut all: Vec<(i64, String, String, bool)> = self
            .conn
            .prepare_cached("SELECT c.n, c.id, coalesce(t.label, (SELECT value FROM meta WHERE key = 'name:' || c.id), ?1), c.removed FROM computer c LEFT JOIN node t ON t.id = 'teammate:@' || c.n")?
            .query_map([UNNAMED], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_>>()?;
        let mut taken: HashMap<String, usize> = HashMap::new();
        for name in all.iter().filter(|(.., removed)| !removed).map(|(_, _, name, _)| alike(name)).chain(self.my_name()?.map(|name| alike(&name))).chain(HERE.map(alike)) {
            *taken.entry(name).or_default() += 1;
        }
        for (_, id, name, removed) in &mut all {
            let others = taken.get(&alike(name)).copied().unwrap_or(0) - usize::from(!*removed);
            // Something in brackets could pass for the id of another computer.
            if others > 0 || name.contains(['(', ')', '[', ']', '{', '}', '（', '）', '［', '］']) {
                // 64 bits, so nobody finds a key that begins like another one. In fours, to compare them by eye.
                let start: Vec<char> = id.chars().take(16).collect();
                *name = format!("{name} ({})", start.chunks(4).map(String::from_iter).collect::<Vec<_>>().join(" "));
            }
        }
        Ok(all.into_iter().map(|(n, id, name, _)| (n, (id, name))).collect())
    }

    /// The other way round: the id a teammate's session has here.
    pub fn theirs(&self, computer: &str, session: &str) -> Result<String> {
        Ok(format!("session:@{}/{session}", number(&self.conn, computer)?))
    }

    /// The name teammates see for this computer, once its user has picked one.
    pub fn my_name(&self) -> Result<Option<String>> {
        self.meta("name")
    }

    pub fn set_my_name(&self, name: &str) -> Result<()> {
        self.set_meta("name", name).map(drop)
    }

    /// Everyone in the team except this computer.
    pub fn peers(&self) -> Result<Vec<Peer>> {
        let mut names = self.computers()?;
        self.conn
            .prepare_cached("SELECT n, synced_at FROM computer WHERE NOT removed ORDER BY n")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|row| row.map(|(n, synced_at): (i64, _)| names.remove(&n).map(|(id, name)| Peer { id, name, synced_at })).transpose())
            .collect()
    }

    pub fn removed(&self) -> Result<Vec<String>> {
        self.conn.prepare_cached("SELECT id FROM computer WHERE removed ORDER BY n")?.query_map([], |r| r.get(0))?.collect()
    }

    /// Changes who is in the team. A computer that was ever removed stays out, whatever arrives in whatever
    /// order, so `removed` may also name one we have not heard of yet. Returns those that were still in it.
    pub fn update_team(&mut self, added: &[String], removed: &[String]) -> Result<Vec<String>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count = "SELECT count(*) FILTER (WHERE NOT removed), count(*) FILTER (WHERE removed) FROM computer";
        let (mut members, mut gone): (i64, i64) = tx.query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let add = |id: &String| tx.prepare_cached("INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING")?.execute([id]);
        for id in added {
            // It may be called before it hears of the new key.
            tx.prepare_cached("UPDATE meta SET value = 'unheard' WHERE key = 'refused:' || ?1 AND value = 'old key'")?.execute([id])?;
            // Also all together, or naming and then removing them would make room for more.
            if members < MAX_COMPUTERS && members + gone < 2 * MAX_COMPUTERS {
                members += add(id)? as i64;
            }
        }
        let mut dropped = Vec::new();
        for id in removed {
            if gone < MAX_COMPUTERS {
                add(id)?;
            }
            if tx.prepare_cached("UPDATE computer SET removed = 1 WHERE id = ?1 AND NOT removed")?.execute([id])? > 0 {
                gone += 1;
                dropped.push(id.clone());
            }
        }
        tx.commit()?;
        Ok(dropped)
    }

    /// Takes in a computer that joined with an invite, which a person made. Whatever it refused before is over. If it is
    /// called before it has stored this one too, it refuses once more, and that must not count.
    pub fn admit(&self, id: &str) -> Result<()> {
        if !self.team()?.iter().any(|peer| peer.id == id) {
            let now = "INSERT INTO meta VALUES ('joined', strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) ON CONFLICT(key) DO UPDATE SET value = excluded.value";
            self.conn.execute(now, [])?;
        }
        self.conn.execute("INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING", [id])?;
        self.reconnect(id)?;
        // One that knew this computer until now is left as it is, because its next refusal would be a real one.
        self.conn.execute("DELETE FROM meta WHERE key = 'refused:' || ?1 AND value <> '0' AND EXISTS (SELECT 1 FROM computer WHERE id = ?1 AND synced_at = '')", [id])?;
        self.conn.execute("UPDATE meta SET value = 'unheard' WHERE key = 'refused:' || ?1 AND value <> '0'", [id]).map(drop)
    }

    /// Breaks the connection to a computer until `reconnect`. What it sent stays.
    pub fn disconnect(&self, peer: &str) -> Result<()> {
        self.set_meta(&format!("apart:{peer}"), "here").map(drop)
    }

    pub fn reconnect(&self, peer: &str) -> Result<()> {
        self.conn.execute("DELETE FROM meta WHERE key = 'apart:' || ?1", [peer]).map(drop)
    }

    /// Notes whether a computer says that the person there broke the connection. What the person here did stays.
    pub fn note_apart(&self, peer: &str, there: bool) -> Result<()> {
        let sql = if there { "INSERT OR IGNORE INTO meta VALUES ('apart:' || ?1, 'there')" } else { "DELETE FROM meta WHERE key = 'apart:' || ?1 AND value = 'there'" };
        self.conn.execute(sql, [peer]).map(drop)
    }

    pub fn apart(&self, peer: &str) -> Result<Option<Apart>> {
        Ok(self.meta(&format!("apart:{peer}"))?.map(|who| if who == "here" { Apart::Here } else { Apart::There }))
    }

    pub fn name_peer(&mut self, peer: &str, name: &str) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        put_node(&tx, &format!("teammate:@{}", number(&tx, peer)?), "teammate", name, "", "")?;
        tx.commit()
    }

    /// What a computer calls itself. None until the two have met.
    pub fn given_name(&self, peer: &str) -> Result<Option<String>> {
        let sql = "SELECT t.label FROM computer c JOIN node t ON t.id = 'teammate:@' || c.n WHERE c.id = ?1";
        self.conn.prepare_cached(sql)?.query_row([peer], |r| r.get(0)).optional()
    }

    /// What another computer calls it. Nobody has confirmed this name, so it only shows until the computer gives its own.
    pub fn hint_name(&self, peer: &str, name: &str) -> Result<()> {
        self.set_meta(&format!("name:{peer}"), name).map(drop)
    }

    /// One of this computer's own notes, which are never shared.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn.prepare_cached("SELECT value FROM meta WHERE key = ?1")?.query_row([key], |r| r.get(0)).optional()
    }

    /// Returns whether it was something else before.
    pub fn set_meta(&self, key: &str, value: &str) -> Result<bool> {
        let sql = "INSERT INTO meta VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value";
        Ok(self.conn.prepare_cached(sql)?.execute([key, value])? > 0)
    }

    /// Notes whether a computer still knows this one. Returns whether that is another answer than before.
    pub fn note_refusal(&self, peer: &str, refused: bool) -> Result<bool> {
        let key = format!("refused:{peer}");
        let first = self.meta(&key)?.is_none();
        Ok(self.set_meta(&key, if refused { "1" } else { "0" })? && (refused || !first))
    }

    /// Notes that this computer has a new key, so that nobody has refused it yet. Those that refused the old one stay out
    /// until somebody in the team names them.
    pub fn note_new_key(&self) -> Result<()> {
        self.conn.execute("UPDATE meta SET value = 'old key' WHERE key GLOB 'refused:*' AND value = '1'", []).map(drop)
    }

    /// Notes that a computer does not know this one. It has only not heard of it yet, if the two never talked, or not since
    /// this one has a new key. The next `note_refusal` ends that.
    pub fn note_unknown(&self, peer: &str) -> Result<()> {
        let key = format!("refused:{peer}");
        let unheard = match self.meta(&key)? {
            Some(note) => note == "unheard",
            None => !self.peers()?.iter().any(|other| other.id == peer && !other.synced_at.is_empty()),
        };
        self.set_meta(&key, if unheard { "unheard" } else { "1" }).map(drop)
    }

    /// Those of `peers` that are in one team with this computer: they are counted, and the others hear of them. Not those
    /// that refused this one, nor those that it only heard of and that answered that they do not know it. Both stay on the
    /// list of a computer that was removed, and must not come along into its next team.
    pub fn team(&self) -> Result<Vec<Peer>> {
        let mut team = self.peers()?;
        let mut notes = self.conn.prepare_cached("SELECT substr(key, 9), value FROM meta WHERE key GLOB 'refused:*'")?;
        let notes: HashMap<String, String> = notes.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
        team.retain(|peer| match notes.get(&peer.id).map(String::as_str) {
            Some("1" | "old key") => false,
            Some("unheard") => !peer.synced_at.is_empty(),
            _ => true,
        });
        Ok(team)
    }

    /// How many computers are in this one's `team`, without itself and `except`.
    pub fn teammates(&self, except: &str) -> Result<usize> {
        Ok(self.team()?.iter().filter(|peer| peer.id != except).count())
    }

    /// Those that refused this computer, while somebody new has joined it since they last synced. They get nothing any
    /// more, or a removed computer would show its former team what it does with the next one. An invite ends that.
    pub fn former(&self) -> Result<Vec<String>> {
        let sql = "SELECT id FROM computer c JOIN meta m ON m.key = 'refused:' || c.id
                   WHERE NOT removed AND (m.value = 'old key' OR m.value = '1' AND c.synced_at <= (SELECT value FROM meta WHERE key = 'joined'))";
        self.conn.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect()
    }

    /// The number of `teammates` when the team of the computer `inviter` is another one, and 0 when this one is in it.
    pub fn other_team(&self, inviter: &str) -> Result<usize> {
        let met = self.peers()?.iter().any(|peer| peer.id == inviter && !peer.synced_at.is_empty());
        if met && !self.refused_by(inviter)? { Ok(0) } else { self.teammates(inviter) }
    }

    /// Whether this computer can only connect again with a new key: one that it removed shuts out the present key too, as
    /// far as this one knows. Never while somebody in its team counts on that key.
    pub fn needs_new_key(&self) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM computer c JOIN meta m ON m.key = 'refused:' || c.id WHERE c.removed AND m.value = '1')";
        Ok(self.teammates("")? == 0 && self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// Whether a computer removed this one from the team, as far as this one knows.
    pub fn refused_by(&self, peer: &str) -> Result<bool> {
        Ok(matches!(self.meta(&format!("refused:{peer}"))?.as_deref(), Some("1" | "old key")))
    }

    /// Where to resume reading a peer. Fails for a computer that is not in the team.
    pub fn cursor(&self, peer: &str) -> Result<i64> {
        self.conn.query_row("SELECT cursor FROM computer WHERE id = ?1 AND NOT removed", [peer], |r| r.get(0))
    }

    /// Like `cursor`, but goes back to rows whose time was too far ahead when they came. Once that time is here, they are
    /// read again and get it. Not sooner, or they would stand above the real work until then.
    pub fn resume(&mut self, peer: &str) -> Result<i64> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = format!("ahead:{}", number(&tx, peer)?);
        let passed = format!("SELECT substr(value, 1, instr(value, ' ') - 1) FROM meta WHERE key = ?1 AND substr(value, instr(value, ' ') + 1) <= {NOW}");
        if let Some(from) = tx.query_row(&passed, [&key], |r| r.get::<_, String>(0)).optional()? {
            tx.execute("UPDATE computer SET cursor = min(cursor, CAST(?2 AS INTEGER)) WHERE id = ?1", [peer, &from])?;
            tx.execute("DELETE FROM meta WHERE key = ?1", [&key])?;
        }
        tx.commit()?;
        self.cursor(peer)
    }

    /// The next batch of our own rows.
    pub fn changes(&mut self, after: i64) -> Result<Batch> {
        let tx = self.conn.transaction()?;
        let last: i64 = tx.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0))?;
        let mut out = Batch { cursor: last.max(after), ..Batch::default() };
        let mut stmt = tx.prepare_cached("SELECT seq, id FROM change WHERE seq > ?1 ORDER BY seq")?;
        let mut found = stmt.query([after])?;
        let (mut bytes, mut count) = (0, 0);
        while let Some(r) = found.next()? {
            let mut row = read_row(&tx, &r.get::<_, String>(1)?)?;
            tell_agent(&tx, &mut row)?;
            bytes += size(&row);
            count += 1;
            // The peer would skip anything else.
            if valid(&row) {
                out.rows.push(row);
            }
            if bytes >= MAX_BATCH_BYTES || count >= MAX_BATCH_ROWS {
                (out.cursor, out.more) = (r.get(0)?, true);
                break;
            }
        }
        Ok(out)
    }

    /// Stores a batch of a peer's own rows together with how far we got, so a cut connection loses nothing.
    /// `peer` must come from the connection, because it decides whose rows these are.
    pub fn apply(&mut self, peer: &str, batch: &Batch) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = number(&tx, peer)?;
        let (now, limit): (String, String) =
            tx.query_row(&format!("SELECT {NOW}, {LATEST_TIME}"), [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let (mut grown, mut ahead) = (0, String::new());
        index_later(&tx)?;
        for row in batch.rows.iter().filter(|row| valid(row)) {
            let mut row = Cow::Borrowed(row);
            let latest = times(&row).max().unwrap_or_default();
            // One of the two clocks is wrong. As something that happens now, it does not stay the newest for good.
            if latest >= limit.as_str() {
                ahead = ahead.max(latest.into());
                let (_, text, links) = row.to_mut();
                let times = text.iter_mut().map(|[_, _, at]| at).chain(links.iter_mut().map(|[_, _, at]| at));
                times.filter(|at| **at >= limit).for_each(|at| at.clone_from(&now));
            }
            grown += store_row(&tx, n, &row)?;
        }
        if !ahead.is_empty() {
            tx.execute(
                "INSERT INTO meta SELECT 'ahead:' || n, cursor || ' ' || ?2 FROM computer WHERE n = ?1
                 ON CONFLICT(key) DO UPDATE SET value = substr(value, 1, instr(value, ' ')) || max(substr(value, instr(value, ' ') + 1), ?2)",
                params![n, ahead],
            )?;
        }
        index_now(&tx)?;
        let held: i64 = tx.query_row(
            "UPDATE computer SET held = held + ?2, cursor = ?3, synced_at = iif(?4, synced_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             WHERE n = ?1 RETURNING held",
            params![n, grown, batch.cursor, batch.more],
            |r| r.get(0),
        )?;
        if held > MAX_HELD {
            return Err("it has sent more than the 4 GB that AgentMind keeps from one computer".into());
        }
        Ok(tx.commit()?)
    }

    /// Records a request before it is carried out. Returns the earlier reply if it was already seen,
    /// which is empty when we stopped before knowing the outcome.
    pub fn begin_request(&self, peer: &str, id: &str) -> Result<Option<String>> {
        // A clock that was behind when a request came makes it look old once it is put right, so few are never forgotten.
        let old = "DELETE FROM request WHERE peer = ?1 AND at < unixepoch() - 7 * 86400 AND (SELECT count(*) FROM request WHERE peer = ?1) > ?2";
        self.conn.execute(old, params![peer, KEPT_REQUESTS])?;
        if self.conn.execute("INSERT OR IGNORE INTO request(peer, id) VALUES (?1, ?2)", [peer, id])? == 1 {
            return Ok(None);
        }
        self.conn
            .query_row("SELECT coalesce(reply, '') FROM request WHERE peer = ?1 AND id = ?2", [peer, id], |r| r.get(0))
            .map(Some)
    }

    /// The reply to an earlier request of a peer. None when it has none, or is forgotten.
    pub fn reply(&self, peer: &str, id: &str) -> Result<Option<String>> {
        let sql = "SELECT reply FROM request WHERE peer = ?1 AND id = ?2 AND reply IS NOT NULL";
        self.conn.prepare_cached(sql)?.query_row([peer, id], |r| r.get(0)).optional()
    }

    /// Saves the reply for a repeat of the same request, or forgets a failed one so it can be tried again.
    pub fn end_request(&self, peer: &str, id: &str, reply: Option<&str>) -> Result<()> {
        match reply {
            Some(reply) => self.conn.execute("UPDATE request SET reply = ?3 WHERE peer = ?1 AND id = ?2", [peer, id, reply])?,
            None => self.conn.execute("DELETE FROM request WHERE peer = ?1 AND id = ?2", [peer, id])?,
        };
        Ok(())
    }

    /// How many requests of a peer were carried out in the last week.
    pub fn requests(&self, peer: &str) -> Result<i64> {
        self.conn.query_row("SELECT count(*) FROM request WHERE peer = ?1 AND at >= unixepoch() - 7 * 86400", [peer], |r| r.get(0))
    }
}

/// The number of the computer a session came from, for `Store::computers`. None for a session of this computer.
pub fn from_computer(session: &str) -> Option<i64> {
    session.strip_prefix("session:@")?.split_once('/')?.0.parse().ok()
}

/// The number of a computer that is in the team.
fn number(tx: &Connection, peer: &str) -> Result<i64> {
    tx.query_row("SELECT n FROM computer WHERE id = ?1 AND NOT removed", [peer], |r| r.get(0))
}

/// A row with the ids it has here.
fn read_row(tx: &Transaction, id: &str) -> Result<Row> {
    let text = tx
        .prepare_cached("SELECT label, body, at FROM node WHERE id = ?1")?
        .query_row([id], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))
        .optional()?;
    let (mut links, mut bytes) = (Vec::new(), 0);
    let mut stmt = tx.prepare_cached("SELECT rel, dst, at FROM edge WHERE src = ?1 AND rel <> 'from' ORDER BY at DESC")?;
    let mut found = stmt.query([id])?;
    while let Some(r) = found.next()?.filter(|_| text.is_some()) {
        let link: [String; 3] = [r.get(0)?, r.get(1)?, r.get(2)?];
        bytes += link.iter().map(String::len).sum::<usize>();
        if bytes > MAX_LINK_BYTES {
            break;
        }
        links.push(link);
    }
    Ok((id.into(), text, links))
}

/// Which agent a session has. Only the name of its transcript says that, and that stays here, so it goes along as the third
/// line of the session's body, after the model and the effort. The lines after it say how many tokens it used.
fn tell_agent(tx: &Transaction, (id, text, _): &mut Row) -> Result<()> {
    let (Some(session), Some([_, body, _])) = (id.strip_prefix("session:"), text) else { return Ok(()) };
    let path: Option<String> = tx.prepare_cached("SELECT path FROM source WHERE session = ?1 LIMIT 1")?.query_row([session], |r| r.get(0)).optional()?;
    if let Some(path) = path {
        let Choice { model, effort } = Choice::from_body(body);
        let mut lines = vec![model.unwrap_or_default(), effort.unwrap_or_default(), Agent::of_source(&path).name().into()];
        lines.extend(usage::tell(tx, id)?);
        *body = lines.join("\n");
    }
    Ok(())
}

/// The agent of a teammate's session, as `tell_agent` wrote it. None from an older AgentMind.
pub fn told_agent(body: &str) -> Option<Agent> {
    body.split('\n').nth(2).and_then(Agent::named)
}

/// Replaces what we had of this row. Returns by how many bytes the graph grew.
fn store_row(tx: &Transaction, n: i64, row: &Row) -> Result<i64> {
    let (id, kind) = (stored_id(n, &row.0), kind_of(&row.0));
    let old = read_row(tx, &id)?;
    let mut counted = 0;
    tx.prepare_cached("DELETE FROM edge WHERE src = ?1")?.execute([&id])?;
    if let Some([label, body, at]) = &row.1 {
        let mut body = body.clone();
        if kind == "session" {
            let end = body.match_indices('\n').nth(2).map_or(body.len(), |(end, _)| end);
            let told = body.split_off(end);
            counted = usage::hear(tx, &id, told_agent(&body), told.lines())?;
        }
        put_node(tx, &id, kind, label, &body, at)?;
        // `put_node` keeps the later time, but the owner knows best. Without a time from the owner, the one we have stays.
        tx.prepare_cached("UPDATE node SET at = ?2 WHERE id = ?1 AND at <> ?2 AND ?2 <> ''")?.execute([&id, at])?;
        if kind == "session" {
            put_edge(tx, &id, "from", &format!("teammate:@{n}"), "")?;
        }
    } else {
        tx.prepare_cached("DELETE FROM node WHERE id = ?1")?.execute([&id])?;
        if kind == "session" {
            counted = usage::hear(tx, &id, None, [].into_iter())?;
        }
    }
    for [rel, target, at] in &row.2 {
        let stored = stored_id(n, target);
        let had = || old.2.iter().find(|[r, t, _]| r == rel && *t == stored).map_or(at, |[_, _, at]| at);
        let at = if at.is_empty() { had() } else { at };
        if let Some(label) = label_of(target) {
            put_node(tx, &stored, kind_of(target), label, "", at)?;
        }
        put_edge(tx, &id, rel, &stored, at)?;
    }
    // Projects and files that no session names any more.
    for [_, target, _] in old.2.iter().filter(|[_, target, _]| label_of(target).is_some()) {
        tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?.execute([target])?;
    }
    Ok(size(&read_row(tx, &id)?) as i64 - size(&old) as i64 + 200 * counted)
}

/// What makes two names look the same.
fn alike(name: &str) -> String {
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    if letters.is_empty() { name.into() } else { letters }
}

fn times((_, text, links): &Row) -> impl Iterator<Item = &str> {
    text.iter().map(|[_, _, at]| at.as_str()).chain(links.iter().map(|[_, _, at]| at.as_str()))
}

fn valid(row: &Row) -> bool {
    let (id, text, links) = row;
    let kind = kind_of(id);
    let time = |at: &str| at.is_empty() || (at.len() <= 40 && at.is_ascii() && at.as_bytes()[0].is_ascii_digit());
    KINDS.contains(&kind)
        && !is_shared(id)
        && size(row) <= MAX_ROW_BYTES
        && (text.is_some() || links.is_empty())
        && times(row).all(time)
        && links.iter().all(|[rel, target, _]| LINKS.contains(&(kind, rel, kind_of(target))))
}

/// Bytes, with some room for what the tables and their indexes add. Nothing is kept of a removed row.
fn size((id, text, links): &Row) -> usize {
    let Some(text) = text else { return 0 };
    let bytes = |parts: &[String; 3]| parts.iter().map(String::len).sum::<usize>();
    200 + id.len() + bytes(text) + links.iter().map(|link| 100 + 2 * bytes(link)).sum::<usize>()
}

/// The kind an id claims to be: ids look like `session:<uuid>`.
fn kind_of(id: &str) -> &str {
    id.split_once(':').map_or("", |(kind, _)| kind)
}

/// Whether this id means the same thing on every computer.
fn is_shared(id: &str) -> bool {
    ["project:", "file:"].iter().any(|kind| id.strip_prefix(kind).is_some_and(|name| !name.starts_with("local/") && !name.starts_with('@')))
}

fn stored_id(n: i64, id: &str) -> String {
    match id.split_once(':') {
        Some((kind, name)) if !is_shared(id) => format!("{kind}:@{n}/{name}"),
        _ => id.into(),
    }
}

/// The label of a shared project or of any file, which is part of its id: `file:<project>:<path>`.
fn label_of(id: &str) -> Option<&str> {
    match id.split_once(':')? {
        ("file", name) => name.split_once(':').map(|(_, path)| path),
        ("project", name) if is_shared(id) => Some(name),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const AT: &str = "2026-01-01T00:00:00.000Z";

    fn store() -> Store {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        store.update_team(&["a", "b", "eve"].map(String::from), &[]).unwrap();
        store
    }

    fn write(store: &mut Store, text: &str, at: &str) {
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, "project:host/shop", "project", "host/shop", "", at).unwrap();
        put_node(&tx, "project:local/1", "project", "local/notes", "", at).unwrap();
        put_node(&tx, "file:host/shop:src/a.rs", "file", "src/a.rs", "", at).unwrap();
        put_node(&tx, "session:s", "session", "Title", "", at).unwrap();
        put_node(&tx, "message:s:1", "message", "user", text, at).unwrap();
        for (src, rel, dst) in [
            ("session:s", "in", "project:host/shop"),
            ("session:s", "in", "project:local/1"),
            ("session:s", "edited", "file:host/shop:src/a.rs"),
            ("message:s:1", "said_in", "session:s"),
        ] {
            put_edge(&tx, src, rel, dst, at).unwrap();
        }
        tx.commit().unwrap();
    }

    fn pull(from: &mut Store, name: &str, to: &mut Store) -> usize {
        let batch = from.changes(to.cursor(name).unwrap()).unwrap();
        assert!(!batch.more);
        to.apply(name, &batch).unwrap();
        batch.rows.len()
    }

    fn all(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_>>().unwrap()
    }

    const EVERYTHING: &str = "SELECT id || ' ' || label || ' ' || body || ' ' || at FROM node UNION ALL SELECT src || ' ' || rel || ' ' || dst || ' ' || at FROM edge ORDER BY 1";

    fn row(id: &str, text: Option<[&str; 3]>, links: &[[&str; 3]]) -> Row {
        (id.into(), text.map(|t| t.map(String::from)), links.iter().map(|l| l.map(String::from)).collect())
    }

    #[test]
    fn a_graph_from_before_teams_is_shared_too() {
        let path = std::env::temp_dir().join(format!("agentmind-team-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut old = Store::open(&path).unwrap();
        write(&mut old, "hello", AT);
        old.conn.execute_batch("DELETE FROM change").unwrap();
        drop(old);
        let mut new = Store::open(&path).unwrap();
        assert_eq!(new.changes(0).unwrap().rows.len(), 3, "the session, its message and the project without a remote");
        drop(new);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn changes_and_removals_replace_what_a_teammate_has() {
        let (mut a, mut b) = (store(), store());
        write(&mut a, "before", "2026-01-05");
        write(&mut b, "mine", AT);
        let mine = all(&b, EVERYTHING);
        assert_eq!((pull(&mut a, "a", &mut b), pull(&mut a, "a", &mut b)), (3, 0), "nothing is sent twice");
        assert_eq!(all(&b, "SELECT label FROM node WHERE id GLOB '*:@*' ORDER BY id"), ["user", "local/notes", "Title"]);
        assert_eq!(b.owner("session:@1/s").unwrap(), Some(("a".into(), format!("{UNNAMED} (a)"), "s".into())));
        assert_eq!(b.owner("session:s").unwrap(), None);
        assert_eq!(b.changes(0).unwrap().rows.len(), 3, "a computer does not pass on what others wrote");
        assert!(b.conn.query_row("SELECT held FROM computer WHERE id = 'a'", [], |r| r.get::<_, i64>(0)).unwrap() > 600);

        // A transcript was rewritten, and the message now has other words and an older time.
        a.conn.execute_batch("DELETE FROM edge; DELETE FROM node;").unwrap();
        write(&mut a, "after", AT);
        pull(&mut a, "a", &mut b);
        assert_eq!(all(&b, "SELECT body || at FROM node WHERE id = 'message:@1/s:1'"), [format!("after{AT}")]);
        a.conn.execute_batch("DELETE FROM edge; DELETE FROM node;").unwrap();
        pull(&mut a, "a", &mut b);
        assert_eq!(all(&b, EVERYTHING).len(), mine.len());
        assert_eq!(all(&b, "SELECT held || '' FROM computer WHERE id = 'a'"), ["0"]);
        b.conn.execute("INSERT INTO node_fts(node_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
    }

    #[test]
    fn a_teammate_knows_the_agent_of_a_finished_session() {
        let (mut a, mut b) = (store(), store());
        write(&mut a, "hello", AT);
        a.conn.execute_batch("UPDATE node SET body = 'gpt-6-sol' WHERE id = 'session:s'; INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('C:\\x\\rollout-1.jsonl', 0, 's', '', '', 0)").unwrap();
        pull(&mut a, "a", &mut b);
        let body = all(&b, "SELECT body FROM node WHERE id = 'session:@1/s'").remove(0);
        assert_eq!((told_agent(&body), Choice::from_body(&body).model.as_deref()), (Some(Agent::Codex), Some("gpt-6-sol")));
        assert_eq!(all(&a, "SELECT body FROM node WHERE id = 'session:s'"), ["gpt-6-sol"]);
        // A graph whose sessions were already sent without it sends them once more, and only once.
        let sent = a.changes(0).unwrap().cursor;
        a.conn.execute_batch("DELETE FROM meta WHERE key = 'tells_agents'").unwrap();
        prepare(&mut a.conn).unwrap();
        assert_eq!(a.changes(sent).unwrap().rows.len(), 1);
        let sent = a.changes(0).unwrap().cursor;
        prepare(&mut a.conn).unwrap();
        assert!(a.changes(sent).unwrap().rows.is_empty());
        assert_eq!([told_agent("gpt-6-sol\nhigh"), told_agent("\n\nsomething")], [None, None]);
    }

    #[test]
    fn subagents_reach_a_teammate_and_an_older_one_skips_them() {
        let (mut a, mut b) = (store(), store());
        write(&mut a, "hello", AT);
        let tx = a.conn.transaction().unwrap();
        put_node(&tx, "subagent:s/one", "subagent", "Find the cart", "0\nExplore", AT).unwrap();
        put_node(&tx, "subagent:s/two", "subagent", "Check it", "ended\n", AT).unwrap();
        put_node(&tx, "submessage:s/one:1", "submessage", "user", "look here", AT).unwrap();
        for (src, rel, dst) in [
            ("subagent:s/one", "part_of", "session:s"),
            ("subagent:s/two", "part_of", "session:s"),
            ("subagent:s/two", "started_by", "subagent:s/one"),
            ("subagent:s/one", "edited", "file:host/shop:src/a.rs"),
            ("submessage:s/one:1", "said_in", "subagent:s/one"),
        ] {
            put_edge(&tx, src, rel, dst, AT).unwrap();
        }
        tx.commit().unwrap();
        // What a version without them accepts, which decides row by row.
        let known = ["session", "message", "commit", "project"];
        let batch = a.changes(0).unwrap();
        let (old, new): (Vec<_>, Vec<_>) = batch.rows.iter().partition(|row| known.contains(&kind_of(&row.0)));
        assert_eq!((old.len(), new.len()), (3, 3));
        assert!(old.iter().flat_map(|row| &row.2).all(|[_, target, _]| !target.starts_with("sub")), "it still knows every link of these");

        pull(&mut a, "a", &mut b);
        let links = all(&b, "SELECT src || ' ' || rel || ' ' || dst FROM edge WHERE src GLOB 'sub*' ORDER BY 1");
        assert_eq!(links, [
            "subagent:@1/s/one edited file:host/shop:src/a.rs",
            "subagent:@1/s/one part_of session:@1/s",
            "subagent:@1/s/two part_of session:@1/s",
            "subagent:@1/s/two started_by subagent:@1/s/one",
            "submessage:@1/s/one:1 said_in subagent:@1/s/one",
        ]);
        assert!(b.changes(0).unwrap().rows.is_empty(), "a computer does not pass on what others wrote");
        assert!(b.search("look", "").unwrap().contains("Nothing found"));
    }

    #[test]
    fn all_computers_at_once_are_the_same_as_one_by_one() {
        let mut b = store();
        b.name_peer("a", "Desk").unwrap();
        b.update_team(&[], &["eve".into()]).unwrap();
        let all = b.computers().unwrap();
        for session in ["session:s", "session:@1/s", "session:@2/s", "session:@3/s", "session:@9/s", "session:@x/s", "session:@1"] {
            let one = b.owner(session).unwrap().map(|(id, name, _)| (id, name));
            assert_eq!(from_computer(session).and_then(|n| all.get(&n)).cloned(), one, "{session}");
        }
        assert_eq!(all[&1], ("a".into(), "Desk".into()));
    }

    #[test]
    fn a_computer_that_does_not_know_this_one_is_no_teammate() {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        for id in ["met", "refused", "unheard", "unknown"] {
            s.admit(id).unwrap();
        }
        s.conn.execute("UPDATE computer SET synced_at = 'now' WHERE id IN ('met', 'refused')", []).unwrap();
        assert_eq!((s.teammates("").unwrap(), s.teammates("met").unwrap()), (4, 3));
        s.note_refusal("refused", true).unwrap();
        s.note_unknown("unheard").unwrap();
        assert_eq!((s.teammates("").unwrap(), s.refused_by("unheard").unwrap()), (2, false));
        assert_eq!((s.other_team("met").unwrap(), s.other_team("refused").unwrap(), s.other_team("new").unwrap()), (0, 2, 2));
        // They met after all.
        s.conn.execute("UPDATE computer SET synced_at = 'now' WHERE id = 'unheard'", []).unwrap();
        assert_eq!(s.teammates("").unwrap(), 3);
        s.conn.execute("UPDATE computer SET synced_at = '' WHERE id = 'unheard'", []).unwrap();
        s.note_refusal("unheard", false).unwrap();
        assert_eq!(s.teammates("").unwrap(), 3);
    }

    #[test]
    fn a_refusal_counts_unless_it_comes_just_after_an_invite_ended_an_earlier_one() {
        let s = Store::open(std::path::Path::new(":memory:")).unwrap();
        s.admit("ben").unwrap();
        s.conn.execute("UPDATE computer SET synced_at = 'now'", []).unwrap();
        let refuses = || {
            s.note_unknown("ben").unwrap();
            s.refused_by("ben").unwrap()
        };
        assert!(refuses());
        // He is called before he has stored this computer.
        s.admit("ben").unwrap();
        assert!(!refuses() && s.teammates("").unwrap() == 1);
        // They talk. A second invite between them changes nothing, so a removal right after it counts.
        s.note_refusal("ben", false).unwrap();
        s.admit("ben").unwrap();
        assert!(refuses() && s.teammates("").unwrap() == 0);
    }

    #[test]
    fn a_former_team_stays_out_until_somebody_vouches_for_it() {
        let mut s = Store::open(std::path::Path::new(":memory:")).unwrap();
        let team = |s: &Store| s.team().unwrap().into_iter().map(|peer| peer.id).collect::<Vec<_>>();
        for id in ["ben", "bob", "off", "new"] {
            s.admit(id).unwrap();
        }
        let synced = |s: &Store, at: &str| s.conn.execute("UPDATE computer SET synced_at = ?1 WHERE id IN ('ben', 'bob', 'off')", [at]).unwrap();
        synced(&s, "9999");
        s.note_unknown("ben").unwrap();
        s.note_unknown("bob").unwrap();
        assert_eq!(team(&s), ["off", "new"], "one that is off or never synced still counts");
        assert!(s.former().unwrap().is_empty(), "nobody new came, so perhaps they only lost their graph");
        synced(&s, "2000");
        s.admit("off").unwrap();
        assert_eq!(s.former().unwrap(), ["ben", "bob"]);
        // Somebody who names them changes nothing while this computer has the key that they refused.
        s.update_team(&["ben".into(), "bob".into()], &[]).unwrap();
        assert_eq!((s.former().unwrap().len(), team(&s).len()), (2, 2));
        s.note_new_key().unwrap();
        assert!(s.former().unwrap().len() == 2 && s.refused_by("bob").unwrap());
        s.update_team(&["bob".into()], &[]).unwrap();
        s.note_unknown("bob").unwrap();
        assert_eq!((s.former().unwrap(), team(&s)), (vec!["ben".into()], ["bob", "off", "new"].map(String::from).to_vec()));
        // An invite is a decision of a person.
        s.admit("ben").unwrap();
        assert!(s.former().unwrap().is_empty() && team(&s).len() == 4);
        assert!(s.removed().unwrap().is_empty());
    }

    #[test]
    fn a_new_key_is_needed_only_without_a_team_and_after_two_removed_each_other() {
        let mut s = Store::open(std::path::Path::new(":memory:")).unwrap();
        s.admit("ben").unwrap();
        s.update_team(&[], &["ben".into()]).unwrap();
        assert!(!s.needs_new_key().unwrap(), "he may still know this one");
        s.note_refusal("ben", true).unwrap();
        assert!(s.needs_new_key().unwrap());
        s.admit("amy").unwrap();
        assert!(!s.needs_new_key().unwrap(), "amy knows only the present key");
        s.update_team(&[], &["amy".into()]).unwrap();
        assert!(s.needs_new_key().unwrap());
        s.note_new_key().unwrap();
        assert!(!s.needs_new_key().unwrap(), "once is enough");
    }

    #[test]
    fn a_graph_that_was_lost_counts_on() {
        let (mut a, mut b) = (store(), store());
        write(&mut a, "first", AT);
        pull(&mut a, "a", &mut b);
        std::thread::sleep(Duration::from_millis(5));
        let mut a = store();
        write(&mut a, "read again", AT);
        assert_eq!(pull(&mut a, "a", &mut b), 3);
        assert_eq!(all(&b, "SELECT body FROM node WHERE kind = 'message'"), ["read again"]);
    }

    #[test]
    fn a_teammate_can_only_write_its_own_rows() {
        let (mut a, mut b) = (store(), store());
        write(&mut a, "words", AT);
        write(&mut b, "mine", AT);
        pull(&mut a, "a", &mut b);
        let before = all(&b, EVERYTHING);
        let long = "x".repeat(MAX_ROW_BYTES);
        let rows = vec![
            // Not allowed at all.
            row("project:host/shop", Some(["renamed", "", AT]), &[]),
            row("project:host/shop", None, &[]),
            row("file:host/shop:src/a.rs", None, &[]),
            row("teammate:@1", Some(["ana", "", AT]), &[]),
            row("source:x", Some(["", "", ""]), &[]),
            row("session:time", Some(["", "", "~forever"]), &[]),
            row("session:long", Some(["", &long, ""]), &[]),
            row("session:link", Some(["", "", AT]), &[["owns", "project:host/shop", AT]]),
            row("session:link", Some(["", "", AT]), &[["from", "teammate:@1", AT]]),
            // Allowed, but kept as its own.
            row("session:s", Some(["forged", "", AT]), &[["in", "project:host/shop", AT], ["in", "project:@1/local/1", AT]]),
            row("message:@1/s:1", Some(["user", "forged", AT]), &[["said_in", "session:@1/s", AT]]),
            row("message:s:1", None, &[]),
        ];
        b.apply("eve", &Batch { rows, cursor: 1, more: false }).unwrap();
        let after = all(&b, EVERYTHING);
        assert!(before.iter().all(|line| after.contains(line)), "{after:#?}");
        let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
        assert_eq!(new.len(), 6, "{new:#?}");
        assert!(new.iter().all(|line| line.split(' ').next().unwrap().contains(":@3/")), "{new:#?}");
        assert_eq!(b.owner("session:@1/s").unwrap().unwrap().0, "a");
        assert_eq!(b.changes(0).unwrap().rows.len(), 3);
    }

    #[test]
    fn work_from_a_computer_with_another_clock_is_kept_and_put_right() {
        let mut b = store();
        let day = |b: &Store, days: &str| -> String {
            b.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [days], |r| r.get(0)).unwrap()
        };
        let (now, ahead) = (day(&b, "0 days"), day(&b, "2 days"));
        let batch = |from: &str| Batch {
            rows: vec![row("session:new", Some(["", "", from]), &[["in", "project:host/shop", from]])],
            cursor: 50,
            more: false,
        };
        b.apply("a", &Batch { cursor: 20, ..Batch::default() }).unwrap();
        b.apply("a", &batch(&ahead)).unwrap();
        let kept = |b: &Store| all(b, "SELECT at FROM node WHERE kind IN ('session', 'project') UNION ALL SELECT at FROM edge WHERE rel = 'in'");
        assert!(kept(&b).len() == 3 && kept(&b).iter().all(|at| *at >= now && *at < day(&b, "1 second")), "{:?}", kept(&b));
        assert_eq!((b.resume("a").unwrap(), b.resume("eve").unwrap()), (50, 0));

        // Time passes until that day is here.
        b.conn.execute("UPDATE meta SET value = replace(value, ?1, ?2) WHERE key = 'ahead:1'", [&ahead, &now]).unwrap();
        assert_eq!((b.resume("a").unwrap(), b.resume("a").unwrap()), (20, 20), "it is read again");
        b.apply("a", &batch(AT)).unwrap();
        assert_eq!(all(&b, "SELECT at FROM node WHERE kind = 'session'"), [AT], "the owner's time counts");
        assert_eq!(b.resume("a").unwrap(), 50);

        // Nothing is read again before its time, not even when it is less than a day ahead by then.
        b.apply("a", &batch(&ahead)).unwrap();
        let soon = day(&b, "1 hour");
        b.conn.execute("UPDATE meta SET value = replace(value, ?1, ?2) WHERE key = 'ahead:1'", [&ahead, &soon]).unwrap();
        assert_eq!(b.resume("a").unwrap(), 50);
        // The owner took the wrong time out and has none. The time it came here stays.
        let came = kept(&b);
        b.apply("a", &batch("")).unwrap();
        assert_eq!(kept(&b), came);
    }

    #[test]
    fn a_name_that_is_taken_shows_whose_it_is() {
        let mut b = store();
        b.update_team(&["0123456789".into()], &[]).unwrap();
        b.set_my_name("Desk").unwrap();
        for (id, name) in [("a", "Ana"), ("b", "Ben"), ("eve", "Ana (a)"), ("0123456789", "Studio")] {
            b.name_peer(id, name).unwrap();
        }
        let names = |b: &Store| b.peers().unwrap().into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(&b), ["Ana", "Ben", "Ana (a) (eve)", "Studio"]);
        b.name_peer("0123456789", "\u{200d}ANA ").unwrap();
        b.name_peer("b", "desk").unwrap();
        assert_eq!(names(&b), ["Ana (a)", "desk (b)", "Ana (a) (eve)", "\u{200d}ANA  (0123 4567 89)"]);
        assert_eq!(b.owner("session:@4/x").unwrap().unwrap().1, "\u{200d}ANA  (0123 4567 89)");
        for name in ["this computer", "This Mac", "Carla [8ef60283]", "Carla （8ef6"] {
            b.name_peer("b", name).unwrap();
            assert_eq!(names(&b)[1], format!("{name} (b)"));
        }
        b.update_team(&[], &["0123456789".into()]).unwrap();
        assert_eq!(names(&b)[0], "Ana", "a removed computer takes no name");
        assert_eq!(b.computers().unwrap()[&4].1, "\u{200d}ANA  (0123 4567 89)", "but is not mistaken for the one that has it");
    }

    #[test]
    fn a_computer_that_sends_too_much_is_stopped() {
        let mut b = store();
        b.conn.execute("UPDATE computer SET held = ?1 WHERE id = 'eve'", [MAX_HELD - 100]).unwrap();
        let batch = Batch { rows: vec![row("session:x", Some(["", "", AT]), &[])], cursor: 9, more: true };
        assert!(b.apply("eve", &batch).unwrap_err().to_string().contains("4 GB"));
        assert_eq!((b.cursor("eve").unwrap(), all(&b, EVERYTHING).len()), (0, 0));
        b.apply("a", &batch).unwrap();
    }

    #[test]
    fn a_request_is_done_once_also_when_the_clock_was_put_right() {
        let s = store();
        assert_eq!(s.begin_request("a", "one").unwrap(), None);
        s.end_request("a", "one", Some("done")).unwrap();
        s.conn.execute("UPDATE request SET at = at - 400 * 86400", []).unwrap(); // The clock was a year behind when it came.
        assert_eq!(s.begin_request("a", "one").unwrap().as_deref(), Some("done"));
        assert_eq!(s.requests("a").unwrap(), 0, "not of this week");
        let more = "WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1) INSERT INTO request(peer, id, at) SELECT 'a', i, 0 FROM n";
        s.conn.execute(more, [KEPT_REQUESTS]).unwrap();
        s.begin_request("a", "two").unwrap();
        let left: i64 = s.conn.query_row("SELECT count(*) FROM request", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1, "old ones do not pile up");
    }

    #[test]
    fn a_removal_wins_in_any_order() {
        let mut b = store();
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(b.update_team(&ids(&["a", "eve"]), &ids(&["eve", "unknown"])).unwrap(), ["eve", "unknown"]);
        assert!(b.update_team(&ids(&["eve", "unknown"]), &ids(&["eve"])).unwrap().is_empty());
        assert_eq!(b.peers().unwrap().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(b.cursor("eve").is_err() && b.apply("eve", &Batch::default()).is_err() && b.name_peer("eve", "ana").is_err());
    }

    #[test]
    fn made_up_computers_keep_nobody_out_and_nobody_in() {
        let mut b = store();
        let many = |name: &str| (0..2000).map(|i| format!("{name}{i}")).collect::<Vec<_>>();
        let count = |b: &Store| (b.peers().unwrap().len(), b.removed().unwrap().len());
        b.update_team(&[], &many("removed")).unwrap();
        assert_eq!(count(&b), (3, 1000));
        b.update_team(&many("named"), &[]).unwrap();
        assert_eq!(count(&b), (1000, 1000), "removed ones take no place from the others");
        // Both lists are full. A known one can be removed all the same, for good, and an invite lets one in.
        assert_eq!(b.update_team(&["a".into()], &["a".into()]).unwrap(), ["a"]);
        b.admit("new").unwrap();
        b.name_peer("new", "Cy").unwrap();
        b.admit("a").unwrap();
        assert!(b.cursor("new").is_ok() && b.cursor("a").is_err());
        for _ in 0..3 {
            b.update_team(&many("again"), &many("again")).unwrap();
        }
        assert_eq!(count(&b), (1000, 1001), "naming and removing them makes no room for more");
    }
}
