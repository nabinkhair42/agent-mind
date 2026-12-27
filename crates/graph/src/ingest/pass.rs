//! What is known about one transcript while it is read.

use super::copilot;
use super::files::Agent;
use crate::grok;
use crate::kiro;
use crate::pictures;
use crate::secrets::clean;
use crate::store::{GOES_ON, Source, clip, put_edge, put_node};
use crate::subagents::Subagent;
use crate::team::sent_by;
use crate::turns::Turn;
use rusqlite::Transaction;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The reader's place in one transcript.
pub(crate) struct Pass {
    pub src: Source,
    /// The session everything is stored under. For a subagent, the one that started it.
    pub session: String,
    pub subagent: bool,
    /// The sub-agent itself. None for a session, and for a helper of Claude Code that nobody started.
    pub agent: Option<Subagent>,
    /// Set for a copy that goes on with another account: when it began. The rows from before are those of the other session.
    pub(super) since: Option<String>,
    /// Set for a thread Codex imported from Claude Code: whether the original can still be read.
    pub(super) imported: Option<bool>,
    /// When the current Codex turn started, in seconds. Imported rows carry the import date instead.
    pub(super) turn: Option<i64>,
    /// How the session's last turn went. Not kept for a sub-agent.
    pub last: Turn,
    /// Every name that its rows gave the session.
    pub(crate) names: Vec<String>,
    /// What a rewritten transcript said before and has not repeated yet.
    pub(super) stale: HashSet<[String; 3]>,
    /// The agent's own key for the row being read, when it has one, so a row written twice is one message.
    pub(crate) key: Option<String>,
    /// It is noted that the agent used a tool since the last message.
    pub(super) worked: bool,
    /// Where Claude Code was at the last row that says it.
    pub(super) now_in: Option<String>,
    /// Whose row it is now, in a transcript of Copilot: the id of a sub-agent, or empty for the session.
    pub(super) whose: String,
    /// The others of the same transcript.
    pub(super) aside: HashMap<String, copilot::Aside>,
    /// The call that starts the sub-agent of this row, and the first words of each, which Copilot can write twice.
    pub(super) asked: Value,
    pub(super) prompts: HashMap<String, String>,
    /// Set for Kiro, Cursor and version 2 of Grok Build, whose rows do not say everything.
    pub(super) beside: Option<kiro::Beside>,
    /// The message that the last rows of version 1 of Grok Build are parts of.
    pub(crate) run: Option<grok::Run>,
}

impl Pass {
    /// The node of whoever this transcript is about. None for a helper that nobody started.
    pub(crate) fn owner(&self) -> Option<String> {
        if self.subagent { self.agent.as_ref().map(|agent| agent.id.clone()) } else { Some(self.session.clone()) }
    }

    pub(crate) fn link(&mut self, tx: &Transaction, src: &str, rel: &str, dst: &str, at: &str) -> rusqlite::Result<()> {
        if !self.stale.is_empty() {
            self.stale.remove(&[src, rel, dst].map(String::from));
        }
        put_edge(tx, src, rel, dst, at)
    }

    /// What a sub-agent did counts for its session too.
    pub(super) fn did(&mut self, tx: &Transaction, rel: &str, dst: &str, at: &str) -> rusqlite::Result<()> {
        for who in [Some(self.session.clone()), self.agent.as_ref().map(|agent| agent.id.clone())].into_iter().flatten()
        {
            self.link(tx, &who, rel, dst, at)?;
        }
        Ok(())
    }
}

impl Pass {
    pub(super) fn moved(&mut self, agent: Agent, row: &Value) {
        if agent == Agent::Claude
            && !self.subagent
            && row["isSidechain"] != true
            && let Some(now) = row["cwd"].as_str()
        {
            self.now_in = Some(now.into());
        }
    }

    pub(crate) fn new(src: Source, parent: Option<&str>) -> Self {
        let session = format!("session:{}", parent.unwrap_or(&src.session));
        Self {
            subagent: parent.is_some(),
            agent: None,
            session,
            since: None,
            imported: None,
            turn: None,
            last: Turn::default(),
            names: Vec::new(),
            stale: HashSet::new(),
            key: None,
            worked: false,
            now_in: None,
            whose: String::new(),
            aside: HashMap::new(),
            asked: Value::Null,
            prompts: HashMap::new(),
            beside: None,
            run: None,
            src,
        }
    }
}

/// Removes what a rewritten transcript no longer says, with the nodes that nothing else mentions.
pub(super) fn forget(tx: &Transaction, pass: &Pass) -> rusqlite::Result<()> {
    for [src, rel, dst] in &pass.stale {
        tx.prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = ?2 AND dst = ?3")?.execute([src, rel, dst])?;
    }
    let mut orphan = tx.prepare_cached(
        "DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE src = ?1 AND rel <> 'from') AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)",
    )?;
    for id in pass.stale.iter().flat_map(|[src, _, dst]| [src, dst]) {
        if orphan.execute([id])? > 0 {
            tx.prepare_cached("DELETE FROM edge WHERE src = ?1")?.execute([id])?;
        }
    }
    Ok(())
}

pub(crate) fn said_in(
    tx: &Transaction,
    pass: &mut Pass,
    who: &str,
    text: &str,
    at: &str,
    n: &str,
) -> rusqlite::Result<()> {
    // A teammate's task is named by its own words, and a follow-up names no session.
    if pass.src.title.is_empty() && who == "user" && sent_by("Follow-up", text).is_none() {
        let text = pictures::noted(text);
        let text = pictures::words(&text);
        let words = sent_by("Task", text).map_or(text, |(_, words)| words.trim_start());
        // Work that goes on in another session keeps its name.
        let first = words.lines().next().unwrap_or_default();
        let first =
            first.strip_prefix(GOES_ON).map_or(first, |name| name.trim().trim_start_matches('@').trim_matches('"'));
        pass.src.title = clip(&clean(first), 80);
    }
    let (id, kind, whose) = match &pass.agent {
        Some(agent) => {
            (format!("{}:{n}", agent.id.replacen("subagent", "submessage", 1)), "submessage", agent.id.clone())
        }
        None => (format!("message:{}:{n}", pass.src.session), "message", pass.session.clone()),
    };
    put_node(tx, &id, kind, who, text, at)?;
    pass.link(tx, &id, "said_in", &whose, at)
}

/// A time as the graph writes it, from a text, from seconds or milliseconds since 1970, or from `{"seconds": n}`.
pub(crate) fn iso(tx: &Transaction, at: &Value) -> rusqlite::Result<String> {
    let number = at.as_f64().or_else(|| at["seconds"].as_f64());
    match (at.as_str(), number) {
        (Some(text), _) => Ok(text.to_string()),
        (_, Some(n)) => {
            let seconds = if n > 1e11 { n / 1000. } else { n }; // Milliseconds after the year 5138.
            // Out of range gives nothing, like no time at all.
            tx.query_row("SELECT coalesce(strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch'), '')", [seconds], |r| {
                r.get(0)
            })
        }
        _ => Ok(String::new()),
    }
}
