//! The pictures that a person sent with a message. The secret filter cannot read a picture, so the graph only knows how many
//! there were, as signs before the words. A picture itself stays in the agent's transcript and is read there when somebody
//! looks at it.

use crate::ingest::{Agent, open};
use crate::{opencode, steps};
use regex::bytes::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::io::{BufRead, Read as _};
use std::path::{Path, PathBuf};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Stands before the words of a message, on a line of its own for each picture.
const SIGN: &str = "[Picture]";
/// Longest row that is read for its pictures. An agent takes a few MB at most.
const ROW: u64 = 200_000_000;

/// How many pictures a message has, and its words.
pub fn split(body: &str) -> (usize, &str) {
    let (mut count, mut words) = (0, body);
    while let Some(rest) = words.strip_prefix(SIGN).filter(|rest| rest.is_empty() || rest.starts_with('\n')) {
        (count, words) = (count + 1, rest.trim_start_matches('\n'));
    }
    (count, words)
}

/// What a list or a title says for a message.
pub fn words(body: &str) -> &str {
    match split(body) {
        (count, "") if count > 0 => "Picture",
        (_, words) => words,
    }
}

/// The body of a message with so many pictures. Words that only name them, such as `[Image #1]`, are left out.
pub(crate) fn signed(count: usize, words: &str) -> String {
    let mut rest = words.trim();
    while let Some((_, more)) = rest.strip_prefix("[Image #").and_then(|rest| rest.split_once(']')).filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit())) {
        rest = more.trim_start();
    }
    let words = if count > 0 && rest.is_empty() { "" } else { words };
    (format!("{SIGN}\n").repeat(count) + words).trim_end().into()
}

/// One picture as a row names it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Named<'a> {
    /// Base64, also with `data:image/png;base64,` before it.
    Here(&'a str),
    File(&'a str),
    /// In an earlier row of a Copilot transcript.
    Asset(&'a str),
    /// On the network, or nowhere.
    Away,
}

/// The pictures that a person's row holds itself. For OpenCode this is the list of the files of a message.
fn named(agent: Agent, row: &Value) -> Vec<Named<'_>> {
    fn list(value: &Value) -> impl Iterator<Item = &Value> {
        value.as_array().into_iter().flatten()
    }
    fn at(url: Option<&str>) -> Named<'_> {
        match url {
            Some(url) if url.starts_with("data:") => Named::Here(url),
            Some(url) => url.strip_prefix("file://").map_or(Named::Away, Named::File),
            None => Named::Away,
        }
    }
    let is_picture = |mime: &Value| mime.as_str().is_some_and(|mime| mime.starts_with("image/"));
    match agent {
        Agent::Claude => {
            // The second is a message that was sent while the agent worked.
            let content = if row["type"] == "attachment" { &row["attachment"]["prompt"] } else { &row["message"]["content"] };
            list(content).filter(|part| part["type"] == "image").map(|part| part["source"]["data"].as_str().map_or(Named::Away, Named::Here)).collect()
        }
        Agent::Codex => list(&row["payload"]["content"]).filter(|part| part["type"] == "input_image").map(|part| at(part["image_url"].as_str())).collect(),
        Agent::Copilot => {
            let ends = |path: &str| {
                let end = path.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase());
                matches!(end.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
            };
            let one = |part: &Value| is_picture(&part["mimeType"]) || part["type"] == "file" && part["path"].as_str().is_some_and(ends);
            fn place(part: &Value) -> Named<'_> {
                let field = |name| part.get(name).and_then(Value::as_str);
                field("data").map(Named::Here).or(field("assetId").map(Named::Asset)).or(field("path").map(Named::File)).unwrap_or(Named::Away)
            }
            list(&row["data"]["attachments"]).filter(|part| one(part)).map(place).collect()
        }
        // Version 2 has the bytes in `data`, version 1 an address.
        Agent::OpenCode => list(row).filter(|file| is_picture(&file["mime"])).map(|file| file["data"].as_str().map_or_else(|| at(file["url"].as_str()), Named::Here)).collect(),
        Agent::Antigravity | Agent::Kiro => Vec::new(),
    }
}

pub(crate) fn count(agent: Agent, row: &Value) -> usize {
    named(agent, row).len()
}

pub enum Picture {
    Bytes(Vec<u8>),
    File(PathBuf),
    /// The transcript does not have it.
    Gone,
}

/// Where the pictures of one message are.
pub struct Place {
    agent: Agent,
    path: String,
    key: String,
}

/// By the row number of a message. None when it was not read on this computer.
pub fn place(conn: &Connection, message: i64) -> rusqlite::Result<Option<Place>> {
    let found: Option<(String, String)> = conn
        .prepare_cached("SELECT n.id, e.dst FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.rowid = ?1")?
        .query_row(params![message], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((id, owner)) = found else { return Ok(None) };
    let key = id.rsplit(':').next().unwrap_or_default().to_string();
    Ok(steps::transcript(conn, &owner)?.0.map(|path| Place { agent: Agent::of_source(&path), path, key }))
}

impl Place {
    /// Reads them, which can take a while. One row can hold many MB, and nothing of it is kept.
    pub fn read(&self) -> Res<Vec<Picture>> {
        if self.agent == Agent::OpenCode {
            let Some((db, _)) = self.path.rsplit_once('#') else { return Ok(Vec::new()) };
            let files = opencode::files(Path::new(db), &self.key)?;
            return Ok(named(self.agent, &files).into_iter().map(|one| self.picture(one, 0)).collect());
        }
        let (Some(path), Some(start)) = (steps::file(&self.path), self.key.split_once('.').and_then(|(row, _)| row.parse().ok())) else { return Ok(Vec::new()) };
        let mut line = Vec::new();
        open(&path, start)?.take(ROW).read_until(b'\n', &mut line)?;
        let row: Value = serde_json::from_slice(&line)?;
        drop(line);
        Ok(named(self.agent, &row).into_iter().map(|one| self.picture(one, start)).collect())
    }

    fn picture(&self, one: Named, start: u64) -> Picture {
        let bytes = |text: &str| data_encoding::BASE64.decode(text.split_once(";base64,").map_or(text, |(_, data)| data).as_bytes()).ok();
        let found = match one {
            Named::Here(text) => bytes(text).map(Picture::Bytes),
            Named::File(path) => local(path).map(Picture::File),
            Named::Asset(id) => self.asset(id, start).ok().flatten().and_then(|row| bytes(row["data"]["data"].as_str()?)).map(Picture::Bytes),
            Named::Away => None,
        };
        found.unwrap_or(Picture::Gone)
    }

    /// Copilot writes the bytes once, before the first message that has them.
    fn asset(&self, id: &str, before: u64) -> Res<Option<Value>> {
        let asset = Regex::new(r#""type":"session\.binary_asset""#)?;
        let Some(path) = steps::file(&self.path) else { return Ok(None) };
        let (mut rows, mut line) = (open(&path, 0)?.take(before), Vec::new());
        while rows.read_until(b'\n', &mut line)? > 0 {
            if asset.is_match(&line) {
                let row: Value = serde_json::from_slice(&line).unwrap_or_default();
                if row["data"]["assetId"] == id {
                    return Ok(Some(row));
                }
            }
            line.clear();
        }
        Ok(None)
    }
}

/// A file of this computer. The name of another one would have Windows log in there.
fn local(path: &str) -> Option<PathBuf> {
    // `file:///C:/a.png` begins with the drive after one more slash.
    let path = path.strip_prefix('/').filter(|path| path.as_bytes().get(1) == Some(&b':')).unwrap_or(path);
    let away = path.len() > 1 && path.bytes().take(2).all(|c| matches!(c, b'/' | b'\\'));
    let path = PathBuf::from(path);
    (!away && path.is_absolute() && path.is_file()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::Ingester;
    use crate::store::Store;
    use serde_json::json;

    const ID: &str = "00000000-0000-4000-8000-000000000001";

    /// The text of a message in the graph, and its pictures.
    type Sent = (String, Vec<Option<Vec<u8>>>);

    /// Reads made-up rows and gives the messages with their pictures, in the order of their times.
    fn read(agent: Agent, name: &str, rows: &[Value]) -> (Store, PathBuf, Vec<Sent>) {
        let dir = std::env::temp_dir().join(format!("agentmind-sent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = match agent {
            Agent::Copilot => dir.join(".copilot").join("session-state").join(ID).join("events.jsonl"),
            Agent::Codex => dir.join(".codex").join("sessions").join(format!("rollout-2026-01-31T01-02-03-{ID}.jsonl")),
            _ => dir.join(".claude").join("projects").join("shop").join(format!("{ID}.jsonl")),
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = rows.iter().enumerate().map(|(n, row)| {
            let mut row = row.clone();
            row["timestamp"] = json!(format!("2026-01-31T10:00:{n:02}.000Z"));
            format!("{row}\n")
        }).collect();
        std::fs::write(&path, text).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        Ingester::new().file(&mut store, agent, &path).unwrap();
        let found = sent(&store);
        (store, dir, found)
    }

    fn sent(store: &Store) -> Vec<Sent> {
        let mut said = store.conn.prepare("SELECT rowid, body FROM node WHERE kind = 'message' ORDER BY at, rowid").unwrap();
        let said: Vec<(i64, String)> = said.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        let bytes = |picture| match picture {
            Picture::Bytes(bytes) => Some(bytes),
            Picture::File(path) => std::fs::read(path).ok(),
            Picture::Gone => None,
        };
        said.into_iter().map(|(key, body)| {
            let pictures = if split(&body).0 > 0 { place(&store.conn, key).unwrap().unwrap().read().unwrap() } else { Vec::new() };
            (body, pictures.into_iter().map(bytes).collect())
        }).collect()
    }

    fn title(store: &Store) -> String {
        store.conn.query_row("SELECT label FROM node WHERE kind = 'session'", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn signs_are_told_from_words() {
        assert_eq!(signed(2, "Why?\n\nTell me."), "[Picture]\n[Picture]\nWhy?\n\nTell me.");
        assert_eq!(split("[Picture]\n[Picture]\nWhy?\n\nTell me."), (2, "Why?\n\nTell me."));
        assert_eq!([signed(1, ""), signed(1, "[Image #1] "), signed(0, "[Image #1]"), signed(1, "[Image #1] red")], ["[Picture]", "[Picture]", "[Image #1]", "[Picture]\n[Image #1] red"]);
        assert_eq!([words("[Picture]"), words("[Picture]\nWhy?"), words(""), words("[Picture] of a cat")], ["Picture", "Why?", "", "[Picture] of a cat"]);
    }

    #[test]
    fn pictures_of_claude_code_are_found_again_and_never_stored() {
        let image = |data: &str| json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}});
        let text = |text: &str| json!({"type":"text","text":text});
        let user = |content: Value| json!({"type":"user","message":{"content":content}});
        let rows = [
            user(json!([image("b25l")])),
            user(json!([text("What is this?"), image("dHdv"), image("not base64")])),
            json!({"type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","prompt":[text("And this?"), image("dGhyZWU=")]}}),
            user(json!([{"type":"tool_result","tool_use_id":"a","content":[image("Zm91cg==")]}])),
            json!({"type":"user","isMeta":true,"message":{"content":[text("[Image: source: /made/up.png]"), image("Zml2ZQ==")]}}),
        ];
        let (mut store, dir, found) = read(Agent::Claude, "claude", &rows);
        let expected = vec![
            ("[Picture]".to_string(), vec![Some(b"one".to_vec())]),
            ("[Picture]\n[Picture]\nWhat is this?".into(), vec![Some(b"two".to_vec()), None]),
            ("[Picture]\nAnd this?".into(), vec![Some(b"three".to_vec())]),
        ];
        assert_eq!(found, expected);
        assert_eq!(title(&store), "Picture");
        // A graph from before it knew pictures gets them when the session is opened, and only once.
        store.conn.execute_batch(
            "DELETE FROM edge WHERE src IN (SELECT id FROM node WHERE body = '[Picture]'); DELETE FROM node WHERE body = '[Picture]';
             UPDATE node SET body = 'What is this?' WHERE body LIKE '%What is this?'; DELETE FROM meta WHERE key = 'pictures';",
        ).unwrap();
        drop(store);
        store = Store::open(&dir.join("graph.db")).unwrap();
        let owner = format!("session:{ID}");
        let notes = steps::unnoted(&store.conn, &owner).unwrap().unwrap().read().unwrap().unwrap();
        assert!(notes.save(&mut store).unwrap());
        assert_eq!(sent(&store), expected);
        assert!(steps::unnoted(&store.conn, &owner).unwrap().is_none());
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pictures_of_codex_and_copilot_are_found_again() {
        let part = |kind: &str, name: &str, value: &str| json!({"type":kind, name:value});
        let user = |content: Value| json!({"type":"response_item","payload":{"type":"message","role":"user","content":content}});
        let (store, dir, found) = read(Agent::Codex, "codex", &[
            user(json!([part("input_text", "text", "<image name=[Image #1]>"), part("input_image", "image_url", "data:image/png;base64,b25l"), part("input_text", "text", "</image>"), part("input_text", "text", "Why?")])),
            user(json!([part("input_image", "image_url", "https://a.example/a.png")])),
        ]);
        assert_eq!(found, [("[Picture]\nWhy?".to_string(), vec![Some(b"one".to_vec())]), ("[Picture]".into(), vec![None])]);
        assert_eq!(title(&store), "Why?");
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();

        let file = std::env::temp_dir().join(format!("agentmind-sent-{}.png", std::process::id()));
        std::fs::write(&file, "file").unwrap();
        let user = |content: &str, attachments: Value| json!({"type":"user.message","data":{"content":content,"attachments":attachments}});
        let (store, dir, found) = read(Agent::Copilot, "copilot", &[
            json!({"type":"session.binary_asset","data":{"assetId":"sha256:a","data":"YXNzZXQ=","mimeType":"image/png","type":"image"}}),
            user("Why?", json!([{"type":"blob","mimeType":"image/png","assetId":"sha256:a"}, {"type":"blob","mimeType":"image/png","data":"b25l"}, {"type":"file","path":"/made/up.rs"}])),
            user("", json!([{"type":"file","path":file}, {"type":"file","path":"//evil.example/a.png"}])),
        ]);
        assert_eq!(found, [
            ("[Picture]\n[Picture]\nWhy?".to_string(), vec![Some(b"asset".to_vec()), Some(b"one".to_vec())]),
            ("[Picture]\n[Picture]".into(), vec![Some(b"file".to_vec()), None]),
        ]);
        drop(store);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
