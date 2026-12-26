//! Copilot writes what its sub-agents say and do into the transcript of their session. Here each row is read for the one
//! that it belongs to. Kiro has some rows about them in that of the session, too.

use super::rows::Event;
use super::{Pass, said};
use crate::store::clean_body;
use crate::subagents::Subagent;
use crate::turns::Turn;
use rusqlite::{Connection, OptionalExtension, Result};
use serde_json::Value;
use std::mem::replace;

/// What a pass knows of the session, or of one of its sub-agents, while it reads the row of another one.
#[derive(Default)]
pub(super) struct Aside {
    /// None for a helper that nobody started, and for the session.
    pub agent: Option<Subagent>,
    pub title: String,
    last: Turn,
    worked: bool,
}

/// The sub-agent that a row of Copilot belongs to, by its own id. Older versions name the call that started it instead.
pub fn helper(row: &Value) -> Option<String> {
    let d = &row["data"];
    let about = row["type"].as_str().is_some_and(|kind| kind.starts_with("subagent."));
    let id = row["agentId"].as_str().or(d[if about { "toolCallId" } else { "parentToolCallId" }].as_str())?;
    // It becomes part of an id of the graph.
    let id: String =
        id.chars().take(128).map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    Some(id).filter(|id| !id.is_empty())
}

impl Pass {
    /// The next row belongs to this sub-agent, or to the session.
    pub(crate) fn turns_to(&mut self, conn: &Connection, who: Option<String>) -> Result<()> {
        let who = who.unwrap_or_default();
        if who == self.whose {
            return Ok(());
        }
        let next = match self.aside.remove(&who) {
            Some(next) => next,
            None => {
                let mut agent = Subagent::new(self.lead(), &who, None);
                if agent.load(conn)? {
                    let said = "SELECT min(n.body) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' HAVING count(*) = 1";
                    let first = conn.prepare_cached(said)?.query_row([&agent.id], |r| r.get(0)).optional()?;
                    self.prompts.extend(first.map(|first| (who.clone(), first)));
                    Aside { title: agent.known.clone(), agent: Some(agent), ..Aside::default() }
                } else {
                    Aside::default()
                }
            }
        };
        let before = Aside {
            agent: replace(&mut self.agent, next.agent),
            title: replace(&mut self.src.title, next.title),
            last: replace(&mut self.last, next.last),
            worked: replace(&mut self.worked, next.worked),
        };
        self.subagent = !who.is_empty();
        self.aside.insert(replace(&mut self.whose, who), before);
        Ok(())
    }

    /// The agent's own id of the session.
    pub(crate) fn lead(&self) -> &str {
        self.session.trim_start_matches("session:")
    }

    /// A sub-agent starts. `asked` is the row of the call that started it, or null.
    pub(super) fn begins(&mut self, row: &Value) -> Option<Event> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let (asked, d) = (self.asked.take(), &row["data"]);
        let parent = helper(&asked).filter(|parent| *parent != self.whose);
        let new = Subagent::new(self.lead(), &self.whose, parent.as_deref());
        // One that goes on starts once more.
        let agent = self.agent.get_or_insert(new);
        agent.role = text(if d["agentDisplayName"].is_string() { &d["agentDisplayName"] } else { &d["agentName"] });
        agent.task = text(&asked["data"]["arguments"]["description"]);
        let prompt = text(&asked["data"]["arguments"]["prompt"]);
        self.prompts.insert(self.whose.clone(), clean_body(&prompt));
        said("user", &prompt, true)
    }
}

#[cfg(test)]
mod tests {
    use crate::ingest::{Agent, Ingester};
    use crate::steps::{Kind, record, stretch, transcripts};
    use crate::store::Store;
    use crate::{edits, usage};
    use serde_json::{Value, json};
    use std::path::Path;

    fn rows(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    /// A row of the session, or of the sub-agent `who`.
    fn row(who: &str, at: u32, kind: &str, data: Value) -> Value {
        let mut row = json!({ "type": kind, "timestamp": format!("2026-01-01T00:00:{at:02}.000Z"), "data": data });
        if !who.is_empty() {
            row["agentId"] = who.into();
        }
        row
    }

    #[test]
    fn a_transcript_holds_the_session_and_its_sub_agents() {
        let dir = std::env::temp_dir().join(format!("agentmind-copilot-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("session-state/c1/events.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let task = |id: &str, about: &str| json!({ "toolCallId": id, "toolName": "task", "arguments": { "description": about, "prompt": format!("{about}, please") } });
        let starts =
            |id: &str| json!({ "toolCallId": id, "agentName": "explore", "agentDisplayName": "Explore Agent" });
        let said = |text: &str, tools: Value| json!({ "content": text, "toolRequests": tools });
        let all = [
            row("", 0, "session.start", json!({ "context": { "cwd": "/none/shop" }, "selectedModel": "gpt-6" })),
            row("", 1, "user.message", json!({ "content": "Build it" })),
            row("", 2, "tool.execution_start", task("t1", "Look at the cart")),
            row("a|1", 3, "subagent.started", starts("t1")),
            // Both work at once.
            row("", 3, "tool.execution_start", task("t2", "Check prices")),
            row("b2", 4, "subagent.started", starts("t2")),
            row("a|1", 5, "user.message", json!({ "content": "Look at the cart, please", "agentAuthored": true })),
            row("b2", 5, "assistant.message", said("I look.", json!([{}]))),
            row(
                "a|1",
                6,
                "tool.execution_start",
                json!({ "toolCallId": "w", "toolName": "create", "arguments": { "path": "/none/shop/cart.rs", "file_text": "one" } }),
            ),
            row(
                "a|1",
                6,
                "tool.execution_complete",
                json!({ "toolCallId": "w", "success": true, "result": { "content": "Created" }, "fileEdits": [{ "path": "/none/shop/cart.rs" }] }),
            ),
            // One that a sub-agent starts.
            row("a|1", 7, "tool.execution_start", task("t3", "Below")),
            row("c3", 8, "subagent.started", starts("t3")),
            row(
                "b2",
                9,
                "tool.execution_start",
                json!({ "toolCallId": "s", "toolName": "bash", "arguments": { "command": "ls" } }),
            ),
            row("a|1", 10, "assistant.message", said("The cart is there.", json!([]))),
            row("a|1", 11, "session.error", json!({ "errorType": "quota" })),
            row("a|1", 11, "subagent.completed", json!({ "toolCallId": "t1" })),
            row(
                "",
                12,
                "tool.execution_complete",
                json!({ "toolCallId": "t1", "success": true, "result": { "content": "The cart is there." } }),
            ),
            row("", 13, "assistant.message", said("Done", json!([]))),
        ];
        let write = |rows: &[Value]| {
            std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap()
        };
        // The second pass begins between a call and the sub-agent that it starts.
        for parts in [vec![all.len()], vec![3, 6, all.len()]] {
            let (mut store, mut ingester) = (Store::open(Path::new(":memory:")).unwrap(), Ingester::new());
            for to in parts {
                write(&all[..to]);
                assert!(ingester.file(&mut store, Agent::Copilot, &path).unwrap());
            }
            let agents = "SELECT n.id || '|' || n.label || '|' || replace(n.body, char(10), '|') || '|' || coalesce((SELECT dst FROM edge WHERE src = n.id AND rel = 'started_by'), '') FROM node n WHERE kind = 'subagent' ORDER BY id";
            let agents_now = [
                "subagent:c1/a-1|Look at the cart|ended|Explore Agent|",
                "subagent:c1/b2|Check prices|1|Explore Agent|",
                "subagent:c1/c3|Below|0|Explore Agent|subagent:c1/a-1",
            ];
            assert_eq!(rows(&store, agents), agents_now);
            let words = "SELECT substr(e.dst, instr(e.dst, ':') + 1) || ' ' || n.label || ': ' || n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' ORDER BY e.dst, n.at, n.rowid";
            assert_eq!(
                rows(&store, words),
                [
                    "c1 user: Build it",
                    "c1 assistant: Done",
                    "c1/a-1 user: Look at the cart, please",
                    "c1/a-1 assistant: The cart is there.",
                    "c1/b2 user: Check prices, please",
                    "c1/b2 assistant: I look.",
                    "c1/c3 user: Below, please",
                ]
            );
            assert_eq!(rows(&store, "SELECT label FROM node WHERE kind = 'session'"), ["Build it"]);
            assert_eq!(
                rows(&store, "SELECT substr(src, 1, 10) FROM edge WHERE rel = 'edited' ORDER BY src"),
                ["session:c1", "subagent:c"]
            );
            assert_eq!(
                rows(&store, "SELECT why FROM turn WHERE why IS NOT NULL"),
                Vec::<String>::new(),
                "the error was not the session's"
            );

            // Each page has the steps of its own.
            let steps = |answer: &str| {
                let message =
                    store.conn.query_row("SELECT rowid FROM node WHERE body = ?1", [answer], |r| r.get(0)).unwrap();
                stretch(&store.conn, message)
                    .unwrap()
                    .unwrap()
                    .steps()
                    .unwrap()
                    .unwrap()
                    .into_iter()
                    .map(|step| step.kind)
                    .collect::<Vec<_>>()
            };
            assert_eq!(steps("The cart is there."), [Kind::Changed, Kind::Asked]);
            assert_eq!(steps("Done"), [Kind::Asked, Kind::Asked]);
            assert_eq!(steps("I look."), []);
            assert!(record(&store.conn, "subagent:c1/b2").unwrap().unwrap().output("s").unwrap().is_some());
            assert_eq!(transcripts(&store.conn, "subagent:c1/a-1").unwrap().0.len(), 1);
            assert_eq!(edits::wrote(&store.conn, &["session:c1".into()]).unwrap().read().unwrap().len(), 1);
            assert!(usage::of(&store.conn, "session:c1").unwrap().is_none());

            // Written anew, and then deleted.
            write(&all[..6]);
            assert!(ingester.file(&mut store, Agent::Copilot, &path).unwrap());
            assert_eq!(rows(&store, words).len(), 3);
            store.delete(&["c1".into()]).unwrap();
            assert_eq!(rows(&store, "SELECT id FROM node UNION ALL SELECT path FROM source"), Vec::<String>::new());
            assert!(!Ingester::new().file(&mut store, Agent::Copilot, &path).unwrap());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_graph_that_left_them_out_reads_these_transcripts_once_more() {
        let dir = std::env::temp_dir().join(format!("agentmind-copilot-before-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("session-state/c1/events.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let all = [
            row("", 1, "user.message", json!({ "content": "Build it" })),
            row("a", 2, "subagent.started", json!({ "toolCallId": "t" })),
            row("a", 3, "assistant.message", json!({ "content": "I look." })),
        ];
        std::fs::write(&path, all.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        let read = |store: &mut Store| Ingester::new().file(store, Agent::Copilot, &path).unwrap();
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        assert!(read(&mut store));
        store.conn.execute_batch("DELETE FROM edge WHERE src GLOB 'sub*'; DELETE FROM node WHERE kind GLOB 'sub*'; DELETE FROM meta WHERE key = 'copilot_agents'").unwrap();
        drop(store);
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        assert!(read(&mut store) && !read(&mut store));
        assert_eq!(
            rows(&store, "SELECT kind || ' ' || body FROM node WHERE kind GLOB '*message' ORDER BY kind"),
            ["message Build it", "submessage I look."]
        );
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_rows_name_the_call_that_started_the_sub_agent() {
        let mut old = row("", 1, "assistant.message", json!({ "content": "I look.", "parentToolCallId": "t1" }));
        assert_eq!(super::helper(&old).as_deref(), Some("t1"));
        assert_eq!(
            super::helper(&row("", 1, "subagent.started", json!({ "toolCallId": "t1" }))).as_deref(),
            Some("t1")
        );
        assert_eq!(super::helper(&row("", 1, "tool.execution_start", json!({ "toolCallId": "t1" }))), None);
        old["agentId"] = "a".into();
        assert_eq!(super::helper(&old).as_deref(), Some("a"));
    }
}
