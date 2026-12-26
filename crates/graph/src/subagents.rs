//! The agents a session started. Each is a node of its own kind, and so are its messages, which keeps them out of
//! everything that is about sessions.

use crate::rollout::Helper;
use crate::secrets::clean;
use crate::store::{clip, put_edge, put_node};
use rusqlite::{Connection, OptionalExtension, Result, Transaction};
use serde_json::Value;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// The name of one whose task is not known.
const UNTITLED: &str = "Untitled sub-agent";

/// A sub-agent while its transcript is read.
pub(crate) struct Subagent {
    /// `subagent:<session>/<its own id>`
    pub id: String,
    /// The node of the session it belongs to.
    pub session: String,
    pub task: String,
    /// What it was started as, such as `Explore`. Can be empty.
    pub role: String,
    /// The node of the sub-agent that started it. None when the session did.
    pub parent: Option<String>,
    /// How many tools it waits for. None once its transcript says that it ended.
    pub running: Option<u32>,
    /// Claude Code says so in the file beside the transcript.
    ended: bool,
    /// What the graph calls it. Empty when it has no name there.
    pub known: String,
    started: String,
    last: String,
}

impl Subagent {
    pub fn new(session: &str, id: &str, parent: Option<&str>) -> Self {
        let node = |id: &str| format!("subagent:{session}/{id}");
        Self {
            id: node(id),
            session: format!("session:{session}"),
            task: String::new(),
            role: String::new(),
            parent: parent.map(node),
            running: Some(0),
            ended: false,
            known: String::new(),
            started: String::new(),
            last: String::new(),
        }
    }

    /// From `agent-<id>.jsonl` and what Claude Code wrote in `agent-<id>.meta.json` beside it. None for a file that
    /// is not the transcript of an agent somebody started.
    pub fn claude(path: &Path, session: &str) -> Option<Self> {
        let stem = path.file_stem()?.to_str()?;
        let id = stem.strip_prefix("agent-")?;
        let about = File::open(path.with_extension("meta.json"));
        // Claude Code's own helpers, such as the one that shortens a long session, have a name in their id and no such
        // file. Agents from before that file existed have a plain id.
        if about.is_err() && !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut text = Vec::new();
        let _ = about.map(|file| file.take(1 << 20).read_to_end(&mut text));
        let about: Value = serde_json::from_slice(&text).unwrap_or_default();
        if about["isObserver"] == true {
            return None; // Claude Code hides these too: they only watch another agent.
        }
        let valid = |id: &&str| {
            (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        };
        let parent = about["parentAgentId"].as_str().filter(valid).map(|id| format!("agent-{id}"));
        let mut agent = Self::new(session, stem, parent.as_deref());
        agent.task = about["description"].as_str().unwrap_or_default().into();
        agent.role = about["agentType"].as_str().unwrap_or_default().into();
        // `finished` is taken back when the agent goes on, the other one is not.
        agent.ended = about["finished"] == true || (about["stoppedByUser"] == true && about["revivedAt"].is_null());
        Some(agent)
    }

    /// From what the transcript of a sub-agent of Codex begins with. None for one that nobody started.
    pub fn codex(about: Helper) -> Option<Self> {
        let agent = Self::new(&about.lead, &about.id, about.parent.as_deref());
        about.listed.then_some(Self { task: about.task, role: about.role, ..agent })
    }

    /// Takes over what the graph knows from earlier passes. False when it does not know this agent.
    pub fn load(&mut self, conn: &Connection) -> Result<bool> {
        let known = conn
            .prepare_cached("SELECT n.body, e.at, n.at, n.label FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'part_of' WHERE n.id = ?1")?
            .query_row([&self.id], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        let Some((body, started, last, label)) = known else { return Ok(false) };
        let (running, role) = state(&body);
        if self.role.is_empty() {
            self.role = role.into();
        }
        (self.running, self.started, self.last) = (running, started, last);
        self.known = if label == UNTITLED { String::new() } else { label };
        Ok(true)
    }

    /// It did something at this time.
    pub fn seen(&mut self, at: &str) {
        if self.started.is_empty() {
            self.started = at.into();
        }
        if self.last.as_str() < at {
            self.last = at.into();
        }
    }

    /// `title` stands in for a task that is not known.
    pub fn save(&self, tx: &Transaction, title: &str) -> Result<()> {
        let line = |text: &str, max| clip(&clean(text).split_whitespace().collect::<Vec<_>>().join(" "), max);
        let task = [&self.task, title, UNTITLED].into_iter().map(|text| line(text, 200)).find(|text| !text.is_empty());
        let running = self.running.filter(|_| !self.ended).map_or("ended".into(), |n| n.to_string());
        put_node(
            tx,
            &self.id,
            "subagent",
            &task.unwrap_or_default(),
            &format!("{running}\n{}", line(&self.role, 80)),
            &self.last,
        )?;
        put_edge(tx, &self.id, "part_of", &self.session, &self.started)?;
        match &self.parent {
            Some(parent) => put_edge(tx, &self.id, "started_by", parent, &self.started),
            None => Ok(()),
        }
    }
}

/// What the body of a sub-agent's node says: how many tools it waits for, or None once it ended, and what it was
/// started as.
pub fn state(body: &str) -> (Option<u32>, &str) {
    let (running, role) = body.split_once('\n').unwrap_or((body, ""));
    ((running != "ended").then(|| running.parse().unwrap_or(0)), role)
}
