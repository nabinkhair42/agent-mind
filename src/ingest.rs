//! Reads the transcripts agents already write to disk and turns them into graph nodes.
//! It never contacts an agent, so it costs no credit and interrupts nothing.

use crate::store::{Source, Store, clip, load_source, put_edge, put_node, save_source};
use regex::Regex;
use rusqlite::{Transaction, TransactionBehavior};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
}

/// Transcript files, newest last. A missing folder just means that agent is not installed.
pub fn transcripts(claude: &Path, codex: &Path) -> Vec<(Agent, PathBuf)> {
    // shortcut: Claude subagent transcripts (deeper folders) are skipped, add them when their edits are missed.
    let mut found = Vec::new();
    collect(&claude.join("projects"), 1, Agent::Claude, &mut found);
    collect(&codex.join("sessions"), 3, Agent::Codex, &mut found);
    found
}

fn collect(dir: &Path, depth: u8, agent: Agent, out: &mut Vec<(Agent, PathBuf)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth > 0 {
                collect(&path, depth - 1, agent, out);
            }
        } else if depth == 0 && path.extension().is_some_and(|e| e == "jsonl") {
            out.push((agent, path));
        }
    }
}

pub struct Ingester {
    projects: HashMap<String, String>,
}

impl Ingester {
    pub fn new() -> Self {
        Self { projects: HashMap::new() }
    }

    /// Reads whatever was added to one transcript since last time. Returns false if nothing was.
    pub fn file(&mut self, store: &mut Store, agent: Agent, path: &Path) -> Res<bool> {
        let size = path.metadata()?.len();
        let key = path.to_string_lossy();
        let known: Option<i64> =
            store.conn.query_row("SELECT max(offset) FROM source WHERE path = ?1", [&key], |r| r.get(0))?;
        if known == Some(size as i64) {
            return Ok(false);
        }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut src = load_source(&tx, &key)?;
        if size < src.offset {
            src = Source::default(); // The file was rewritten; node ids are stable, so rereading is safe.
        }
        let start = src.offset;
        if src.session.is_empty() {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            // Codex names files rollout-<time>-<uuid>; Claude uses the bare uuid.
            src.session = stem.get(stem.len().saturating_sub(36)..).unwrap_or(&stem).to_string();
        }
        let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
        reader.seek(SeekFrom::Start(start))?;
        let (mut line, mut last_at) = (Vec::new(), String::new());
        loop {
            line.clear();
            reader.read_until(b'\n', &mut line)?;
            if line.last() != Some(&b'\n') {
                break; // End of file, or a row still being written: leave it for the next pass.
            }
            let row_start = src.offset;
            src.offset += line.len() as u64;
            let Ok(text) = std::str::from_utf8(&line) else { continue };
            if !wanted(agent, text) {
                continue;
            }
            let Ok(row) = serde_json::from_str::<Value>(text) else { continue };
            let events = match agent {
                Agent::Claude => claude_events(&row, &mut src),
                Agent::Codex => codex_events(&row, &mut src),
            };
            if events.is_empty() {
                continue;
            }
            let at = row["timestamp"].as_str().unwrap_or_default();
            if at > last_at.as_str() {
                last_at = at.to_string();
            }
            let project = self.project(&src.cwd);
            for (i, event) in events.into_iter().enumerate() {
                write_event(&tx, event, &mut src, &project, at, &format!("{row_start}.{i}"))?;
            }
        }
        if src.offset != start {
            if !last_at.is_empty() {
                let (session, project) = (format!("session:{}", src.session), self.project(&src.cwd));
                let title = if src.title.is_empty() { "Untitled session" } else { &src.title };
                put_node(&tx, &format!("project:{project}"), "project", &project, "", &last_at)?;
                put_node(&tx, &session, "session", title, "", &last_at)?;
                put_edge(&tx, &session, "in", &format!("project:{project}"))?;
            }
            save_source(&tx, &key, &src)?;
        }
        tx.commit()?;
        Ok(src.offset != start)
    }

    /// The git remote names a project the same way on every machine; a plain folder falls back to its name.
    fn project(&mut self, cwd: &str) -> String {
        if let Some(p) = self.projects.get(cwd) {
            return p.clone();
        }
        let remote = Command::new("git").args(["-C", cwd, "config", "--get", "remote.origin.url"]).output();
        let remote = remote.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let name = if remote.is_empty() {
            let folder = cwd.rsplit(['/', '\\']).next().filter(|f| !f.is_empty()).unwrap_or("unknown");
            format!("local/{folder}")
        } else {
            normalize_remote(&remote)
        };
        self.projects.insert(cwd.to_string(), name.clone());
        name
    }
}

#[derive(Debug, PartialEq)]
enum Event {
    Said(&'static str, String),
    Edited(String),
    Committed(String, String),
}

fn write_event(tx: &Transaction, event: Event, src: &mut Source, project: &str, at: &str, n: &str) -> rusqlite::Result<()> {
    let session = format!("session:{}", src.session);
    match event {
        Event::Said(who, text) => {
            if src.title.is_empty() && who == "user" {
                src.title = clip(text.lines().next().unwrap_or_default(), 80);
            }
            let id = format!("message:{}:{n}", src.session);
            put_node(tx, &id, "message", who, &text, at)?;
            put_edge(tx, &id, "said_in", &session)
        }
        Event::Edited(path) => {
            let path = path.strip_prefix(src.cwd.as_str()).unwrap_or(&path).trim_start_matches(['/', '\\']);
            let id = format!("file:{project}:{path}");
            put_node(tx, &id, "file", path, "", at)?;
            put_edge(tx, &session, "edited", &id)
        }
        Event::Committed(hash, message) => {
            let id = format!("commit:{project}:{hash}");
            put_node(tx, &id, "commit", &format!("{hash} {message}"), "", at)?;
            put_edge(tx, &session, "committed", &id)
        }
    }
}

/// Cheap check that avoids parsing the large bookkeeping rows that make up most of a transcript.
fn wanted(agent: Agent, line: &str) -> bool {
    match agent {
        Agent::Claude => ["\"type\":\"user\"", "\"type\":\"assistant\"", "\"type\":\"ai-title\"", "\"type\":\"custom-title\""]
            .iter()
            .any(|t| line.contains(t)),
        Agent::Codex => ["\"response_item\"", "\"session_meta\"", "\"turn_context\""].iter().any(|t| line.contains(t)),
    }
}

fn claude_events(row: &Value, src: &mut Source) -> Vec<Event> {
    let mut out = Vec::new();
    match row["type"].as_str() {
        Some("custom-title") => {
            src.title = redact(row["customTitle"].as_str().unwrap_or_default());
            src.custom_title = true;
        }
        Some("ai-title") if !src.custom_title => src.title = redact(row["aiTitle"].as_str().unwrap_or_default()),
        Some(who @ ("user" | "assistant")) => {
            if row["isMeta"] == true || row["isSidechain"] == true {
                return out;
            }
            if src.cwd.is_empty() {
                src.cwd = row["cwd"].as_str().unwrap_or_default().to_string();
            }
            let human = matches!(row["origin"]["kind"].as_str(), None | Some("human"));
            let who = if who == "user" { "user" } else { "assistant" };
            let content = &row["message"]["content"];
            if let Some(text) = content.as_str().filter(|_| human) {
                out.extend(said(who, text));
            }
            for part in content.as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") if human => out.extend(said(who, part["text"].as_str().unwrap_or_default())),
                    Some("tool_use") if matches!(part["name"].as_str(), Some("Edit" | "Write" | "NotebookEdit")) => {
                        let input = &part["input"];
                        let path = input["file_path"].as_str().or(input["notebook_path"].as_str());
                        out.extend(path.map(|p| Event::Edited(p.to_string())));
                    }
                    Some("tool_result") => commits(&part["content"], &mut out),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

fn codex_events(row: &Value, src: &mut Source) -> Vec<Event> {
    static PATCH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\*\*\* (?:Add|Update|Delete) File: ([^\n"\\]+)"#).unwrap());
    let (mut out, p) = (Vec::new(), &row["payload"]);
    match row["type"].as_str() {
        Some("session_meta" | "turn_context") if src.cwd.is_empty() => {
            src.cwd = p["cwd"].as_str().unwrap_or_default().to_string();
        }
        Some("response_item") => match p["type"].as_str() {
            Some("message") => {
                let who = match p["role"].as_str() {
                    Some("user") => "user",
                    Some("assistant") => "assistant",
                    _ => return out,
                };
                for part in p["content"].as_array().into_iter().flatten() {
                    out.extend(said(who, part["text"].as_str().unwrap_or_default()));
                }
            }
            Some("custom_tool_call" | "function_call") => {
                let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
                out.extend(PATCH.captures_iter(input).map(|c| Event::Edited(c[1].trim().to_string())));
            }
            Some("custom_tool_call_output" | "function_call_output") => commits(&p["output"], &mut out),
            _ => {}
        },
        _ => {}
    }
    out
}

/// Finds the line git prints after a commit: `[main 1a2b3c4] Message`.
// shortcut: `git commit -q` prints nothing and is missed, read `git log` if that matters.
fn commits(output: &Value, out: &mut Vec<Event>) {
    static COMMIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\[[^\[\]\n]+ ([0-9a-f]{7,40})\] (.+)$").unwrap());
    let texts = output.as_str().into_iter().chain(output.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()));
    for text in texts {
        out.extend(COMMIT.captures_iter(text).map(|c| Event::Committed(c[1].to_string(), redact(c[2].trim()))));
    }
}

/// Drops text the tools inject into the conversation, then removes secrets.
fn said(who: &'static str, text: &str) -> Option<Event> {
    let mut text = text.trim();
    while let Some(rest) = text.strip_prefix("<system-reminder>") {
        text = rest.split_once("</system-reminder>")?.1.trim();
    }
    let injected = who == "user" && (text.starts_with('<') || text.starts_with("# AGENTS.md instructions"));
    (!text.is_empty() && !injected).then(|| Event::Said(who, clip(&redact(text), 8000)))
}

/// Removes common secret formats before anything is stored.
// shortcut: pattern-based, so an unusual secret can get through; add its pattern here.
pub fn redact(text: &str) -> String {
    static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)|\b(?:sk|pk|rk|whsec)[-_][A-Za-z0-9_-]{16,}|\bgh[a-z]_[A-Za-z0-9]{20,}|\bgithub_pat_\w{20,}|\bglpat-[\w-]{16,}|\bnpm_[A-Za-z0-9]{30,}|\b(?:AKIA|ASIA)[A-Z0-9]{16}\b|\bAIza[\w-]{30,}|\bxox[a-z]-[\w-]{10,}|\beyJ[\w-]{8,}\.[\w-]{8,}\.[\w-]*",
        )
        .unwrap()
    });
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)((?:password|passwd|secret|token|api[_-]?key|access[_-]?key)["']?\s*[:=]\s*["']?|\bbearer\s+|://[^\s/:@]+:)([^\s"'@,;]{6,})"#,
        )
        .unwrap()
    });
    NAMED.replace_all(&KNOWN.replace_all(text, "[secret removed]"), "$1[secret removed]").into_owned()
}

/// `git@github.com:me/app.git` and `https://user:pw@github.com/me/app` both become `github.com/me/app`.
fn normalize_remote(url: &str) -> String {
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split_once('@').map_or(url, |(_, rest)| rest);
    url.trim_end_matches('/').trim_end_matches(".git").replacen(':', "/", 1).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn setup(name: &str) -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("agentmind-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        (dir, store)
    }

    fn now(store: &Store) -> String {
        store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn claude_session_is_read_incrementally() {
        let (dir, mut store) = setup("claude");
        let at = now(&store);
        let path = dir.join("11111111-1111-1111-1111-111111111111.jsonl");
        let mut f = File::create(&path).unwrap();
        for row in [
            serde_json::json!({"type":"user","timestamp":at,"cwd":"/none/shop","message":{"content":"<system-reminder>x</system-reminder>Add coupon support"}}),
            serde_json::json!({"type":"user","isMeta":true,"timestamp":at,"message":{"content":"hidden meta"}}),
            serde_json::json!({"type":"ai-title","aiTitle":"Coupon support"}),
            serde_json::json!({"type":"assistant","timestamp":at,"message":{"content":[{"type":"text","text":"Coupons now work at checkout"},{"type":"tool_use","name":"Edit","input":{"file_path":"/none/shop/src/cart.rs"}}]}}),
            serde_json::json!({"type":"user","timestamp":at,"message":{"content":[{"type":"tool_result","content":"[main 1a2b3c4] Add coupons\n 1 file changed"}]}}),
        ] {
            writeln!(f, "{row}").unwrap();
        }
        let half = serde_json::json!({"type":"assistant","timestamp":at,"message":{"content":[{"type":"text","text":"Expiry dates too"}]}}).to_string();
        write!(f, "{}", &half[..40]).unwrap();

        let mut ingester = Ingester::new();
        assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
        let recent = store.recent("shop", 24).unwrap();
        for want in ["## Coupon support", "local/shop", "1a2b3c4 Add coupons", "src/cart.rs", "Coupons now work"] {
            assert!(recent.contains(want), "missing {want} in {recent}");
        }
        assert!(store.search("hidden", "").unwrap().contains("Nothing found"));
        assert!(store.search("expiry", "").unwrap().contains("Nothing found"));
        assert!(!ingester.file(&mut store, Agent::Claude, &path).unwrap(), "a half-written row is not progress");

        writeln!(f, "{}", &half[40..]).unwrap();
        assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
        assert!(store.search("expiry", "shop").unwrap().contains("Expiry dates too"));
        assert!(store.search("expiry", "other-project").unwrap().contains("Nothing found"));
        let log = store.session("session:11111111-1111-1111-1111-111111111111", 50).unwrap();
        assert_eq!(log.matches("] assistant:").count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_session_is_read() {
        let (dir, mut store) = setup("codex");
        let at = now(&store);
        let path = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
        let mut f = File::create(&path).unwrap();
        for payload in [
            serde_json::json!({"type":"message","role":"developer","content":[{"text":"system text"}]}),
            serde_json::json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
            serde_json::json!({"type":"message","role":"user","content":[{"text":"Fix the login bug"}]}),
            serde_json::json!({"type":"custom_tool_call","input":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}),
            serde_json::json!({"type":"custom_tool_call_output","output":[{"type":"text","text":"[fix/login abcdef1] Fix login"}]}),
        ] {
            if f.metadata().unwrap().len() == 0 {
                writeln!(f, "{}", serde_json::json!({"type":"session_meta","timestamp":at,"payload":{"cwd":"/none/web"}})).unwrap();
            }
            writeln!(f, "{}", serde_json::json!({"type":"response_item","timestamp":at,"payload":payload})).unwrap();
        }
        assert!(Ingester::new().file(&mut store, Agent::Codex, &path).unwrap());
        let recent = store.recent("", 1).unwrap();
        for want in ["## Fix the login bug", "session:22222222-2222-2222-2222-222222222222", "local/web", "src/login.rs", "abcdef1 Fix login"] {
            assert!(recent.contains(want), "missing {want} in {recent}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn secrets_are_removed() {
        let ghp = format!("ghp_{}", "a1".repeat(18));
        for text in [
            format!("use {ghp} now"),
            "PASSWORD=hunter2hunter2".into(),
            r#"{"api_key": "abcdef123456"}"#.into(),
            "postgres://me:hunter2hunter2@db/x".into(),
            "Authorization: Bearer abcdef123456".into(),
            "-----BEGIN PRIVATE KEY-----\nabcdef123456\n-----END PRIVATE KEY-----".into(),
        ] {
            let clean = redact(&text);
            assert!(clean.contains("[secret removed]"), "{clean}");
            for leak in [ghp.as_str(), "hunter2", "abcdef123456"] {
                assert!(!clean.contains(leak), "{clean}");
            }
        }
        assert_eq!(redact("the token count is 5"), "the token count is 5");
    }

    #[test]
    fn remotes_match_across_machines() {
        for url in ["git@github.com:Me/App.git", "https://user:pw@github.com/me/app", "ssh://git@github.com/me/app.git"] {
            assert_eq!(normalize_remote(url), "github.com/me/app");
        }
    }
}
