//! What an agent did between two messages, and when its turns ended. The graph keeps only what the closed line of a
//! conversation shows, in tables of this computer alone that no search reads. The rest stays in the agent's transcript
//! and is read there when somebody opens the line.

use crate::ingest::{Agent, open};
use crate::opencode;
use crate::secrets::clean;
use crate::store::{clean_body, clip};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

type Res<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Thought,
    Changed,
    Committed,
}

/// One thing an agent did. Its texts went through the secret filter.
#[derive(Clone, PartialEq, Debug)]
pub struct Step {
    pub kind: Kind,
    /// The title of a thought, which can be empty, a file as the graph names it, or what a commit says.
    pub text: String,
    /// What a thought says, as Markdown, or the short hash of a commit.
    pub more: String,
    /// How long it took, in milliseconds, when that is known.
    pub ms: Option<i64>,
}

/// What an agent thought in one row of its transcript, or in one part of an OpenCode message, and for how many
/// milliseconds. The text is empty when the agent keeps it to itself. None where it did not think.
pub(crate) fn thought(agent: Agent, row: &Value) -> Option<(String, Option<i64>)> {
    fn parts(list: &Value) -> impl Iterator<Item = &Value> {
        list.as_array().into_iter().flatten()
    }
    fn texts(list: &Value, name: &str) -> String {
        let texts = parts(list).filter_map(|part| part[name].as_str()).map(str::trim).filter(|text| !text.is_empty());
        texts.collect::<Vec<_>>().join("\n\n")
    }
    let lasted = |from: &Value, to: &Value| Some((to.as_f64()? - from.as_f64()?) as i64);
    match agent {
        Agent::Claude if row["type"] == "assistant" => {
            let content = &row["message"]["content"];
            let thinks = parts(content).any(|part| matches!(part["type"].as_str(), Some("thinking" | "redacted_thinking")));
            thinks.then(|| (texts(content, "thinking"), row["thinkingDurationMs"].as_i64()))
        }
        Agent::Codex => {
            let p = &row["payload"];
            match (row["type"].as_str(), p["type"].as_str()) {
                (Some("response_item"), Some("reasoning")) => {
                    let summary = texts(&p["summary"], "text");
                    Some((if summary.is_empty() { texts(&p["content"], "text") } else { summary }, None))
                }
                // Written right before the row with the text, and only here is the time.
                (Some("event_msg"), Some("item_completed")) if p["item"]["type"] == "Reasoning" => {
                    Some((String::new(), lasted(&p["started_at_ms"], &p["completed_at_ms"])))
                }
                _ => None,
            }
        }
        Agent::Copilot if row["type"] == "assistant.message" && !row["agentId"].is_string() => {
            Some((row["data"]["reasoningText"].as_str()?.trim().into(), None))
        }
        // Google does not document this field. Several programs that read real transcripts name it.
        Agent::Antigravity if row["type"] == "PLANNER_RESPONSE" => Some((row["thinking"].as_str()?.trim().into(), None)),
        Agent::OpenCode if row["type"] == "reasoning" => {
            let time = &row["time"];
            // The second pair is version 1.
            let ms = lasted(&time["created"], &time["completed"]).or_else(|| lasted(&time["start"], &time["end"]));
            Some((row["text"].as_str().unwrap_or_default().trim().into(), ms))
        }
        _ => None,
    }
}

/// The id of a thought that an agent writes in two rows.
pub(crate) fn thought_id(row: &Value) -> Option<&str> {
    let p = &row["payload"];
    p["item"]["id"].as_str().or(p["id"].as_str())
}

/// Splits off the title that some agents put before a thought, as `**Title**` on a line of its own.
fn titled(text: &str) -> (&str, &str) {
    match text.trim_start().strip_prefix("**").and_then(|text| text.split_once("**")) {
        Some((title, rest)) if !title.trim().is_empty() && !title.contains(['*', '\n']) && (rest.is_empty() || rest.starts_with(['\n', '\r'])) => {
            (title.trim(), rest.trim_start())
        }
        _ => ("", text),
    }
}

/// Longest time that is believed. A clock that was corrected can say anything.
const LONGEST: i64 = 7 * 86_400_000;

/// Notes that `owner`, a session or a sub-agent, thought. What it thought stays in the transcript, except for the title.
pub(crate) fn put_thought(tx: &Transaction, owner: &str, key: &str, at: &str, (text, ms): (&str, Option<i64>)) -> Result<()> {
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    if text.is_empty() && ms.is_none() {
        return Ok(());
    }
    let (title, more) = titled(text);
    tx.prepare_cached(
        "INSERT INTO thought(owner, key, at, title, ms, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(owner, key) DO UPDATE SET at = max(at, excluded.at), title = iif(excluded.title = '', title, excluded.title),
           ms = coalesce(excluded.ms, ms), text = max(text, excluded.text)",
    )?
    .execute(params![owner, key, at, clip(&clean(title), 80), ms, !more.trim().is_empty()])?;
    Ok(())
}

/// Notes the end of a turn. Without `ms` this is only the last answer so far: it counts from the question, and a later end
/// after the same question takes its place.
pub(crate) fn end_turn(tx: &Transaction, owner: &str, at: &str, ms: Option<i64>) -> Result<()> {
    if at.is_empty() {
        return Ok(());
    }
    let exact = ms.is_some();
    let said = "FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user'";
    let ms = match ms {
        Some(ms) => {
            // The answers of this turn, which were its end until now.
            tx.prepare_cached("DELETE FROM turn WHERE owner = ?1 AND ended <= ?2 AND ended >= strftime('%Y-%m-%dT%H:%M:%fZ', ?2, (-?3 / 1000.0) || ' seconds')")?
                .execute(params![owner, at, ms])?;
            Some(ms)
        }
        None => {
            tx.prepare_cached(&format!(
                "DELETE FROM turn WHERE owner = ?1 AND NOT exact AND ended < ?2
                   AND ended >= coalesce((SELECT e.at {said} AND e.at <= ?2 ORDER BY e.at DESC LIMIT 1), '')"
            ))?
            .execute([owner, at])?;
            let before: Option<String> =
                tx.prepare_cached("SELECT max(ended) FROM turn WHERE owner = ?1 AND ended < ?2")?.query_row([owner, at], |r| r.get(0))?;
            let asked: Vec<i64> = tx
                .prepare_cached(&format!(
                    "SELECT CAST(round((julianday(?2) - julianday(e.at)) * 86400000) AS INTEGER) {said}
                     AND e.at > ?3 AND e.at <= ?2 AND julianday(?2) IS NOT NULL AND julianday(e.at) IS NOT NULL ORDER BY e.at LIMIT 2"
                ))?
                .query_map([owner, at, before.as_deref().unwrap_or_default()], |r| r.get(0))?
                .collect::<Result<_>>()?;
            // Before the first known end there can be turns that were read when the graph knew no ends.
            asked.first().copied().filter(|_| before.is_some() || asked.len() == 1)
        }
    };
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    tx.prepare_cached("INSERT OR REPLACE INTO turn(owner, ended, ms, exact) VALUES (?1, ?2, ?3, ?4)")?.execute(params![owner, at, ms, exact])?;
    Ok(())
}

/// Before a transcript that was rewritten is read again.
pub(crate) fn forget(tx: &Transaction, owner: &str) -> Result<()> {
    for table in ["thought", "turn"] {
        tx.execute(&format!("DELETE FROM {table} WHERE owner = ?1"), [owner])?;
    }
    Ok(())
}

/// The part of a transcript after one message, up to and with the next one. The two are named by their keys, which say
/// where they stand.
pub struct Stretch {
    agent: Agent,
    path: String,
    /// Empty before the first message.
    from: String,
    to: String,
}

/// The part that belongs to the message with this row number. None when it was not read on this computer.
pub fn stretch(conn: &Connection, message: i64) -> Result<Option<Stretch>> {
    let found: Option<(String, String, String)> = conn
        .prepare_cached("SELECT n.id, e.dst, e.at FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.rowid = ?1")?
        .query_row([message], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((id, owner, at)) = found else { return Ok(None) };
    let before: Option<String> = conn
        .prepare_cached(
            "SELECT n.id FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at <= ?2
               AND (e.at < ?2 OR n.rowid < ?3) ORDER BY e.at DESC, n.rowid DESC LIMIT 1",
        )?
        .query_row(params![owner, at, message], |r| r.get(0))
        .optional()?;
    let key = |id: &str| id.rsplit(':').next().unwrap_or_default().to_string();
    // A sub-agent is `<its session>/<its own id>`.
    let (lead, own) = match owner.strip_prefix("subagent:").and_then(|id| id.split_once('/')) {
        Some(ids) => ids,
        None => ("", owner.strip_prefix("session:").unwrap_or(&owner)),
    };
    // The reader keeps the end of a long name, see `session_id`.
    let short = own.get(own.len().saturating_sub(36)..).unwrap_or(own);
    let paths: Vec<String> = conn
        .prepare_cached("SELECT path FROM source WHERE session IN (?1, ?2) ORDER BY modified DESC")?
        .query_map([own, short], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let path = paths.into_iter().find(|path| path.contains(lead) || path.ends_with(&format!("#{own}")));
    Ok(path.map(|path| Stretch { agent: Agent::of_source(&path), path, from: before.as_deref().map(key).unwrap_or_default(), to: key(&id) }))
}

impl Stretch {
    /// Reads it, which can take a while. None when the transcript is gone or was rewritten.
    pub fn steps(&self) -> Res<Option<Vec<Step>>> {
        let mut found = Found::default();
        let there = if self.agent == Agent::OpenCode { self.parts(&mut found)? } else { self.rows(&mut found)? };
        Ok(there.then(|| found.steps()))
    }

    fn parts(&self, found: &mut Found) -> Res<bool> {
        let Some((db, session)) = self.path.rsplit_once('#') else { return Ok(false) };
        let Some(messages) = opencode::between(Path::new(db), session, &self.from, &self.to)? else { return Ok(false) };
        messages.iter().for_each(|part| found.take(self.agent, part));
        Ok(true)
    }

    fn rows(&self, found: &mut Found) -> Res<bool> {
        // Codex compresses old transcripts.
        let packed = format!("{}.zst", self.path);
        let Some(path) = [self.path.as_str(), &packed].into_iter().map(Path::new).find(|path| path.exists()) else { return Ok(false) };
        // `<where the row starts>.<which text in it>`, except for Antigravity, whose steps have numbers.
        let start = |key: &str| key.split_once('.').and_then(|(row, _)| row.parse::<u64>().ok());
        let (from, to) = (start(&self.from), start(&self.to));
        let mut next = from.unwrap_or_default();
        let (mut reader, mut line) = (open(path, next)?, Vec::new());
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                return Ok(false);
            }
            let place = next;
            next += line.len() as u64;
            if to.is_some_and(|to| place > to) {
                return Ok(false);
            }
            let row: Value = serde_json::from_str(&String::from_utf8_lossy(&line)).unwrap_or_default();
            let number = row["step_index"].as_i64().filter(|_| to.is_none()).map(|n| format!("s{n}"));
            if number.as_ref() == Some(&self.from) {
                *found = Found::default();
                continue;
            }
            if from != Some(place) {
                found.take(self.agent, &row);
            }
            if to == Some(place) || number.as_ref() == Some(&self.to) {
                return Ok(true);
            }
        }
    }
}

/// The steps while they are read.
#[derive(Default)]
struct Found {
    steps: Vec<Step>,
    /// The last thought that has an id, and its place in the list.
    thought: Option<(String, usize)>,
}

impl Found {
    fn take(&mut self, agent: Agent, row: &Value) {
        if let Some((more, ms)) = thought(agent, row) {
            let id = thought_id(row).map(String::from);
            match self.thought.take().filter(|(known, _)| Some(known) == id.as_ref()) {
                Some((_, ix)) => {
                    let step = &mut self.steps[ix];
                    (step.more, step.ms) = (more, step.ms.or(ms));
                }
                None => {
                    self.thought = id.map(|id| (id, self.steps.len()));
                    self.steps.push(Step { kind: Kind::Thought, text: String::new(), more, ms });
                }
            }
        }
    }

    fn steps(self) -> Vec<Step> {
        let shown = |mut step: Step| {
            // As a whole, because half a secret is not recognized.
            let more = clean_body(&step.more);
            if step.kind == Kind::Thought {
                let (title, rest) = titled(&more);
                (step.text, step.more) = (clip(title, 80), rest.into());
            }
            step.ms = step.ms.filter(|ms| (0..LONGEST).contains(ms));
            step
        };
        let steps = self.steps.into_iter().map(shown);
        steps.filter(|step| step.kind != Kind::Thought || step.ms.is_some() || !step.text.is_empty() || !step.more.is_empty()).collect()
    }
}
