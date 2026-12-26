//! The transcript of a Cursor session that runs over the protocol. Cursor writes none for these, so AgentMind keeps one in
//! its own folder, in the form that Cursor's other sessions have. `agentmind::cursor` reads both.

use crate::{Res, is_id};
use agentmind::secrets::clean;
use agentmind::store::{clip, held};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs::{OpenOptions, create_dir_all, read, write};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The folder that stands for the project in Cursor's layout. It also says that a transcript is ours.
pub const PROJECT: &str = "agentmind-acp";
/// The most that is kept of what one tool printed, in characters.
const PRINTED: usize = 100_000;

pub struct Log {
    rows: PathBuf,
    /// The title, the folder, the model and the times, as Cursor keeps them beside a chat.
    about: PathBuf,
    /// Two threads write: the one that sends and the one that reads.
    lock: Mutex<()>,
}

impl Log {
    /// `data` is AgentMind's own folder.
    pub fn open(data: &Path, session: &str, cwd: &str) -> Res<Self> {
        let home = data.join("cursor");
        let folder = home.join("projects").join(PROJECT).join("agent-transcripts").join(session);
        let chat = home.join("chats").join(PROJECT).join(session);
        create_dir_all(&folder)?;
        create_dir_all(&chat)?;
        let log = Self {
            rows: folder.join(format!("{session}.jsonl")),
            about: chat.join("meta.json"),
            lock: Mutex::default(),
        };
        log.note(json!({"cwd": cwd}));
        Ok(log)
    }

    /// Adds to what is known about the session.
    pub fn note(&self, news: Value) {
        let _one = held(&self.lock);
        let mut about: Value = read(&self.about)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_else(|| json!({"createdAtMs": now()}));
        about["updatedAtMs"] = now().into();
        for (name, value) in news.as_object().into_iter().flatten().filter(|(_, value)| !value.is_null()) {
            about[name] = cleaned(value);
        }
        if let Err(e) = write(&self.about, about.to_string()) {
            eprintln!("agentmind: could not note what a Cursor session is called: {e}");
        }
    }

    pub fn person(&self, words: &str) {
        self.row(json!({"role": "user", "message": {"content": [{"type": "text", "text": format!("<user_query>\n{words}\n</user_query>")}]}}));
    }

    pub fn agent(&self, words: &str) {
        self.row(json!({"role": "assistant", "message": {"content": [{"type": "text", "text": words}]}}));
    }

    /// A tool that has ended.
    pub fn tool(&self, id: &str, name: &str, input: Value, failed: bool, output: &str) {
        self.row(json!({"role": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}}));
        self.row(json!({"type": "tool_ended", "id": id, "failed": failed, "output": clip(output, PRINTED)}));
    }

    pub fn ends(&self) {
        self.row(json!({"type": "turn_ended"}));
        self.note(Value::Null);
    }

    fn row(&self, mut row: Value) {
        row["timestamp"] = time().into();
        let _one = held(&self.lock);
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        if let Err(e) =
            options.open(&self.rows).and_then(|mut file| file.write_all(format!("{}\n", cleaned(&row)).as_bytes()))
        {
            eprintln!("agentmind: a part of a Cursor session is lost, because it could not be written down: {e}");
        }
    }
}

/// Removes what AgentMind wrote down about a session. Nothing is there for one of another agent.
pub fn remove(data: &Path, session: &str) {
    let home = data.join("cursor");
    // One name, never a path.
    if !is_id(session) {
        return;
    }
    for folder in [home.join("projects").join(PROJECT).join("agent-transcripts"), home.join("chats").join(PROJECT)] {
        let _ = std::fs::remove_dir_all(folder.join(session));
    }
}

/// Without secrets. Each text by itself, because the filter could take a part of the JSON for one.
fn cleaned(value: &Value) -> Value {
    match value {
        Value::String(text) => clean(text).into(),
        Value::Array(all) => all.iter().map(cleaned).collect(),
        Value::Object(all) => all.iter().map(|(name, value)| (name.clone(), cleaned(value))).collect(),
        other => other.clone(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64)
}

/// As `2026-01-02T03:04:05.000Z`.
fn time() -> String {
    let now = |clock: Connection| clock.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |row| row.get(0));
    Connection::open_in_memory().and_then(now).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_transcript_of_the_deleted_session_goes() {
        let data = std::env::temp_dir().join(format!("agentmind-log-{}", std::process::id()));
        let logs = ["a-1", "a-2"].map(|id| {
            let log = Log::open(&data, id, "/w").unwrap();
            log.person("Hi");
            log
        });
        ["a-1", "", ".", "..", "../agent-transcripts"].iter().for_each(|id| remove(&data, id));
        assert_eq!(logs.each_ref().map(|log| (log.rows.exists(), log.about.exists())), [(false, false), (true, true)]);
        std::fs::remove_dir_all(&data).unwrap();
    }
}
