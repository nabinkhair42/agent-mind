//! Which steps of a whole transcript gave pictures back, so that somebody can go through all pictures of a conversation.

use super::stretch::Found;
use super::{Res, file, transcript};
use crate::ingest::{Agent, open};
use crate::opencode;
use regex::bytes::Regex;
use rusqlite::{Connection, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::path::Path;
use std::sync::LazyLock;

/// The transcript of a session or a sub-agent, to look for them.
pub struct Shots {
    agent: Agent,
    path: String,
    helper: bool,
}

/// None when it was not read on this computer.
pub fn shots(conn: &Connection, owner: &str) -> Result<Option<Shots>> {
    let (path, helper) = transcript(conn, owner)?;
    Ok(path.map(|path| Shots { agent: Agent::of_source(&path), path, helper }))
}

impl Shots {
    /// For each of these messages the steps before it that gave pictures back, as `Stretch::steps` has them: the id of each,
    /// and how many. One more at the end has those after the last message. `messages` are ids of the graph. It goes through
    /// the transcript once.
    pub fn read(&self, messages: &[&str]) -> Res<Vec<Vec<(String, usize)>>> {
        let mut all = vec![Vec::new(); messages.len() + 1];
        let keys = messages.iter().map(|id| id.rsplit(':').next().unwrap_or_default()).enumerate();
        let mut found = Found::of(self.helper);
        match self.agent {
            Agent::OpenCode => {
                let Some((db, session)) = self.path.rsplit_once('#') else { return Ok(all) };
                let keys: HashMap<&str, usize> = keys.map(|(ix, key)| (key, ix)).collect();
                opencode::each(Path::new(db), session, |id, kind, _, parts| {
                    if kind == "assistant" {
                        parts.iter().for_each(|part| found.take(self.agent, part));
                    }
                    if let Some(ix) = keys.get(id) {
                        all[*ix] = std::mem::replace(&mut found, Found::of(self.helper)).shots();
                    }
                })?;
            }
            Agent::Claude | Agent::Cline | Agent::Codex => {
                let Some(path) = file(&self.path) else { return Ok(all) };
                // `<where the row starts>.<which text in it>`. The first text of a row has what was before it.
                let mut starts: HashMap<u64, usize> = HashMap::new();
                for (ix, key) in keys {
                    if let Some(start) = key.split_once('.').and_then(|(row, _)| row.parse().ok()) {
                        starts.entry(start).or_insert(ix);
                    }
                }
                let (mut reader, mut line, mut place) = (open(&path, 0)?, Vec::new(), 0);
                while reader.read_until(b'\n', &mut line)? > 0 {
                    if tells(&line) {
                        let row: Value = serde_json::from_str(&String::from_utf8_lossy(&line)).unwrap_or_default();
                        found.take(self.agent, &row);
                    }
                    if let Some(ix) = starts.get(&place) {
                        all[*ix] = std::mem::replace(&mut found, Found::of(self.helper)).shots();
                    }
                    place += line.len() as u64;
                    line.clear();
                }
            }
            // Their transcripts are not known to hold such pictures.
            Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => {}
        }
        all[messages.len()] = found.shots();
        Ok(all)
    }
}

/// Whether a row has a call, or something that came back with a picture. The others are not taken apart, which would be most
/// of the work.
fn tells(row: &[u8]) -> bool {
    static ROWS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            r#""(?:tool_use|function_call|custom_tool_call|item_completed)""#,
            r#""(?:tool_result|function_call_output|custom_tool_call_output)""#,
            r#""(?:image|input_image)""#,
        ]
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
    });
    let [call, back, picture] = &*ROWS;
    call.is_match(row) || back.is_match(row) && picture.is_match(row)
}
