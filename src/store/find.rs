//! Finds sessions by their names, for an agent whose person speaks of one in their own words. The agent picks the right one.

use super::{NOTHING, Store, how, known, line, when};
use crate::ingest::Agent;
use crate::team::{from_computer, told_agent};
use rusqlite::{OptionalExtension, Result, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// How many sessions one answer lists.
const MOST: usize = 10;
/// For how many seconds a note of the engine counts, which writes one at least each minute.
const FRESH: i64 = 150;

/// What the engine knows of the sessions at this moment. The commands of agents are programs of their own and read it here.
#[derive(Serialize, Deserialize, PartialEq, Default, Clone, Debug)]
#[serde(default)]
pub struct States {
    /// The open sessions of the whole team, by their id here: "Needs you", "Working", "Ready" or "Open".
    pub open: BTreeMap<String, String>,
    /// The agents that did not answer, by name, and the computers that are offline, as `@2`.
    pub silent: BTreeSet<String>,
}

impl States {
    fn of(&self, session: &str, agent: Option<Agent>) -> &str {
        let there = from_computer(session).map(|n| format!("@{n}"));
        match self.open.get(session) {
            Some(state) => state,
            None if there.as_ref().is_some_and(|there| self.silent.contains(there)) => "Offline",
            None if there.is_none() && agent.is_some_and(|agent| self.silent.contains(agent.name())) => "not known, its agent does not answer",
            None => "Finished",
        }
    }
}

/// The words of a name in small letters. Dashes, dots and the like only separate them.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(String::from).collect()
}

/// Whether there is at most one mistake between two words: a letter too much, missing or wrong, or two that changed places.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 4 {
        return a == b;
    }
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    match (&a[..a.len() - end], &b[..b.len() - end]) {
        ([a, b], [c, d]) => (a, b) == (d, c),
        (a, b) => a.len() <= 1 && b.len() <= 1,
    }
}

/// How well a session fits, the lower the better: its title first, then what else is known about it, then a part of its title.
/// `wanted` is not empty.
fn fit(title: &str, about: &str, wanted: &[String]) -> Option<usize> {
    let (title, about, whole) = (words(title), words(about), wanted.concat());
    if title.concat() == whole {
        return Some(0);
    }
    if (0..title.len()).any(|ix| title[ix..].concat().starts_with(&whole)) {
        return Some(1);
    }
    // "signin" is "sign-in" too.
    let joined: Vec<String> = title.windows(2).map(<[String]>::concat).collect();
    let has = |all: &[String], word: &String| all.iter().any(|one| one.starts_with(word.as_str()) || !word.is_ascii() && one.contains(word.as_str()) || alike(one, word));
    let missing: Vec<&String> = wanted.iter().filter(|word| !has(&title, word) && !has(&joined, word)).collect();
    match missing.len() {
        0 => Some(2),
        _ if missing.iter().all(|word| has(&about, word)) => Some(3),
        // "in" alone says nothing.
        n if 2 * n <= wanted.len() && wanted.iter().any(|word| word.len() > 2 && !missing.contains(&word)) => Some(3 + n),
        _ => None,
    }
}

impl Store {
    /// Notes what the engine knows now.
    pub fn note_states(&self, states: &States) -> Result<()> {
        let text = serde_json::to_string(states).unwrap_or_default();
        self.conn.execute("INSERT OR REPLACE INTO meta VALUES ('states', unixepoch() || ' ' || ?1)", [text]).map(drop)
    }

    /// None when no engine runs that could know.
    fn states(&self) -> Result<Option<States>> {
        let note = self.meta("states")?;
        let Some((at, states)) = note.as_deref().and_then(|note| note.split_once(' ')) else { return Ok(None) };
        let age: i64 = self.conn.query_row("SELECT unixepoch() - ?1", [at.parse::<i64>().unwrap_or_default()], |r| r.get(0))?;
        Ok(serde_json::from_str(states).ok().filter(|_| (-FRESH..FRESH).contains(&age)))
    }

    /// The sessions of the whole team that fit these words, those with a fitting title first and of equal ones the newest, or
    /// the newest of all without words. `me` is the agent's own id of the session that looks, which is left out. `program` is
    /// how that agent runs the `agentmind` command in its shell.
    pub fn find(&self, text: &str, me: &str, program: &str) -> Result<String> {
        let mut wanted = words(text);
        // People say "the cart session".
        let filler = |word: &String| ["the", "a", "an", "session", "sessions", "chat"].contains(&word.as_str());
        if !wanted.iter().all(filler) {
            wanted.retain(|word| !filler(word));
        }
        let computers = self.computers()?;
        let mut apart = HashSet::new();
        for (n, (id, _)) in &computers {
            if self.apart(id)?.is_some() {
                apart.insert(*n);
            }
        }
        let states = self.states()?;
        let own = format!("session:{me}");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.id, s.label, {at}, s.body,
               coalesce((SELECT group_concat(p.label, ', ') FROM edge e JOIN node p ON p.id = e.dst WHERE e.src = s.id AND e.rel = 'in'), 'unknown'),
               (SELECT path FROM source WHERE session = substr(s.id, 9) LIMIT 1)
             FROM node s WHERE s.kind = 'session' ORDER BY {at} DESC, s.id",
            at = known("s.at")
        ))?;
        let mut all = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (id, title, at, body, project, path): (String, String, String, String, String, Option<String>) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            let there = from_computer(&id);
            if id == own || there.is_some_and(|n| apart.contains(&n)) {
                continue;
            }
            let agent = path.as_deref().map(Agent::of_source).or_else(|| told_agent(&body));
            let computer = there.and_then(|n| computers.get(&n)).map_or("", |(_, name)| name);
            let fits = if wanted.is_empty() { Some(0) } else { fit(&title, &format!("{project} {} {computer}", agent.map_or("", provider)), &wanted) };
            all.push((fits, id, title, at, project, agent));
        }
        // It keeps the order of equal ones.
        let mut found: Vec<_> = all.iter().filter_map(|session| Some((session.0?, session, None))).collect();
        found.sort_by_key(|(fits, ..)| *fits);
        found.truncate(MOST);
        if found.len() < MOST && !wanted.is_empty() {
            let rest: HashSet<&str> = all.iter().filter(|session| session.0.is_none()).map(|session| session.1.as_str()).collect();
            for (id, says) in self.saying(&wanted, &rest, MOST - found.len())? {
                found.extend(all.iter().find(|session| session.1 == id).map(|session| (0, session, Some(says))));
            }
        }
        if found.is_empty() {
            return Ok(NOTHING.into());
        }
        let mut out = String::new();
        for (_, (_, id, title, at, project, agent), says) in found {
            let state = states.as_ref().map_or("not known, AgentMind does not run", |states| states.of(id, *agent));
            let mut about = format!("provider: {}\nstate: {state}\nlast active: {}\n", agent.map_or("unknown", provider), when(at));
            if let Some(says) = says {
                about += &format!("found in it: {}\n", line(&says, 300));
            }
            out += &self.record(id, title, project, &about)?;
        }
        Ok(format!("{out}\nWhen it is not clear which one is meant, ask the person. To learn more from one, {}", how("<session>", program)))
    }

    /// Those of the sessions `among` in which one message, commit or file has all the words, the newest first, with the place.
    fn saying(&self, wanted: &[String], among: &HashSet<&str>, most: usize) -> Result<Vec<(String, String)>> {
        let terms: String = wanted.iter().map(|word| format!("\"{word}\"* ")).collect();
        let mut stmt = self.conn.prepare(
            "SELECT CASE e.rel WHEN 'said_in' THEN e.dst ELSE e.src END, f.rowid FROM node_fts f JOIN node n ON n.rowid = f.rowid
             JOIN edge e ON (e.src = n.id AND e.rel = 'said_in') OR (e.dst = n.id AND e.rel IN ('committed', 'edited'))
             WHERE node_fts MATCH ?1 ORDER BY e.at DESC, f.rowid DESC",
        )?;
        let (mut rows, mut found) = (stmt.query([&terms])?, Vec::<(String, String)>::new());
        while let Some(r) = rows.next()?.filter(|_| found.len() < most) {
            let (id, row): (String, i64) = (r.get(0)?, r.get(1)?);
            if found.iter().any(|(known, _)| *known == id) || !among.contains(id.as_str()) {
                continue;
            }
            let place = "SELECT snippet(node_fts, -1, '', '', '…', 24) FROM node_fts WHERE node_fts MATCH ?1 AND rowid = ?2";
            let says = self.conn.prepare_cached(place)?.query_row(params![terms, row], |r| r.get(0)).optional()?;
            found.push((id, says.unwrap_or_default()));
        }
        Ok(found)
    }
}

/// As people call it.
fn provider(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "GitHub Copilot",
        Agent::Antigravity => "Antigravity",
        Agent::Kiro => "Kiro",
        Agent::Cursor => "Cursor",
    }
}
