//! Cursor's sessions, from the transcripts that its editor and its command line write. Nothing of it is documented, and
//! the reader was never tried with a real Cursor: it knows what `docs/agents.md` lists, and leaves out everything else.

use crate::ingest::{Event, Pass, can_commit, said, texts};
use crate::kiro::{Beside, name};
use crate::models::Choice;
use crate::steps::{Kind, tool};
use regex::Regex;
use rusqlite::{Connection, OpenFlags, Result, Transaction};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

/// In `~/.cursor/projects/<project>`, with `<id>/<id>.jsonl` for each session.
pub(crate) const LOGS: &str = "agent-transcripts";
/// Beside that file, a transcript for each sub-agent.
const HELPERS: &str = "subagents";

/// The folders with transcripts in Cursor's own folder. The others beside them would only cost time.
pub(crate) fn logs(home: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(home.join("projects")).into_iter().flatten().flatten().map(|project| project.path().join(LOGS))
}

/// `depth` counts the folders below `agent-transcripts`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    let file = name(path, 0);
    let Some(id) = file.strip_suffix(".jsonl") else { return false };
    match depth {
        0 => !path.with_extension("").join(&file).exists(), // The older layout.
        1 => name(path, 1) == id,
        // One with the id of its session is a copy of it.
        2 => name(path, 1) == HELPERS && name(path, 2) != id && !path.with_extension("").join(&file).exists(),
        // Only Grok Build gives a sub-agent a folder of its own.
        3 => name(path, 2) == HELPERS && name(path, 1) == id && name(path, 3) != id,
        _ => false,
    }
}

/// Whether a transcript is one of Cursor's, from its path in the form of any system.
pub(crate) fn owns(path: &str) -> bool {
    path.rsplit(['/', '\\']).skip(1).take(4).any(|folder| folder == LOGS)
}

/// The session that started a sub-agent, for the sub-agent's transcript.
pub(crate) fn parent(path: &Path) -> Option<String> {
    (1..3).find(|n| name(path, *n) == HELPERS).map(|n| name(path, n + 1))
}

/// Where the sub-agents of a session are.
pub(crate) fn helpers(path: &Path) -> PathBuf {
    path.with_file_name(HELPERS)
}

/// What no row says: the title, the folder, the model and the times of a session. `editor` is the database of the editor.
pub(crate) fn beside(
    tx: &Transaction,
    path: &Path,
    modified: i64,
    editor: &Path,
    pass: &mut Pass,
) -> Result<(Beside, Choice)> {
    let id = parent(path).unwrap_or_else(|| pass.src.session.clone());
    let about = in_terminal(path, &id).or_else(|| in_editor(editor, &id)).unwrap_or_default();
    let mut beside = Beside::of(tx, &about, modified, pass)?;
    beside.until = Some(beside.changed.clone());
    Ok((beside, Choice::new(about["model"].as_str().filter(|model| *model != "default"), None)))
}

/// The command line has a folder for each session, `chats/<hash>/<id>`. Older ones have no `meta.json` in it. Only in what
/// AgentMind writes itself does that name the model, see `acp/log.rs` of the messaging.
fn in_terminal(path: &Path, id: &str) -> Option<Value> {
    let home = path.ancestors().find(|folder| folder.ends_with(LOGS))?.ancestors().nth(3)?;
    let mut folders = std::fs::read_dir(home.join("chats")).ok()?.flatten().map(|hash| hash.path().join(id));
    let folder = folders.find(|folder| folder.is_dir())?;
    let about: Value = std::fs::read(folder.join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    // The same row holds a key, which stays there.
    let row = "SELECT json_extract(CAST(unhex(value) AS TEXT), '$.name', '$.lastUsedModel') FROM meta WHERE key = ?1";
    let row = look_up(&folder.join("store.db"), row, "0").unwrap_or_default();
    let name = row[0].as_str().filter(|name| *name != "New Agent");
    Some(
        json!({"title": about["title"].as_str().or(name), "cwd": about["cwd"], "created_at": about["createdAtMs"], "updated_at": about["updatedAtMs"], "model": about["model"].as_str().or(row[1].as_str())}),
    )
}

/// The database of the editor can have many GB, so only the one row of the session is looked up, by its key.
fn in_editor(db: &Path, id: &str) -> Option<Value> {
    let row = "SELECT json_extract(CAST(value AS TEXT), '$.name', '$.workspaceIdentifier.uri.fsPath', '$.trackedGitRepos[0].repoPath',
                 '$.createdAt', '$.lastUpdatedAt', '$.modelConfig.modelName') FROM cursorDiskKV WHERE key = 'composerData:' || ?1";
    let row = look_up(db, row, id)?;
    Some(
        json!({"title": row[0], "cwd": row[1].as_str().or(row[2].as_str()), "created_at": row[3], "updated_at": row[4], "model": row[5]}),
    )
}

/// One row of a database of Cursor's or of Antigravity's, which is only read. None when it is not there, or not as expected.
pub(crate) fn look_up(db: &Path, sql: &str, key: &str) -> Option<Value> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    let mut path = db.to_str()?.replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    if cfg!(windows) {
        path = format!("/{}", path.replace('\\', "/"));
    }
    // Without this file nobody has its log open, and SQLite would make one there, also when it only reads.
    let closed = !db.with_file_name(format!("{}-shm", name(db, 0))).exists();
    let theirs =
        Connection::open_with_flags(format!("file:{path}{}", if closed { "?immutable=1" } else { "" }), flags).ok()?;
    theirs.busy_timeout(Duration::from_secs(1)).ok()?;
    let found: String = theirs.query_row(sql, [key], |r| r.get(0)).ok()?;
    serde_json::from_str(&found).ok()
}

/// Gives a row what the reader needs and Cursor leaves out: a prompt has its time only in its text, to the minute, and a
/// tool has no id, so its place in the row is one.
pub(crate) fn complete(tx: &Transaction, row: &mut Value) -> Result<()> {
    static SENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"<timestamp>[A-Za-z]+, ([A-Z][a-z]{2}) (\d{1,2}), (\d{4}), (\d{1,2}):(\d{2}) (AM|PM) \(UTC(?:([+-])(\d{1,2})(?::(\d{2}))?)?\)</timestamp>").expect("a valid pattern")
    });
    let text = texts(&row["message"]["content"]).next().unwrap_or_default();
    let before = text.split(QUERY).next().unwrap_or_default(); // A person can paste one.
    if let Some(sent) = SENT.captures(before).filter(|_| row["role"] == "user") {
        let number = |n: usize| sent.get(n).and_then(|part| part.as_str().parse::<u32>().ok()).unwrap_or_default();
        let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(&sent[1]).map_or(0, |at| at / 3 + 1);
        let hour = number(4) % 12 + if &sent[6] == "PM" { 12 } else { 0 };
        let zone = format!("{}{:02}:{:02}", sent.get(7).map_or("+", |sign| sign.as_str()), number(8), number(9));
        let at = format!("{}-{month:02}-{:02}T{hour:02}:{:02}:00{zone}", &sent[3], number(2), number(5));
        row["timestamp"] =
            tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1)", [at], |r| r.get::<_, Option<String>>(0))?.into();
    }
    for (place, part) in row["message"]["content"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, part)| part["type"] == "tool_use")
    {
        part["id"] = place.to_string().into();
    }
    Ok(())
}

const QUERY: &str = "<user_query>";

/// `{"role", "message": {"content": […]}}` rows, after `complete`. `waiting` are the commands that have not ended.
pub(crate) fn events(row: &Value, waiting: &[(String, u64)]) -> Vec<Event> {
    // No row says that a command ended, but the next one is only written then.
    let mut out: Vec<Event> =
        waiting.iter().map(|(id, _)| Event::Returned { id: id.clone(), output: String::new() }).collect();
    let content = &row["message"]["content"];
    match row["role"].as_str() {
        Some("user") => {
            let text = texts(content).collect::<Vec<_>>().join("\n");
            let typed: Vec<&str> = text
                .split(QUERY)
                .skip(1)
                .filter_map(|part| part.split("</user_query>").next())
                .map(str::trim)
                .collect();
            // Without the tag it can be a person's words, or something that Cursor added.
            let words = if typed.is_empty() {
                text.split("</timestamp>").last().unwrap_or_default().into()
            } else {
                typed.join("\n\n")
            };
            out.extend(said("user", &words, !typed.is_empty()));
        }
        Some("assistant") => {
            // It stands for a thought that the maker of the model keeps to itself.
            let shown =
                |text: &str| text.lines().filter(|line| line.trim() != "[REDACTED]").collect::<Vec<_>>().join("\n");
            out.extend(texts(content).filter_map(|text| said("assistant", &shown(text), false)));
            for Tool { id, name, input } in tools(row) {
                out.push(Event::Worked);
                if let (Kind::Changed, files) = tool(name, input) {
                    out.extend(
                        files.split(", ").filter(|file| !file.is_empty()).map(|file| Event::Edited(file.into())),
                    );
                }
                out.extend(
                    input["command"].as_str().filter(|command| can_commit(command)).map(|_| Event::Called(id.into())),
                );
            }
        }
        _ => {}
    }
    out
}

/// One use of a tool.
pub(crate) struct Tool<'a> {
    /// Empty when the row has none.
    pub id: &'a str,
    pub name: &'a str,
    pub input: &'a Value,
}

/// The tools that one row says were used.
pub(crate) fn tools(row: &Value) -> impl Iterator<Item = Tool<'_>> {
    let parts = row["message"]["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "tool_use");
    parts.filter_map(|part| {
        Some(Tool { id: part["id"].as_str().unwrap_or_default(), name: part["name"].as_str()?, input: &part["input"] })
    })
}

/// How a tool ended, and what it printed, in a row that AgentMind wrote for a session it runs. Cursor has none.
pub(crate) fn ended(row: &Value) -> Option<(bool, &str)> {
    (row["type"] == "tool_ended").then(|| (row["failed"] == true, row["output"].as_str().unwrap_or_default()))
}

/// The folder that one command ran in, when it names one.
pub(crate) fn folder<'a>(row: &'a Value, id: &str) -> Option<&'a str> {
    tools(row).find(|tool| tool.id == id)?.input["working_directory"].as_str()
}

#[cfg(test)]
mod tests;
