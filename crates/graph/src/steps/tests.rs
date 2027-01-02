mod opened;
mod pictures;

use super::stretch::Found;
use super::tools::codex_item;
use super::*;
use crate::ingest::{Agent, Ingester};
use crate::store::Store;
use serde_json::{Value, json};
use std::path::Path;

const A: &str = "11111111-1111-1111-1111-111111111111";

fn setup(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("agentmind-steps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    (dir, store)
}

fn at(seconds: i64) -> String {
    format!("2026-01-02T03:{:02}:{:02}.000Z", seconds / 60, seconds % 60)
}

fn read(store: &mut Store, agent: Agent, path: &Path, rows: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    assert!(Ingester::new().file(store, agent, path).unwrap());
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn before(store: &Store, text: &str) -> Option<Vec<Step>> {
    let row = store
        .conn
        .query_row("SELECT rowid FROM node WHERE kind IN ('message', 'submessage') AND body = ?1", [text], |r| r.get(0))
        .unwrap();
    stretch(&store.conn, row).unwrap().unwrap().steps().unwrap()
}

fn words(steps: &[Step]) -> Vec<String> {
    let word = |step: &Step| {
        let ms = step.ms.map(|ms| format!(", {ms}")).unwrap_or_default();
        let more = if step.more.is_empty() { String::new() } else { format!(": {}", step.more) };
        format!("{:?} {}{ms}{}{more}", step.kind, step.text, if step.failed { ", failed" } else { "" })
    };
    steps.iter().map(word).collect()
}

#[test]
fn a_step_opens_to_what_its_transcript_says_came_back() {
    let (dir, mut store) = setup("output");
    let b = A.replace('1', "2");
    let c = A.replace('1', "3");
    let long = (1..=320).map(|n| format!("line {n}\n")).collect::<String>()
        + "\u{1b}[32m10%\r100%\u{1b}[0m password=zebrafish1\n";
    let claude = |role: &str, part: Value| json!({"type":role,"timestamp":at(1),"message":{"content":[part]}});
    let used = |id: &str, name: &str, input: Value| {
        claude("assistant", json!({"type":"tool_use","id":id,"name":name,"input":input}))
    };
    let back =
        |id: &str, content: Value| claude("user", json!({"type":"tool_result","tool_use_id":id,"content":content}));
    let command = format!("cargo test {}", "x".repeat(400));
    read(
        &mut store,
        Agent::Claude,
        &dir.join(format!("projects/s/{A}.jsonl")),
        &[
            claude("user", json!({"type":"text","text":"Go"})),
            used("a", "Bash", json!({"command":command})),
            used("b", "Read", json!({"file_path":"/none/a.rs"})),
            used("c", "Agent", json!({"description":"Look"})),
            used("d", "mcp__shop__find", json!({"id":7})),
            used("e", "Bash", json!({"command":"sleep 9"})),
            back("a", json!(long)),
            back("b", json!("fn main() {}")),
            back("c", json!([{"type":"text","text":"Three."},{"type":"image","source":{}}])),
            back("d", json!("")),
        ],
    );
    let codex = |kind: &str, payload: Value| json!({"type":kind,"timestamp":at(1),"payload":payload});
    read(
        &mut store,
        Agent::Codex,
        &dir.join(format!("sessions/rollout-2026-01-02T03-04-05-{b}.jsonl")),
        &[
            codex("response_item", json!({"type":"message","role":"user","content":[{"text":"Go"}]})),
            codex(
                "response_item",
                json!({"type":"function_call","name":"exec_command","call_id":"a","arguments":"{\"cmd\":\"ls\"}"}),
            ),
            codex(
                "response_item",
                json!({"type":"function_call_output","call_id":"a","output":"Chunk ID: 1\nWall time: 0.1 seconds\nProcess exited with code 0\nOutput:\ncart.rs"}),
            ),
            codex(
                "event_msg",
                json!({"type":"item_completed","item":{"id":"b","type":"McpToolCall","server":"shop","tool":"find","result":{"content":[{"type":"text","text":"7"}]}}}),
            ),
            codex(
                "event_msg",
                json!({"type":"item_completed","item":{"id":"c","type":"CommandExecution","command":["bash","-lc","rg cents"],"parsed_cmd":[{"type":"search","query":"cents"}],"aggregated_output":"a.rs"}}),
            ),
        ],
    );
    let copilot = |kind: &str, data: Value| json!({"type":kind,"timestamp":at(1),"data":data});
    read(
        &mut store,
        Agent::Copilot,
        &dir.join(format!("session-state/{c}/events.jsonl")),
        &[
            copilot("user.message", json!({"content":"Go"})),
            copilot("tool.execution_start", json!({"toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}})),
            copilot("tool.execution_complete", json!({"toolCallId":"a","success":true,"result":{"content":"cart.rs"}})),
        ],
    );
    let output = |session: &str, id: &str| {
        record(&store.conn, &format!("session:{session}")).unwrap().unwrap().output(id).unwrap()
    };
    let says = |session: &str, id: &str| output(session, id).map(|output| (output.asked, output.text));

    let whole = output(A, "a").unwrap();
    let text = whole.text.clone().unwrap();
    assert_eq!((whole.asked.as_str(), whole.cut, text.lines().count()), (command.as_str(), 121, 200));
    assert!(text.starts_with("line 122\n") && text.ends_with("\n100% password=[secret removed: password]"), "{text}");
    assert_eq!(whole.clone().checked(), whole);
    let much = Output { text: Some("password=zebrafish1\n".repeat(300)), ..Output::default() }.checked();
    assert!(much.cut == 100 && !much.text.unwrap().contains("zebrafish1"));
    assert_eq!(output(A, "b"), None, "what is in a file is not given out");
    assert_eq!(says(A, "c"), Some(("Look".into(), Some("Three.".into()))));
    assert_eq!(says(A, "d"), Some((String::new(), Some(String::new()))));
    assert_eq!(says(A, "e"), Some(("sleep 9".into(), None)));
    assert!(output(A, "f").is_none() && output(A, "").is_none());
    assert_eq!(says(&b, "a"), Some(("ls".into(), Some("cart.rs".into()))));
    assert_eq!(says(&b, "b"), Some((String::new(), Some("7".into()))));
    assert_eq!(says(&b, "c"), Some(("rg cents".into(), Some("a.rs".into()))));
    assert_eq!(says(&c, "a"), Some(("ls".into(), Some("cart.rs".into()))));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_tool_is_known_by_the_names_of_every_agent() {
    let known = |name: &str, input: Value| {
        let (kind, text) = tool(name, &input);
        format!("{kind:?} {text}")
    };
    assert_eq!(known("Bash", json!({"command":"cargo test"})), "Ran cargo test");
    assert_eq!(known("exec_command", json!(r#"{"cmd":"cargo test"}"#)), "Ran cargo test");
    assert_eq!(known("shell", json!({"command":["bash","-lc","cargo test"]})), "Ran cargo test");
    assert_eq!(known("shell", json!({"command":["git","status"]})), "Ran git status");
    assert_eq!(known("run_command", json!({"CommandLine":"cargo test"})), "Ran cargo test");
    assert_eq!(known("Read", json!({"file_path":"/none/a.rs"})), "Read /none/a.rs");
    assert_eq!(known("Grep", json!({"pattern":"cents","path":"src"})), "Searched cents");
    let patch = "*** Begin Patch\n*** Update File: a.rs\n@@\n-x\n+y\n*** Add File: b.rs\n+z\n*** End Patch\n";
    assert_eq!(known("apply_patch", json!(patch)), "Changed a.rs\nb.rs");
    assert_eq!(known("Task", json!({"description":"Check the invoices","prompt":"long"})), "Asked Check the invoices");
    assert_eq!(known("mcp__shop__find_order", json!({"id":7})), "Used shop find_order");
    assert_eq!(
        known("mcp__agentmind__find_session", json!({"words":"it's slow"})),
        r#"Used agentmind sessions "it's slow""#
    );
    assert_eq!(
        known("mcp__agentmind__read_session", json!({"session":"sign in","limit":10})),
        r#"Used agentmind read "sign in""#
    );
    assert_eq!(
        known("mcp__agentmind__ask_session", json!({"session":"sign in","question":"it's cents?"})),
        "Used agentmind ask 'sign in' 'it’s cents?'"
    );
    let tells = |input: Value| known("agentmind tell_session", input);
    assert_eq!(tells(json!({"session":"a","work":"Push"})), "Used agentmind tell --notify 'a' 'Push'");
    assert_eq!(tells(json!({"session":"a","work":"Push","quiet":true})), "Used agentmind tell --quiet 'a' 'Push'");
    assert_eq!(
        known("agentmind_reply", json!({"exchange":"ask:5","words":"Yes"})),
        "Used agentmind reply 'ask:5' 'Yes'"
    );
    assert_eq!(known("mcp__agentmind__read_exchange", json!({"exchange":"ask:5"})), r#"Used agentmind read "ask:5""#);
    assert_eq!(
        known("SendMessage", json!({"to":"Fix the cart [k3]","message":"it's `cents`\nnow","summary":"Cents"})),
        "Used agentmind tell 'Fix the cart' 'it’s `cents`\nnow'"
    );
    assert_eq!(
        known("SendMessage", json!({"to":"a0123456789abcdef","message":"long","summary":"Check the rest"})),
        "Asked Check the rest"
    );
    assert_eq!(known("send_message", json!({"target":"a","message":"b"})), "Used send_message");
    assert_eq!((known("Bash", Value::Null), known("Read", json!({}))), ("Ran ".into(), "Read ".into()));
    assert_eq!(
        (known("WebFetch", json!({})), known("TaskStop", json!({"task_id":"b"}))),
        ("Used WebFetch".into(), "Used TaskStop".into())
    );
    assert_eq!(known("Skill", json!({"skill":"pdf"})), "Used the skill pdf");
    assert_eq!(
        [titled("**Counting**\n\nIn cents."), titled("**Bold** words first")],
        [("Counting", "In cents."), ("", "**Bold** words first")]
    );
}

#[test]
fn a_skill_is_used_when_its_file_is_only_read_or_its_tool_is_called_by_any_of_the_nine_agents() {
    let known = |name: &str, input: Value| {
        let (kind, text) = tool(name, &input);
        format!("{kind:?} {text}")
    };
    let used = "Used the skill tidy";
    let file = "/none/home/.agents/skills/tidy/SKILL.md";
    assert_eq!(known("Read", json!({"file_path": file})), used, "Claude Code, Cline and Cursor write Read");
    assert_eq!(known("Skill", json!({"skill":"tidy"})), used, "Claude Code's own tool");
    assert_eq!(known("read", json!({"filePath": file})), used, "OpenCode");
    assert_eq!(known("view", json!({"path": file})), used, "Copilot");
    assert_eq!(known("view_file", json!({"AbsolutePath": file})), used, "Antigravity");
    assert_eq!(known("read_file", json!({"path": file})), used, "Kiro and Grok Build");
    assert_eq!(known("activate_skill", json!({"name":"tidy"})), used, "documented for Gemini CLI");
    assert_eq!(known("exec_command", json!({"cmd": format!("sed -n '1,200p' {file}")}).to_string().into()), used);
    let codex = json!({"type":"CommandExecution","command":["bash","-lc","cat x"],"parsed_cmd":[{"type":"read","cmd":"cat x","name":"SKILL.md","path":file}]});
    let item = codex_item(&codex).unwrap();
    assert_eq!((item.kind, item.about.as_str()), (Kind::Used, "the skill tidy"), "Codex");
    // Only a step that does nothing else, and only a skill.
    for (name, input) in [
        ("Read", json!({"file_path":"/none/tidy/README.md"})),
        ("Read", json!({"file_path":"SKILL.md"})),
        ("Edit", json!({"file_path": file})),
        ("Bash", json!({"command": format!("cat {file} | head")})),
        ("Bash", json!({"command": format!("cat {file} /none/a.rs")})),
        ("Bash", json!({"command": format!("rm {file}")})),
    ] {
        assert!(!known(name, input.clone()).contains("the skill"), "{name} {input}");
    }
    assert_eq!(known("Edit", json!({"file_path": file})), format!("Changed {file}"));
}

#[test]
fn claude_steps_are_read_when_somebody_looks_and_never_stored() {
    let (dir, mut store) = setup("claude");
    let user = |s, text: &str| json!({"type":"user","timestamp":at(s),"cwd":"/none/shop","origin":{"kind":"human"},"message":{"content":text}});
    let says =
        |s, part: Value| json!({"type":"assistant","timestamp":at(s),"cwd":"/none/shop","message":{"content":[part]}});
    let ran = |s, id: &str, failed: bool, out: &str| json!({"type":"user","timestamp":at(s),"message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed,"content":out}]}});
    let call =
        |s, id: &str, name: &str, input: Value| says(s, json!({"type":"tool_use","id":id,"name":name,"input":input}));
    let ends = |s, text: &str| {
        let mut row = says(s, json!({"type":"text","text":text}));
        row["message"]["stop_reason"] = json!("end_turn");
        row
    };
    let mut thinks = says(
        3,
        json!({"type":"thinking","thinking":"Half a cent? The password=zebrafish1 is in there.","signature":"x"}),
    );
    thinks["thinkingDurationMs"] = json!(2810);
    let mut other = call(9, "h", "Bash", json!({"command":"rm of a helper"}));
    other["isSidechain"] = json!(true);
    let path = dir.join("projects").join("shop").join(format!("{A}.jsonl"));
    let rows = [
        user(0, "Count in cents"),
        thinks,
        call(4, "a", "Read", json!({"file_path":"/none/shop/src/cart.rs"})),
        ran(5, "a", false, "the file"),
        call(6, "b", "Bash", json!({"command":"cargo test \\\n  -p shop"})),
        other,
        ran(16, "b", true, "one\n\n\u{1b}[31mleft: 1049\u{1b}[0m\nthe password=quokka77 leaked"),
        ends(17, "One test fails."),
        json!({"type":"system","subtype":"turn_duration","durationMs":18000,"timestamp":at(18)}),
        user(60, "Thanks"),
        ends(61, "You are welcome."),
    ];
    read(&mut store, Agent::Claude, &path, &rows);

    let steps = before(&store, "One test fails.").unwrap();
    let [thought, looked, failed] = &words(&steps)[..] else { panic!("{steps:?}") };
    assert!(thought.starts_with("Thought , 2810: Half a cent?") && !thought.contains("zebrafish1"), "{thought}");
    assert_eq!(looked, "Read src/cart.rs, 1000");
    assert!(
        failed.starts_with("Ran cargo test \\ -p shop, 10000, failed: one\nleft: 1049\n")
            && !failed.contains("quokka77"),
        "{failed}"
    );
    assert_eq!(before(&store, "You are welcome.").unwrap(), []);

    // Only that it thought and worked is kept, where neither search nor teammates look.
    let kept =
        "SELECT owner || title || coalesce(ms, '') || text FROM thought UNION ALL SELECT owner || at FROM worked";
    assert_eq!(column(&store, kept), [format!("session:{A}28101"), format!("session:{A}{}", at(4))]);
    assert_eq!(
        column(&store, "SELECT id FROM node WHERE body LIKE '%cent?%' OR label LIKE '%cent?%' OR body LIKE '%cargo%'"),
        [""; 0]
    );
    // The first turn has the time that Claude Code says, the second goes from the question to the answer.
    assert_eq!(
        column(&store, "SELECT ended || ' ' || ms FROM turn_time ORDER BY ended"),
        [format!("{} 18000", at(18)), format!("{} 1000", at(61))]
    );

    // Written anew, so the old places in it are wrong.
    read(&mut store, Agent::Claude, &path, &[user(0, "Something else entirely"), ends(9, "Fine.")]);
    assert_eq!(column(&store, "SELECT owner FROM thought UNION ALL SELECT owner FROM worked"), [""; 0]);
    assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 9000", at(9))]);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(before(&store, "Fine."), None, "the transcript is gone");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_graph_of_an_older_version_gets_what_it_lacks_once_and_nothing_twice() {
    let (dir, mut store) = setup("old");
    let row = |s, kind: &str, mut message: Value| {
        message["stop_reason"] = json!("end_turn");
        json!({"type":kind,"timestamp":at(s),"cwd":"/none/shop","origin":{"kind":"human"},"message":message})
    };
    let rows = |task: &str, answer: &str| {
        let work = json!({"content":[{"type":"thinking","thinking":"In cents."},{"type":"tool_use","id":"a","name":"Edit","input":{"file_path":"/none/shop/a.rs"}}]});
        [
            row(0, "user", json!({"content":task})),
            row(3, "assistant", work),
            row(9, "assistant", json!({"content":[{"type":"text","text":answer}]})),
        ]
    };
    let project = dir.join("projects").join("shop");
    let (path, helper) = (project.join(format!("{A}.jsonl")), project.join(A).join("subagents").join("agent-a1.jsonl"));
    read(&mut store, Agent::Claude, &path, &rows("Count in cents", "Done."));
    std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
    std::fs::write(helper.with_extension("meta.json"), r#"{"description":"Check","agentType":"Explore"}"#).unwrap();
    read(&mut store, Agent::Claude, &helper, &rows("Check it", "Checked."));
    let notes = "SELECT owner || key || at || text FROM thought UNION ALL SELECT owner || at FROM worked UNION ALL SELECT owner || ended || ms FROM turn_time";
    let fresh = column(&store, notes);
    assert_eq!(fresh.len(), 6, "{fresh:?}");

    // As the older version left it: its three tables are made empty when it opens.
    store
        .conn
        .execute_batch(
            "DELETE FROM thought; DELETE FROM worked; DELETE FROM turn_time; ALTER TABLE source DROP COLUMN noted",
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    // The session goes on before anybody opens it.
    let mut more = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut more, format!("{}\n", row(60, "user", json!({"content":"Thanks"}))).as_bytes())
        .unwrap();
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(column(&store, notes), [""; 0]);

    let graph = "SELECT id || label || body || at FROM node UNION ALL SELECT src || rel || dst || at FROM edge
                 UNION ALL SELECT id || seq FROM change UNION ALL SELECT rowid || label || body FROM node_fts";
    let before = column(&store, graph);
    let owners = column(&store, "SELECT id FROM node WHERE kind IN ('session', 'subagent')");
    assert_eq!(owners.len(), 2);
    for owner in &owners {
        assert!(unnoted(&store.conn, owner).unwrap().unwrap().read().unwrap().unwrap().save(&mut store).unwrap());
        assert!(unnoted(&store.conn, owner).unwrap().is_none(), "only once");
    }
    assert_eq!(column(&store, notes), fresh);
    assert_eq!(column(&store, graph), before, "nothing else changes, and nothing goes to teammates");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn codex_steps_come_from_its_own_rows_or_from_the_calls() {
    let (dir, mut store) = setup("codex");
    let row = |s, kind: &str, payload: Value| json!({"type":kind,"timestamp":at(s),"payload":payload});
    let said = |s, who: &str, text: &str| {
        row(s, "response_item", json!({"type":"message","role":who,"content":[{"type":"input_text","text":text}]}))
    };
    let item = |s, ms: i64, item: Value| {
        row(
            s,
            "event_msg",
            json!({"type":"item_completed","item":item,"started_at_ms":1000,"completed_at_ms":1000 + ms}),
        )
    };
    let meta = row(0, "session_meta", json!({"id":A,"cwd":"/none/shop"}));
    let path = dir.join("sessions").join("2026").join(format!("rollout-2026-01-02T03-04-05-{A}.jsonl"));
    let rows = [
        meta.clone(),
        said(1, "user", "Count in cents"),
        item(3, 1400, json!({"type":"Reasoning","id":"r1"})),
        row(
            3,
            "response_item",
            json!({"type":"reasoning","id":"r1","summary":[{"type":"summary_text","text":"**Counting money**\n\nIn cents."}],"encrypted_content":"never"}),
        ),
        row(4, "response_item", json!({"type":"custom_tool_call","call_id":"c1","name":"exec","input":"await run()"})),
        item(
            5,
            20,
            json!({"type":"CommandExecution","id":"x1","command":["bash","-lc","cat a.rs"],"parsed_cmd":[{"type":"read","cmd":"cat a.rs","name":"a.rs","path":"src/a.rs"}],"status":"completed"}),
        ),
        item(
            6,
            5000,
            json!({"type":"CommandExecution","id":"x2","command":["bash","-lc","cargo test"],"parsed_cmd":[{"type":"unknown","cmd":"cargo test"}],"status":"failed","aggregated_output":"left: 1049","exit_code":101}),
        ),
        item(
            7,
            10,
            json!({"type":"FileChange","id":"x3","changes":{"/none/shop/a.rs":{},"/none/shop/b, c.rs":{}},"status":"completed"}),
        ),
        row(8, "response_item", json!({"type":"custom_tool_call_output","call_id":"c1","output":"done"})),
        said(9, "assistant", "It counts in cents."),
        row(10, "event_msg", json!({"type":"task_complete","duration_ms":9000})),
    ];
    read(&mut store, Agent::Codex, &path, &rows);
    assert_eq!(
        words(&before(&store, "It counts in cents.").unwrap()),
        [
            "Thought Counting money, 1400: In cents.",
            "Read src/a.rs, 20",
            "Ran cargo test, 5000, failed: left: 1049",
            "Changed /none/shop/a.rs, 10",
            "Changed /none/shop/b, c.rs, 10",
        ]
    );
    assert_eq!(column(&store, "SELECT title || ms || text FROM thought"), ["Counting money14001"]);
    let mut found = Found::default();
    [3, 2].iter().for_each(|&ix| found.take(Agent::Codex, &rows[ix]));
    assert_eq!(words(&found.steps()), ["Thought Counting money, 1400: In cents."], "in the other order too");
    assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 9000", at(10))]);
    drop(store);

    // Older ones have only the calls, and the exit code in the words of the output.
    let (_, mut store) = setup("codex");
    let call = |s, id: &str, command: &str| {
        row(
            s,
            "response_item",
            json!({"type":"function_call","call_id":id,"name":"exec_command","arguments":json!({"cmd":command}).to_string()}),
        )
    };
    let out = |s, id: &str, output: &str| {
        row(s, "response_item", json!({"type":"function_call_output","call_id":id,"output":output}))
    };
    let rows = [
        meta,
        said(1, "user", "Test it"),
        call(2, "a", "cargo test"),
        out(5, "a", "Chunk ID: 1\nProcess exited with code 101\nOutput:\nleft: 1049"),
        call(6, "b", "ls"),
        out(6, "b", "Process exited with code 0\nOutput:\nExit code: maybe"),
        said(7, "assistant", "It fails."),
    ];
    read(&mut store, Agent::Codex, &path, &rows);
    let steps = words(&before(&store, "It fails.").unwrap());
    assert!(steps[0].starts_with("Ran cargo test, 3000, failed:") && steps[0].ends_with("left: 1049"), "{steps:?}");
    assert_eq!(steps[1..], ["Ran ls, 0"]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn copilot_and_antigravity_steps_are_read_too() {
    let (dir, mut store) = setup("copilot");
    let row = |s, kind: &str, data: Value| json!({"type":kind,"timestamp":at(s),"data":data});
    let path = dir.join("session-state").join(A).join("events.jsonl");
    let mut helper = row(
        5,
        "tool.execution_start",
        json!({"toolCallId":"h","toolName":"bash","arguments":{"command":"of a helper"}}),
    );
    helper["agentId"] = json!("agent-1");
    let rows = [
        row(0, "session.start", json!({"context":{"cwd":"/none/shop"}})),
        row(1, "user.message", json!({"content":"Test it"})),
        row(
            2,
            "assistant.message",
            json!({"content":"","reasoningText":"The tests first.","reasoningOpaque":"never","toolRequests":[{"name":"bash"}]}),
        ),
        row(
            3,
            "tool.execution_start",
            json!({"toolCallId":"a","toolName":"bash","arguments":{"command":"cargo test"}}),
        ),
        helper,
        row(7, "tool.execution_complete", json!({"toolCallId":"a","success":false,"error":{"message":"left: 1049"}})),
        row(8, "assistant.message", json!({"content":"It fails.","toolRequests":[]})),
    ];
    read(&mut store, Agent::Copilot, &path, &rows);
    assert_eq!(
        words(&before(&store, "It fails.").unwrap()),
        ["Thought : The tests first.", "Ran cargo test, 4000, failed: left: 1049"]
    );
    assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 7000", at(8))]);
    drop(store);

    let (_, mut store) = setup("copilot");
    let step = |n: i64, source: &str, kind: &str, content: &str| json!({"step_index":n,"source":source,"type":kind,"created_at":at(n),"content":content});
    let mut plan = step(2, "MODEL", "PLANNER_RESPONSE", "");
    plan["thinking"] = json!("The tests first.");
    plan["tool_calls"] = json!([{"name":"run_command","args":{"CommandLine":"cargo test"}}]);
    let path = dir
        .join("antigravity-cli")
        .join("brain")
        .join(A)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    read(
        &mut store,
        Agent::Antigravity,
        &path,
        &[
            step(1, "USER_EXPLICIT", "USER_INPUT", "Test it"),
            plan,
            json!(["odd"]),
            json!({"type":"PLANNER_RESPONSE","tool_calls":["odd"]}),
            step(3, "MODEL", "PLANNER_RESPONSE", "It works."),
        ],
    );
    assert_eq!(
        words(&before(&store, "It works.").unwrap()),
        ["Thought : The tests first.", "Ran cargo test", "Used a tool"]
    );
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn kiro_steps_are_read_from_both_of_its_forms() {
    let (dir, mut store) = setup("kiro");
    let row = |s, payload: Value| json!({"timestamp":at(s),"payload":payload});
    let call =
        |s, name: &str, args: Value| row(s, json!({"type":"tool_call","toolCallId":"a","toolName":name,"args":args}));
    let path = dir.join("sessions").join("0a").join("sess_a").join("messages.jsonl");
    let rows = [
        row(1, json!({"type":"user","content":"Test it"})),
        row(2, json!({"type":"assistant","operationType":"Reasoning","content":"The tests first."})),
        call(4, "execute_bash", json!({"command":"cargo test"})),
        call(5, "delete_file", json!({"targetFile":"src/old.rs"})),
        row(6, json!({"type":"assistant","operationType":"Say","content":"It works."})),
    ];
    read(&mut store, Agent::Kiro, &path, &rows);
    assert_eq!(
        words(&before(&store, "It works.").unwrap()),
        ["Thought : The tests first.", "Ran cargo test", "Changed src/old.rs"]
    );
    assert_eq!(column(&store, "SELECT owner || ' ' || at FROM worked"), [format!("session:sess_a {}", at(4))]);
    assert_eq!(column(&store, "SELECT owner || ' ' || at FROM thought"), [format!("session:sess_a {}", at(2))]);

    let row = |kind: &str, content: Value| json!({"version":"v1","kind":kind,"data":{"content":content}});
    let path = dir.join("sessions").join("cli").join("b.jsonl");
    let rows = [
        row("Prompt", json!([{"kind":"text","data":"Count it"}])),
        row(
            "AssistantMessage",
            json!([{"kind":"toolUse","data":{"toolUseId":"1","name":"write","input":{"command":"create","path":"src/a.rs"}}}]),
        ),
        row("AssistantMessage", json!([{"kind":"text","data":"Counted."}])),
    ];
    read(&mut store, Agent::Kiro, &path, &rows);
    assert_eq!(words(&before(&store, "Counted.").unwrap()), ["Changed src/a.rs"]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cursors_steps_are_read() {
    let (dir, mut store) = setup("cursor");
    let row = |role: &str, content: Value| json!({"role":role,"message":{"content":content}});
    let uses = |name: &str, input: Value| json!({"type":"tool_use","id":null,"name":name,"input":input});
    let path = dir.join("agent-transcripts").join("a").join("a.jsonl");
    let rows = [
        row("user", json!([{"type":"text","text":"<user_query>Test it</user_query>"}])),
        row(
            "assistant",
            json!([
                uses("Shell", json!({"command":"cargo test"})),
                uses("Glob", json!({"glob_pattern":"*.rs"})),
                uses("Delete", json!({"path":"src/old.rs"}))
            ]),
        ),
        row("assistant", json!([{"type":"text","text":"It works."}])),
    ];
    read(&mut store, Agent::Cursor, &path, &rows);
    assert_eq!(words(&before(&store, "It works.").unwrap()), ["Ran cargo test", "Searched *.rs", "Changed src/old.rs"]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_and_commits_of_the_graph_stand_where_they_were_made() {
    let steps = vec![
        Step::new(Kind::Changed, "/none/shop/src/a.rs"),
        Step::new(Kind::Changed, "/none/shop/src/a.rs"),
        Step::new(Kind::Ran, "git commit -m x"),
        Step::new(Kind::Ran, "cargo test"),
    ];
    let known = vec![
        Step::new(Kind::Changed, "src/a.rs"),
        Step::new(Kind::Changed, "src/of-a-helper.rs"),
        Step::new(Kind::Committed, "Count in cents"),
    ];
    let files = ["a.rs", "src/a.rs", "src/of-a-helper.rs"].map(String::from);
    let all = words(&merge(steps, known.clone(), &files));
    assert_eq!(
        all,
        [
            "Changed src/a.rs",
            "Ran git commit -m x",
            "Committed Count in cents",
            "Ran cargo test",
            "Changed src/of-a-helper.rs"
        ]
    );
    assert_eq!(merge(Vec::new(), known.clone(), &files), known, "what a teammate's session shows");
}

#[test]
fn a_finished_turn_has_one_line_for_its_list() {
    let (dir, mut store) = setup("list");
    let row = |role: &str, part: Value| json!({"type":role,"timestamp":at(1),"message":{"content":[part]}});
    let uses = |id: &str, name: &str, input: Value| {
        row("assistant", json!({"type":"tool_use","id":id,"name":name,"input":input}))
    };
    let plan = |id: &str, input: Value| uses(id, "mcp__ccd_turn__update_plan", input);
    read(
        &mut store,
        Agent::Claude,
        &dir.join(format!("projects/s/{A}.jsonl")),
        &[
            row("user", json!({"type":"text","text":"Go"})),
            plan(
                "a",
                json!({"items":[{"content":"Tests with password=zebrafish1","status":"in_progress"},{"content":"Docs","status":"pending"}]}),
            ),
            uses("b", "Bash", json!({"command":"cargo test"})),
            row("assistant", json!({"type":"text","text":"The tests pass."})),
            plan("c", json!({"advance":true})),
            uses("d", "Bash", json!({"command":"cargo doc"})),
            plan("e", json!({"done":[2]})),
            uses("f", "mcp__ccd_turn__wrap_up", json!({"recap":"Done."})),
            row("assistant", json!({"type":"text","text":"All done."})),
        ],
    );
    let list = |docs: &str| format!("Used ccd_turn update_plan: - [{docs}] Docs");
    let shown = |text: &str| {
        words(&before(&store, text).unwrap())
            .into_iter()
            .map(|line| {
                line.replace("- [x] Tests with password=[secret removed: password]\n", "")
                    .replace("- [~] Tests with password=[secret removed: password]\n", "")
                    .trim()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shown("The tests pass."), [list(" "), "Ran cargo test".into()]);
    // The list was made before an earlier message.
    assert_eq!(shown("All done."), ["Ran cargo doc".into(), list("x")]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}
