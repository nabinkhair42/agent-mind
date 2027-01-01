//! Reading a transcript never contacts its agent, so it costs no credit and interrupts nothing.

mod commits;
mod copilot;
mod files;
mod pass;
mod project;
mod read;
mod rows;
mod wrap_up;

use commits::Log;
pub use commits::output;
pub(crate) use commits::{Run, can_commit};
pub use copilot::helper as copilot_helper;
pub use files::{ANTIGRAVITY, Agent, newest_first, open, session_of, transcripts};
pub(crate) use files::{open_alone, packed, parent_session, plain, read_json, session_id};
pub(crate) use pass::{Pass, iso, said_in};
pub(crate) use project::Project;
pub use project::main_of_removed;
pub use project::real as real_path;
use read::Transcript;
pub use rows::cut_by_person;
pub(crate) use rows::{
    Event, calls, claude_events, claude_running, edited, last_used, letter, patched, said, texts, unescape_patch,
};

use crate::cline;
use crate::error::Res;
use crate::grok;
use crate::kiro;
use crate::live::{self, Doing, LONGEST_TOOL};
use crate::rollout;
use crate::store::Store;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

#[derive(Default)]
pub struct Ingester {
    roots: HashMap<String, String>,
    /// With the time when git was asked for the remote.
    pub(crate) projects: HashMap<String, (Project, Instant)>,
    logs: HashMap<String, Log>,
    /// Repositories where git did not answer, and when, so that every session in them does not wait for it again.
    stuck: HashMap<String, Instant>,
    asked: commits::Asked,
    /// Size and time of every transcript that has nothing new. The graph knows them too, but asking it takes longer.
    seen: HashMap<PathBuf, (u64, i64)>,
    /// Kept between files, because a new one for each costs time and memory.
    tail: Vec<u8>,
    /// What each sub-agent that works does, by its node, from the rows that are read anyway. Never stored.
    pub(crate) turns: HashMap<String, live::Turn>,
    /// See `steps::Unnoted`. No git, and no words of a message.
    pub(crate) only_notes: bool,
    /// The database of Cursor's editor. Empty where nobody named it.
    pub cursor: PathBuf,
}

impl Ingester {
    pub fn new() -> Self {
        Self::default()
    }

    /// After a start each is known from its next step on.
    pub fn doing(&mut self) -> HashMap<String, Doing> {
        let now = live::now();
        self.turns.retain(|_, turn| turn.runs() && now - turn.last < LONGEST_TOOL);
        self.turns.iter().filter_map(|(id, turn)| Some((id.clone(), turn.task()?))).collect()
    }

    /// Reads one session from `all`, as `transcripts` lists them. None while it has no transcript.
    pub fn session(&mut self, store: &mut Store, all: &[(Agent, PathBuf)], session: &str) -> Res<Option<bool>> {
        // Codex goes on in a newer file after an edit, and its folders are named by the date.
        let found = all.iter().rev().find(|(agent, path)| session_id(*agent, &plain(path)) == session);
        found.map(|(agent, path)| self.file(store, *agent, path)).transpose()
    }

    /// Returns false if nothing is new.
    pub fn file(&mut self, store: &mut Store, agent: Agent, path: &Path) -> Res<bool> {
        let meta = path.metadata()?;
        let modified = meta.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        let (plain, mut state) = (plain(path), (meta.len(), modified));
        let besides = match agent {
            // Claude Code writes there that a sub-agent ended, after its last row.
            Agent::Claude if parent_session(path).is_some() => vec![path.with_extension("meta.json")],
            // Kiro finds a title after the first turn.
            Agent::Kiro if kiro::parent(path).is_none() => vec![kiro::header(path)],
            Agent::Grok => grok::besides(path),
            Agent::Cline if cline::parent(path).is_none() => vec![cline::manifest(path)],
            _ => Vec::new(),
        };
        for about in besides.iter().map(|beside| beside.metadata()) {
            let changed = about.as_ref().ok().and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok());
            state =
                (state.0 + 1 + about.map_or(0, |m| m.len()), state.1.max(changed.map_or(0, |d| d.as_nanos() as i64)));
        }
        if self.seen.get(path) == Some(&state) {
            return Ok(false);
        }
        let (key, found) = (plain.to_string_lossy(), state);
        if agent == Agent::Codex {
            let mut known = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1")?;
            let known =
                known.query_map([session_id(agent, &plain)], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            if rollout::replaced(path, known.into_iter()) {
                self.seen.insert(path.into(), found);
                return Ok(false);
            }
            state.0 += rollout::before(path)?;
        }
        // A session without `used`, or one of Codex without `rights`, is from a graph that did not look for them.
        let same = "SELECT EXISTS (SELECT 1 FROM source s WHERE path = ?1 AND size = ?2 AND modified = ?3 AND (used IS NOT NULL OR ?4)
            AND (?5 OR EXISTS (SELECT 1 FROM turn WHERE session = s.session AND rights IS NOT NULL)))";
        let helper = match agent {
            Agent::Claude => parent_session(path).is_some(),
            Agent::Codex => rollout::is_helper(path),
            _ => false,
        };
        if store
            .conn
            .prepare_cached(same)?
            .query_row((&key, state.0 as i64, state.1, helper, agent != Agent::Codex || helper), |r| r.get(0))?
        {
            self.seen.insert(path.into(), found);
            return Ok(false);
        }
        self.when_git_answers(|me| me.read(store, &Transcript { agent, path, plain: &plain, state, found }))
    }
}

#[cfg(test)]
mod tests;
