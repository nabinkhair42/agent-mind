//! Kiro's sessions, which its editor and its command line write in two forms. Neither is documented, and the reader was
//! never tried with a real Kiro: it knows what `docs/agents.md` lists, and leaves out everything else.

use crate::ingest::{Agent, Event, Pass, calls, iso, returned, said, said_in, texts};
use crate::secrets::clean;
use crate::steps::thought;
use crate::store::clip;
use crate::subagents::Subagent;
use regex::bytes::Regex;
use rusqlite::{OptionalExtension, Result, Transaction};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The transcript of the editor and of version 3 of the command line, in a folder named after the session.
const LOG: &str = "messages.jsonl";
/// Beside it, a transcript for each sub-agent.
const HELPERS: &str = "sub-executions";
/// The key of a sub-agent's first message, which is not in its own transcript.
pub(crate) const PROMPT: &str = "prompt";
/// The tool with which a sub-agent gives its answer.
pub(crate) const ANSWER: &str = "subagent_response";
/// The folder of version 2, the older engine of the command line, with `<id>.jsonl` and `<id>.json` for each session.
const CLI: &str = "cli";

/// The name of a file, or of the folder `n` above it.
pub(crate) fn name(path: &Path, n: usize) -> String {
    path.ancestors().nth(n).and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
}

/// `depth` counts the folders below `sessions`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    let (file, top) = (name(path, 0), name(path, depth.into()));
    let hash = top != CLI && !top.starts_with('.');
    match depth {
        1 => top == CLI && file.ends_with(".jsonl"),
        2 => hash && file == LOG && name(path, 1).starts_with("sess_"),
        3 => hash && file.ends_with(".jsonl") && parent(path).is_some_and(|session| session.starts_with("sess_")),
        _ => false,
    }
}

/// Whether a transcript is one of Kiro's, from its path in the form of any system.
pub(crate) fn owns(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let mut next = || parts.next().unwrap_or_default();
    let (file, folder, above) = (next(), next(), next());
    (file == LOG && folder.starts_with("sess_")) || folder == HELPERS || (folder == CLI && above == "sessions")
}

/// The session that started a sub-agent, for the sub-agent's transcript.
pub(crate) fn parent(path: &Path) -> Option<String> {
    (name(path, 1) == HELPERS).then(|| name(path, 2))
}

pub(crate) fn session_id(path: &Path) -> String {
    if name(path, 0) == LOG {
        name(path, 1)
    } else {
        path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// Where the sub-agents of a session are.
pub(crate) fn helpers(path: &Path) -> PathBuf {
    path.with_file_name(HELPERS)
}

/// The file with the title and the folder of a session, which no row names.
pub(crate) fn header(path: &Path) -> PathBuf {
    match path.parent() {
        Some(folder) if parent(path).is_some() => folder.with_file_name("session.json"),
        _ if name(path, 0) == LOG => path.with_file_name("session.json"),
        _ => path.with_extension("json"),
    }
}

/// What the file beside a transcript says, and the times it stands in for: version 2 only notes when a prompt was sent.
/// Cursor's transcripts lack the same, see `crate::cursor`.
pub(crate) struct Beside {
    /// When the last message was said.
    pub said: String,
    created: String,
    /// When version 2 last wrote the file, after a turn.
    updated: String,
    /// When each turn of version 2 ended.
    ends: Vec<String>,
    /// When the transcript last changed.
    pub changed: String,
    /// Up to when a command can have made its commits, where that is not the time of the row that shows its end.
    pub until: Option<String>,
}

impl Beside {
    /// Also gives the session its title and folder. `modified` is in nanoseconds since 1970.
    pub fn read(tx: &Transaction, path: &Path, modified: i64, pass: &mut Pass) -> Result<Self> {
        // It is written anew each time, so it can be caught half written. Then what is known stays.
        let about: Value =
            std::fs::read(header(path)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self::of(tx, &about, modified, pass)
    }

    pub fn of(tx: &Transaction, about: &Value, modified: i64, pass: &mut Pass) -> Result<Self> {
        // It is about the session, also beside the transcript of a sub-agent.
        let title = clean(about["title"].as_str().filter(|_| !pass.subagent).unwrap_or_default());
        if let Some(line) = title.lines().map(str::trim).find(|line| !line.is_empty()) {
            pass.src.title = clip(line, 80);
        }
        if pass.src.cwd.is_empty() {
            pass.src.cwd = about["workspacePaths"][0].as_str().or(about["cwd"].as_str()).unwrap_or_default().into();
        }
        let turns = &about["session_state"]["conversation_metadata"]["user_turn_metadatas"];
        let said = if pass.src.offset == 0 {
            String::new()
        } else {
            tx.query_row(
                "SELECT coalesce(max(at), '') FROM edge WHERE dst = ?1 AND rel = 'said_in'",
                [pass.owner()],
                |r| r.get(0),
            )?
        };
        let created = if pass.subagent { &Value::Null } else { about.get("createdAt").unwrap_or(&about["created_at"]) };
        Ok(Self {
            said,
            created: iso(tx, created)?,
            updated: iso(tx, &about["updated_at"])?,
            ends: turns
                .as_array()
                .into_iter()
                .flatten()
                .map(|turn| iso(tx, &turn["end_timestamp"]))
                .collect::<Result<_>>()?,
            changed: iso(tx, &Value::from(modified / 1_000_000))?,
            until: None,
        })
    }

    /// When a row was written.
    pub fn time(&mut self, tx: &Transaction, row: &Value) -> Result<String> {
        let mut at = iso(tx, &row["timestamp"])?;
        if at.is_empty() {
            at = iso(tx, &row["data"]["meta"]["timestamp"])?;
        }
        if row["kind"] == "ToolResults" && at.is_empty() {
            // The end of the turn, or now while it goes on. It must not be too early, or quiet commits are missed.
            let end = self.ends.iter().find(|end| !end.is_empty() && **end >= self.said);
            return Ok(end.unwrap_or(&self.changed).clone());
        }
        if at.is_empty() {
            // An answer stands at the time of its prompt, so that the next prompt always comes after it.
            at = [&self.said, &self.created, &self.changed]
                .into_iter()
                .find(|at| !at.is_empty())
                .cloned()
                .unwrap_or_default();
        }
        if !matches!(row["payload"]["type"].as_str(), Some("tool_call" | "tool_result"))
            && row["payload"]["operationType"] != "Reasoning"
            && row["kind"] != "ToolResults"
        {
            self.said = at.clone();
        }
        Ok(at)
    }

    /// When the session last did something, where `at` is the time of the last row read. That is empty when only this file
    /// changed: a new title comes without a row. Stays empty for a session that is not in the graph.
    pub fn latest(&self, tx: &Transaction, session: &str, mut at: String) -> Result<String> {
        if at.is_empty() {
            at = tx
                .query_row("SELECT at FROM node WHERE id = ?1", [session], |r| r.get(0))
                .optional()?
                .unwrap_or_default();
        }
        Ok(if at.is_empty() { at } else { at.max(self.updated.clone()) })
    }
}

/// Cheap check, as for the other agents.
pub(crate) fn wanted(line: &[u8]) -> bool {
    static ROWS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""type"\s*:\s*"(?:user|assistant|tool_call|tool_result|sub_agent_start|sub_agent_complete)"|"kind"\s*:\s*"(?:Prompt|AssistantMessage|ToolResults)""#).expect("a valid pattern")
    });
    ROWS.is_match(line)
}

/// A row in the transcript of a session that starts one of its sub-agents, or says that it is over. The transcript of the
/// sub-agent itself lacks its prompt.
pub(crate) fn starts(tx: &Transaction, pass: &mut Pass, row: &Value) -> Result<()> {
    let p = &row["payload"];
    let (Some(kind @ ("sub_agent_start" | "sub_agent_complete")), Some(id)) =
        (p["type"].as_str(), p["subSessionId"].as_str().filter(|id| !id.contains(['/', ':'])))
    else {
        return Ok(());
    };
    let at = iso(tx, &row["timestamp"])?;
    pass.turns_to(tx, Some(id.into()))?;
    let new = Subagent::new(pass.lead(), id, None);
    let agent = pass.agent.get_or_insert(new);
    agent.seen(&at);
    agent.running = (kind == "sub_agent_start").then_some(0);
    if kind == "sub_agent_start" {
        agent.role = p["subAgentName"].as_str().unwrap_or_default().into();
        // No place in the transcript of the sub-agent, so its first steps are those from the beginning on.
        said_in(tx, pass, "user", p["prompt"].as_str().unwrap_or_default().trim(), &at, PROMPT)?;
    }
    pass.turns_to(tx, None)
}

/// `{"timestamp", "payload": {"type", …}}` rows, and `{"kind", "data"}` rows from version 2.
pub(crate) fn events(row: &Value) -> Vec<Event> {
    let (mut out, p) = (Vec::new(), &row["payload"]);
    out.extend(thought(Agent::Kiro, row).map(|(text, ms)| Event::Thought(text, ms)));
    let edited = |file: &Value| file.as_str().map(|file| Event::Edited(file.into()));
    match p["type"].as_str() {
        Some("user") => out.extend(texts(&p["content"]).filter_map(|text| said("user", text, true))),
        // Others are its thinking, see `thought`, and the summary that stands in for a long conversation.
        Some("assistant") if matches!(p["operationType"].as_str(), None | Some("Say" | "Print")) => {
            out.extend(texts(&p["content"]).filter_map(|text| said("assistant", text, false)));
        }
        Some("tool_call") => match p["toolName"].as_str() {
            Some("fs_write" | "fs_append" | "str_replace") => out.extend(edited(&p["args"]["path"])),
            Some("delete_file") => out.extend(edited(&p["args"]["targetFile"])),
            Some(ANSWER) => out.extend(p["args"]["response"].as_str().and_then(|text| said("assistant", text, false))),
            _ => {}
        },
        Some("tool_result") => out.extend(returned(&p["toolCallId"], &p["content"])),
        _ => {}
    }
    let written = || parts(row, "text").filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n");
    match row["kind"].as_str() {
        Some("Prompt") => out.extend(said("user", &written(), true)),
        Some("AssistantMessage") => {
            out.extend(said("assistant", &written(), false));
            let writes =
                parts(row, "toolUse").filter(|tool| matches!(tool["name"].as_str(), Some("write" | "fs_write")));
            out.extend(writes.filter_map(|tool| edited(&tool["input"]["path"])));
        }
        Some("ToolResults") => {
            for result in parts(row, "toolResult") {
                let printed = result["content"].as_array().into_iter().flatten().map(|part| &part["data"]);
                let printed: Vec<&str> = printed.filter_map(|data| data.as_str().or(data["stdout"].as_str())).collect();
                out.extend(
                    result["toolUseId"]
                        .as_str()
                        .map(|id| Event::Returned { id: id.into(), output: printed.join("\n") }),
                );
            }
        }
        _ => {}
    }
    out.extend(tools(row).next().map(|_| Event::Worked));
    out.extend(calls(row).map(|(id, _)| Event::Called(id.into())));
    out
}

/// The parts of one kind in a row of version 2.
fn parts<'a>(row: &'a Value, kind: &'static str) -> impl Iterator<Item = &'a Value> {
    row["data"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |part| part["kind"] == kind)
        .map(|part| &part["data"])
}

/// The tools that one row says were used, with their input.
pub(crate) fn tools(row: &Value) -> impl Iterator<Item = (&str, &Value)> {
    let p = &row["payload"];
    let one = p["toolName"]
        .as_str()
        .filter(|name| p["type"] == "tool_call" && *name != ANSWER)
        .map(|name| (name, &p["args"]));
    let one = one.or_else(|| (p["type"] == "sub_agent_start").then_some(("subagent", p)));
    one.into_iter().chain(parts(row, "toolUse").filter_map(|tool| Some((tool["name"].as_str()?, &tool["input"]))))
}

/// The commands in one row, with their ids.
pub(crate) fn commands(row: &Value) -> impl Iterator<Item = (&str, &str)> {
    let p = &row["payload"];
    let one = p["toolCallId"].as_str().zip(p["args"]["command"].as_str());
    one.into_iter().chain(
        parts(row, "toolUse").filter_map(|tool| tool["toolUseId"].as_str().zip(tool["input"]["command"].as_str())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::{Ingester, transcripts};
    use crate::steps;
    use crate::store::Store;
    use serde_json::json;
    use std::process::Command;

    fn setup(name: &str) -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("agentmind-kiro-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        (dir, store)
    }

    fn write(path: &Path, rows: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    }

    fn column(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    const SAID: &str = "SELECT label || ' ' || at || ' ' || body FROM node WHERE kind = 'message' ORDER BY at, rowid";
    const DID: &str = "SELECT e.src || ' ' || e.rel || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst WHERE e.rel IN ('edited', 'committed') ORDER BY 1";
    const SESSIONS: &str = "SELECT s.id || ' ' || s.label || ' ' || p.label FROM node s JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst WHERE s.kind = 'session'";

    #[test]
    fn a_session_of_the_editor_is_read() {
        let (dir, mut store) = setup("editor");
        let session = dir.join("sessions").join("0a1b").join("sess_a");
        let (log, helper) = (session.join(LOG), session.join(HELPERS).join("b.jsonl"));
        let row = |second: u8, payload: Value| json!({"id":"same","timestamp":format!("2026-01-02T03:04:{second:02}.000Z"),"payload":payload});
        let tool = |second: u8, id: &str, name: &str, args: Value| {
            row(second, json!({"type":"tool_call","toolCallId":id,"toolName":name,"args":args}))
        };
        write(
            &log,
            &[
                row(1, json!({"type":"session_start"})),
                row(2, json!({"type":"user","content":"Add coupon support, password=zebrafish1"})),
                row(3, json!({"type":"assistant","operationType":"Reasoning","content":"hidden thoughts"})),
                row(4, json!({"type":"agent_note","content":"hidden note"})),
                row(5, json!({"type":"assistant","operationType":"Say","content":"Working on it"})),
                tool(6, "1", "fs_write", json!({"path":"src/cart.rs","text":"x"})),
                tool(7, "2", "str_replace", json!({"path":"/none/shop/src/coupon.rs"})),
                tool(8, "3", "delete_file", json!({"targetFile":"src/old.rs"})),
                tool(9, "4", "read_file", json!({"path":"src/only_read.rs"})),
                row(
                    9,
                    json!({"type":"sub_agent_start","subSessionId":"b","subAgentName":"reviewer","prompt":"Review the cart.\nAll of it.","explanation":"As asked."}),
                ),
                tool(10, "5", "execute_bash", json!({"command":"git commit -m x","cwd":"/none/shop"})),
                row(10, json!({"type":"tool_result","toolCallId":"5","content":"[main 1a2b3c4] Add coupons"})),
                row(11, json!({"type":"assistant","operationType":"Summary","content":"hidden summary"})),
                row(12, json!({"type":"something new","content":"hidden"})),
            ],
        );
        write(
            &helper,
            &[
                row(6, json!({"type":"assistant","operationType":"Say","content":"words of a helper"})),
                tool(7, "1", "fs_append", json!({"path":"src/helped.rs"})),
                row(7, json!({"type":"tool_result","toolCallId":"1","content":"ok"})),
                tool(8, "2", ANSWER, json!({"response":"One bug."})),
                row(8, json!({"type":"tool_result","toolCallId":"2","content":"Response recorded."})),
            ],
        );
        for other in [
            ".index/sess_a/messages.jsonl",
            "0a1b/sess_a/snapshots/messages.jsonl",
            "0a1b/sess_a/.history",
            "0a1b/other/messages.jsonl",
        ] {
            write(&dir.join("sessions").join(other), &[]);
        }
        let about = |text: &str| std::fs::write(session.join("session.json"), text).unwrap();
        let titled = |title: &str| about(&json!({"title":title,"workspacePaths":["/none/shop"]}).to_string());
        titled("");
        assert_eq!(transcripts(&[(Agent::Kiro, &dir)]), [(Agent::Kiro, log.clone()), (Agent::Kiro, helper.clone())]);

        let mut ingester = Ingester::new();
        for path in [&log, &helper] {
            assert!(ingester.file(&mut store, Agent::Kiro, path).unwrap());
        }
        let asked = "Add coupon support, password=[secret removed: password]";
        assert_eq!(
            column(&store, SAID),
            [
                format!("user 2026-01-02T03:04:02.000Z {asked}"),
                "assistant 2026-01-02T03:04:05.000Z Working on it".into()
            ]
        );
        assert_eq!(column(&store, SESSIONS), [format!("session:sess_a {asked} local/shop")]);
        let did = [
            "committed 1a2b3c4 Add coupons",
            "edited src/cart.rs",
            "edited src/coupon.rs",
            "edited src/helped.rs",
            "edited src/old.rs",
        ];
        let did: Vec<String> = did
            .iter()
            .map(|did| format!("session:sess_a {did}"))
            .chain(["subagent:sess_a/b edited src/helped.rs".into()])
            .collect();
        assert_eq!(column(&store, DID), did);
        const AGENTS: &str =
            "SELECT id || ' ' || label || ' ' || replace(body, char(10), ' ') FROM node WHERE kind = 'subagent'";
        assert_eq!(column(&store, AGENTS), ["subagent:sess_a/b Review the cart. ended reviewer"]);
        let words = column(&store, &SAID.replace("'message'", "'submessage'"));
        assert_eq!(
            words.iter().map(|said| said.replace(" 2026-01-02T03:04:", " ")).collect::<Vec<_>>(),
            [
                "assistant 06.000Z words of a helper",
                "assistant 08.000Z One bug.",
                "user 09.000Z Review the cart.\nAll of it."
            ]
        );
        let steps = |body: &str| {
            let message = store.conn.query_row("SELECT rowid FROM node WHERE body = ?1", [body], |r| r.get(0)).unwrap();
            steps::stretch(&store.conn, message).unwrap().unwrap().steps().unwrap().unwrap().len()
        };
        assert_eq!((steps("words of a helper"), steps("One bug.")), (0, 1));
        write(&helper, &[tool(8, "2", ANSWER, json!({"response":"No bug."}))]);
        assert!(ingester.file(&mut store, Agent::Kiro, &helper).unwrap());
        assert_eq!(
            column(&store, "SELECT body FROM node WHERE kind = 'submessage' ORDER BY body"),
            ["No bug.", "Review the cart.\nAll of it."],
            "its prompt stands elsewhere"
        );

        assert!(!ingester.file(&mut store, Agent::Kiro, &log).unwrap());
        titled("Coupons with password=zebrafish1");
        assert!(ingester.file(&mut store, Agent::Kiro, &log).unwrap(), "a title comes without a new row");
        let named = ["session:sess_a Coupons with password=[secret removed: password] local/shop"];
        assert_eq!(column(&store, SESSIONS), named);
        about("{\"title\":\"Half");
        ingester.file(&mut store, Agent::Kiro, &log).unwrap();
        assert_eq!(column(&store, SESSIONS), named, "half written, it changes nothing");
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_session_of_the_older_command_line_is_read() {
        let (dir, mut store) = setup("cli");
        let (log, repo) = (dir.join("sessions").join(CLI).join("a.jsonl"), dir.join("shop"));
        std::fs::create_dir_all(&repo).unwrap();
        let git = |at: i64, args: &[&str]| {
            let mut git = Command::new("git");
            git.current_dir(&repo).env("GIT_COMMITTER_DATE", format!("{at} +0000")).args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t.test",
            ]);
            assert!(git.args(args).status().unwrap().success());
        };
        let start = 1_767_323_045; // 2026-01-02T03:04:05Z
        git(start, &["init", "-q"]);
        let row = |kind: &str, data: Value| json!({"version":"v1","kind":kind,"data":data});
        let prompt = |text: &str, at: i64| {
            row("Prompt", json!({"content":[{"kind":"text","data":text}],"meta":{"timestamp":at}}))
        };
        let answer = |text: &str| row("AssistantMessage", json!({"content":[{"kind":"text","data":text}]}));
        let mut rows = vec![
            prompt("Add coupon support", start),
            row(
                "AssistantMessage",
                json!({"content":[
                    {"kind":"text","data":"Working on it"},
                    {"kind":"toolUse","data":{"toolUseId":"1","name":"write","input":{"command":"create","path":"src/cart.rs"}}},
                    {"kind":"toolUse","data":{"toolUseId":"2","name":"shell","input":{"command":"git commit -qm 'Add the big coupon'"}}},
                ]}),
            ),
        ];
        write(&log, &rows);
        let about = |ends: &[&str]| {
            let turns: Vec<Value> = ends.iter().map(|end| json!({"end_timestamp":end})).collect();
            let about = json!({"session_id":"a","cwd":&repo,"title":"Coupons","created_at":"2026-01-02T03:04:00Z","updated_at":ends.last(),
                "session_state":{"conversation_metadata":{"user_turn_metadatas":turns}}});
            std::fs::write(log.with_extension("json"), about.to_string()).unwrap();
        };
        about(&[]);
        assert_eq!(transcripts(&[(Agent::Kiro, &dir)]), [(Agent::Kiro, log.clone())]);
        let mut ingester = Ingester::new();
        assert!(ingester.file(&mut store, Agent::Kiro, &log).unwrap());

        // Only git knows the commit of this turn. One with the same words, hours later, is not this command's.
        git(start + 20, &["commit", "-q", "--allow-empty", "-m", "Add the big coupon"]);
        git(start + 9000, &["commit", "-q", "--allow-empty", "-m", "Add the big coupon"]);
        rows.extend([
            row("ToolResults", json!({"content":[{"kind":"toolResult","data":{"toolUseId":"2","content":[{"kind":"json","data":{"stdout":""}}]}}]})),
            answer("Coupons work now"),
            row("Compaction", json!({"content":[{"kind":"text","data":"hidden"}]})),
            prompt("Now the expiry dates", start + 60),
            answer("Done"),
        ]);
        write(&log, &rows);
        about(&["2026-01-02T03:04:35.123456Z", "2026-01-02T03:05:30.5Z"]);
        assert!(ingester.file(&mut store, Agent::Kiro, &log).unwrap());
        assert_eq!(
            column(&store, SAID),
            [
                "user 2026-01-02T03:04:05.000Z Add coupon support",
                "assistant 2026-01-02T03:04:05.000Z Working on it",
                "assistant 2026-01-02T03:04:05.000Z Coupons work now",
                "user 2026-01-02T03:05:05.000Z Now the expiry dates",
                "assistant 2026-01-02T03:05:05.000Z Done",
            ]
        );
        assert_eq!(column(&store, SESSIONS), ["session:a Coupons local/shop"]);
        assert_eq!(column(&store, "SELECT at FROM node WHERE kind = 'session'"), ["2026-01-02T03:05:30.5Z"]);
        let did = column(&store, DID);
        assert!(
            did.len() == 2 && did[0].ends_with(" Add the big coupon") && did[1] == "session:a edited src/cart.rs",
            "{did:?}"
        );
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn its_files_are_known_from_paths_of_every_system() {
        for path in [
            "/h/.kiro/sessions/0a/sess_a/messages.jsonl",
            r"C:\h\.kiro\sessions\0a\sess_a\messages.jsonl",
            "/h/.kiro/sessions/0a/sess_a/sub-executions/b.jsonl",
            r"C:\h\.kiro\sessions\cli\a.jsonl",
        ] {
            assert_eq!(Agent::of_source(path), Agent::Kiro, "{path}");
        }
        assert_eq!(Agent::of_source("/h/.claude/projects/cli/a.jsonl"), Agent::Claude);
    }
}
