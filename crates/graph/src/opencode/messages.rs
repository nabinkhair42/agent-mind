//! What was said and done in one session of OpenCode, from its messages and their parts.

use super::{Database, Res, all_parts, parts};
use crate::ingest::{Agent, Ingester, Pass, Run, can_commit, iso, patched, said_in};
use crate::live::{self, uses};
use crate::models::Choice;
use crate::pictures;
use crate::steps::{end_turn, put_model, put_thought, put_worked, thought};
use crate::turns::Why;
use crate::usage::Meter;
use rusqlite::{Row, Transaction};
use serde_json::Value;

/// OpenCode's names for the errors that say that no credit is left.
const NO_CREDIT: [&str; 7] = [
    "provider.quota",
    "provider.go-limit",
    "provider.free-limit",
    "provider.budget-limit",
    "provider.model-budget-limit",
    "provider.chatgpt-limit",
    "provider.chatgpt-workspace-limit",
];

/// One session while its messages are read.
pub(super) struct Reading {
    pub pass: Pass,
    pub used: Choice,
    pub meter: Meter,
    /// When the session last did something, by the messages of this pass.
    pub last_at: String,
    /// What a sub-agent does now.
    pub turn: live::Turn,
}

impl Reading {
    fn now(&mut self, at: String) {
        if self.last_at < at {
            self.last_at = at;
        }
    }
}

/// One row of the message table. The times are in milliseconds since 1970.
struct Message {
    id: String,
    kind: String,
    created: i64,
    data: Value,
    updated: i64,
}

impl Message {
    fn of(row: &Row) -> rusqlite::Result<Self> {
        let data: String = row.get(3)?;
        Ok(Self {
            id: row.get(0)?,
            kind: row.get(1)?,
            created: row.get(2)?,
            data: serde_json::from_str(&data).unwrap_or_default(),
            updated: row.get(5)?,
        })
    }

    /// Version 1 has no row for the end of a turn: its last answer tells how it finished, or failed.
    fn is_last(&self) -> bool {
        let finish = self.data["finish"].as_str().is_some_and(|f| f != "tool-calls" && f != "unknown")
            || self.data["error"].is_object();
        self.kind == "assistant" && self.data["role"] == "assistant" && finish
    }
}

impl Database {
    /// Reads the messages that are new. One that was still being written last time has a newer `time_updated` now and is
    /// read again.
    pub(super) fn messages(
        &self,
        ingester: &mut Ingester,
        tx: &Transaction,
        session: &str,
        reading: &mut Reading,
    ) -> Res<()> {
        let src = &reading.pass.src;
        let from = src.offset as i64;
        let all = (src.used.is_none() && !reading.pass.subagent) || !src.counted;
        let mut rows = self.theirs.prepare_cached(self.tables.messages)?;
        let mut rows = rows.query((session, if all { 0 } else { from }))?;
        while let Some(row) = rows.next()? {
            let Ok(message) = Message::of(row) else { continue };
            let Message { kind, data, .. } = &message;
            let before = reading.used.model.clone();
            if kind == "assistant" {
                // Version 1 has the names beside each other. What it calls a variant is the effort.
                let model = data["model"]["id"].as_str().or(data["modelID"].as_str());
                let now = Choice::new(model, data["model"]["variant"].as_str().or(data["variant"].as_str()));
                if now.model.is_some() {
                    reading.used = now;
                }
            }
            reading.meter.opencode(kind, data, message.created);
            if message.updated <= from {
                continue; // Read before, and only looked at for its model and its tokens.
            }
            let at = iso(tx, &Value::from(message.created))?;
            if let Some(owner) = reading.pass.owner().filter(|_| !reading.pass.subagent) {
                put_model(tx, &owner, &at, before.as_deref(), reading.used.model.as_deref())?;
            }
            if let Some(agent) = &mut reading.pass.agent {
                agent.seen(&at);
                match kind.as_str() {
                    "assistant" if message.is_last() => agent.running = None,
                    "user" | "assistant" => agent.running = Some(0),
                    "idle" => agent.running = None, // Written when a turn ends, however it ends.
                    _ => {}
                }
                if let Some(role) = data["agent"].as_str() {
                    agent.role = role.into();
                }
            }
            match kind.as_str() {
                "user" => self.prompt(tx, &mut reading.pass, &message, &at)?,
                "assistant" => self.answer(ingester, tx, reading, &message, &at)?,
                // Version 2 writes one when a turn ends, but not when OpenCode itself is closed.
                "idle" => idle(tx, &mut reading.pass, &message, &at)?,
                _ => {}
            }
            let src = &mut reading.pass.src;
            src.offset = src.offset.max(message.updated as u64);
            reading.now(at);
        }
        Ok(())
    }

    /// What a person said.
    fn prompt(&self, tx: &Transaction, pass: &mut Pass, message: &Message, at: &str) -> Res<()> {
        let mut text = message.data["text"].as_str().unwrap_or_default().to_string();
        let mut files = message.data["files"].clone();
        if text.is_empty() && files.is_null() {
            // Version 1. OpenCode adds parts of its own, which it marks.
            let parts = parts(&self.theirs, &self.tables, &message.id)?;
            let typed = parts.iter().filter(|p| p["type"] == "text" && p["synthetic"] != true && p["ignored"] != true);
            text = typed.filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n\n");
            files = Value::from(parts);
        }
        text = pictures::signed(pictures::count(Agent::OpenCode, &files), &text);
        if !text.trim().is_empty() {
            said_in(tx, pass, "user", text.trim(), at, &message.id)?;
        }
        Ok(())
    }

    /// What the agent said, thought and did.
    fn answer(
        &self,
        ingester: &mut Ingester,
        tx: &Transaction,
        reading: &mut Reading,
        message: &Message,
        at: &str,
    ) -> Res<()> {
        let Message { id, data, .. } = message;
        let Reading { pass, turn, .. } = &mut *reading;
        *turn = live::Turn::default(); // The tools of the answer before this one are over.
        let parts = all_parts(&self.theirs, &self.tables, id, data)?;
        // Until then what has no end is still running.
        let (completed, over) =
            (&data["time"]["completed"], data["time"]["completed"].is_number() || data["error"].is_object());
        let mut text = Vec::new();
        for (ix, part) in parts.iter().enumerate() {
            match part["type"].as_str() {
                Some("text") => text.extend(part["text"].as_str().map(str::trim).filter(|t| !t.is_empty())),
                Some("tool") => {
                    let runs = part["state"]["status"] == "running";
                    if let Some(tools) = pass.agent.as_mut().and_then(|agent| agent.running.as_mut()).filter(|_| runs) {
                        *tools += 1;
                        let name = part["name"].as_str().or(part["tool"].as_str()).unwrap_or_default();
                        turn.take(uses(&format!("{id}.{ix}"), name, &part["state"]["input"]), message.updated / 1000);
                    }
                    if let Some(owner) = pass.owner() {
                        put_worked(tx, &owner, at)?;
                    }
                    if !ingester.only_notes {
                        tool(ingester, tx, pass, part, at)?
                    }
                }
                Some("reasoning") => {
                    if let (Some((text, ms)), Some(owner)) = (thought(Agent::OpenCode, part), pass.owner())
                        && (ms.is_some() || over)
                    {
                        // With the time of its message, or it would count for the next one.
                        put_thought(tx, &owner, &format!("{id}.{ix}"), at, (text.as_str(), ms))?;
                    }
                }
                _ => {}
            }
        }
        if !text.is_empty() {
            said_in(tx, pass, "assistant", &text.join("\n\n"), at, id)?;
        }
        if let Some(owner) = pass.owner().filter(|_| message.is_last() && completed.is_number()) {
            end_turn(tx, &owner, &iso(tx, completed)?, None)?;
        }
        reading.now(iso(tx, completed)?); // Its words are whole now, and the time of the message stays.
        Ok(())
    }
}

/// A turn ended.
fn idle(tx: &Transaction, pass: &mut Pass, message: &Message, at: &str) -> Res<()> {
    if let Some(owner) = pass.owner() {
        end_turn(tx, &owner, at, None)?;
    }
    match message.data["outcome"].as_str() {
        Some("succeeded") => pass.last.answers(at),
        Some("interrupted") => pass.last.stops(at, Why::Stopped, None),
        _ => {
            let error = &message.data["error"];
            let credit = error["type"].as_str().is_some_and(|kind| NO_CREDIT.contains(&kind));
            let until =
                error["retryAfterMs"].as_i64().filter(|_| credit).map(|ms| (message.created.saturating_add(ms)) / 1000);
            pass.last.fails(at, if credit { Why::Credit } else { Why::Error }, until, &error["message"])
        }
    }
    Ok(())
}

/// A tool call that edited a file, applied a patch or ran a command.
fn tool(ingester: &mut Ingester, tx: &Transaction, pass: &mut Pass, part: &Value, at: &str) -> Res<()> {
    let (input, state) = (&part["state"]["input"], &part["state"]);
    match part["name"].as_str().or(part["tool"].as_str()) {
        Some("edit" | "write") => {
            if let Some(path) = input["path"].as_str().or(input["filePath"].as_str()) {
                ingester.edited(tx, pass, path, at)?;
            }
        }
        Some("patch" | "apply_patch") => {
            for file in patched(input["patchText"].as_str().unwrap_or_default()).collect::<Vec<_>>() {
                ingester.edited(tx, pass, &file, at)?;
            }
        }
        Some("shell" | "bash") if state["status"] == "completed" => {
            let Some(command) = input["command"].as_str().filter(|c| can_commit(c)) else { return Ok(()) };
            let cwd = input["workdir"].as_str().unwrap_or(&pass.src.cwd).to_string();
            let output: Vec<&str> =
                state["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            let output = state["output"].as_str().map_or_else(|| output.join("\n"), str::to_string);
            let from = part["time"]["created"]
                .as_f64()
                .or(state["time"]["start"].as_f64())
                .map_or(0, |ms| (ms / 1000.) as i64);
            // The message can be much older than what the command did.
            let end = [&part["time"]["completed"], &state["time"]["end"]].into_iter().find(|end| end.is_number());
            let end = end.map(|end| iso(tx, end)).transpose()?.filter(|end| !end.is_empty());
            ingester.commits_of(
                tx,
                pass,
                Run { command, cwd: &cwd, from, output: &output },
                end.as_deref().unwrap_or(at),
            )?;
        }
        _ => {}
    }
    Ok(())
}
