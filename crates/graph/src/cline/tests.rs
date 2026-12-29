use super::*;
use crate::edits::{What, wrote};
use crate::ingest::{Agent, Ingester, transcripts};
use crate::steps::{self, Kind, stretch};
use crate::store::Store;
use crate::turns::{Why, paused};

/// 2026-01-02T03:04:00Z, in milliseconds.
const START: i64 = 1_767_323_040_000;
const ID: &str = "1767323040000_a-b_1";

fn setup(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("agentmind-cline-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(ID)).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    (dir, store)
}

fn write(dir: &Path, name: &str, messages: &[Value]) -> PathBuf {
    let path = dir.join(ID).join(format!("{name}{END}"));
    let document = json!({"version": 1, "updated_at": "2026-01-02T03:04:00.000Z", "agent": "lead", "sessionId": ID,
        "origin": {"source": "cli", "mode": "user"}, "messages": messages, "system_prompt": "You are quokka."});
    std::fs::write(&path, format!("{document:#}\n")).unwrap();
    path
}

fn write_about(dir: &Path, title: &str, more: Value) {
    let mut about = json!({"version": 1, "session_id": ID, "status": "running", "pid": 1, "cwd": "/none/shop",
        "workspace_root": "/none/shop", "metadata": more});
    about["metadata"]["title"] = title.into();
    std::fs::write(dir.join(ID).join(format!("{ID}.json")), about.to_string()).unwrap();
}

fn ingest(store: &mut Store, dir: &Path) {
    let mut ingester = Ingester::new();
    for (agent, path) in transcripts(&[(Agent::Cline, dir)]) {
        assert_eq!(Agent::of_source(&path.to_string_lossy()), Agent::Cline);
        ingester.file(store, agent, &path).unwrap();
    }
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

const SAID: &str =
    "SELECT label || ' ' || substr(at, 12, 8) || ' ' || body FROM node WHERE kind = 'message' ORDER BY at, rowid";
const SESSIONS: &str = "SELECT label || ' ' || body FROM node WHERE kind = 'session'";

fn person(second: i64, words: &str) -> Value {
    json!({"id": "x", "role": "user", "ts": START + second * 1000,
        "content": [{"type": "text", "text": format!("<user_input mode=\"act\">{words}</user_input>")}]})
}

fn agent(second: i64, content: Value) -> Value {
    json!({"id": format!("other each time {second}"), "role": "assistant", "ts": START + second * 1000, "content": content,
        "modelInfo": {"id": "claude-sonnet-5", "provider": "anthropic"},
        "metrics": {"inputTokens": 1000 + second, "cacheReadTokens": 900, "cacheWriteTokens": 50, "outputTokens": 20, "cost": 0.5}})
}

fn back(second: i64, id: &str, content: Value) -> Value {
    json!({"role": "user", "ts": START + second * 1000,
        "content": [{"type": "tool_result", "tool_use_id": id, "name": "x", "content": content}]})
}

fn uses(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": input})
}

fn turn() -> Vec<Value> {
    vec![
        person(1, "Add coupons, password=zebrafish1"),
        agent(
            2,
            json!([{"type": "thinking", "thinking": "Where is the cart?", "signature": "never-kept"},
                uses("c1", "read_files", json!({"files": [{"path": "/none/shop/a.rs"}, {"path": "/none/shop/b.rs"}]})),
                uses("c2", "run_commands", json!({"commands": ["cargo test", {"command": "git", "args": ["status"]}]}))]),
        ),
        back(
            4,
            "c1",
            json!([{"query": "a", "result": "one", "success": true}, {"query": "b", "result": "", "error": "no such file", "success": false}]),
        ),
        back(
            5,
            "c2",
            json!([{"query": "t", "result": "one test failed", "error": "exit 1", "success": false}, {"query": "s", "result": "clean", "success": true}]),
        ),
        agent(
            6,
            json!([
                uses("c3", "editor", json!({"path": "/none/shop/new.rs", "new_text": "fn new() {}\n"})),
                uses("c4", "editor", json!({"path": "/none/shop/a.rs", "old_text": "one", "new_text": "two"})),
                uses(
                    "c5",
                    "apply_patch",
                    json!({"input": "*** Begin Patch\n*** Update File: /none/shop/c.rs\n@@\n-x\n+y\n*** End Patch"})
                ),
                uses("c6", "spawn_agent", json!({"task": "Look at the docs", "systemPrompt": "s"}))
            ]),
        ),
        back(7, "c4", json!(r#"{"query":"edit:/none/shop/a.rs","result":"","error":"not found","success":false}"#)),
        back(8, "c6", json!(r#"{"text":"The docs are fine.","iterations":2,"finishReason":"completed","usage":{}}"#)),
        json!({"role": "user", "ts": START + 8500, "content": "Do not stop yet.", "metadata": {"kind": "completion_reminder"}}),
        agent(9, json!([{"type": "text", "text": "Coupons work."}])),
    ]
}

#[test]
fn a_session_is_read_and_goes_on_where_it_stopped() {
    let (dir, mut store) = setup("read");
    let mut said = turn();
    write(&dir, ID, &said[..1]);
    ingest(&mut store, &dir); // Nothing tells its title yet.
    assert_eq!(column(&store, SESSIONS), ["Add coupons, password=[secret removed: password] "]);
    write_about(&dir, "Coupons in the cart", json!({}));
    let log = write(&dir, ID, &said);
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SESSIONS), ["Coupons in the cart claude-sonnet-5"]);
    let first = ["user 03:04:01 Add coupons, password=[secret removed: password]", "assistant 03:04:09 Coupons work."];
    assert_eq!(column(&store, SAID), first);
    assert_eq!(
        column(&store, "SELECT n.label FROM edge e JOIN node n ON n.id = e.dst WHERE e.rel = 'edited' ORDER BY 1"),
        ["a.rs", "c.rs", "new.rs"]
    );
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'project'"), ["local/shop"]);
    // The cache is a part of the input, and the price is Cline's.
    let used = "SELECT agent || ' ' || model || ' ' || fresh || ' ' || cached || ' ' || written || ' ' || output || ' ' || cost FROM usage ORDER BY at";
    assert_eq!(
        column(&store, used),
        [
            "cline claude-sonnet-5 52 900 50 20 500000",
            "cline claude-sonnet-5 56 900 50 20 500000",
            "cline claude-sonnet-5 59 900 50 20 500000"
        ]
    );
    assert_eq!(column(&store, "SELECT used || '' FROM context"), ["1029"]);
    assert_eq!(column(&store, "SELECT substr(ended, 12, 8) FROM turn_time"), ["03:04:09"]);

    let whole = std::fs::read(&log).unwrap();
    std::fs::write(&log, &whole[..whole.len() / 2]).unwrap();
    let error = Ingester::new().file(&mut store, Agent::Cline, &log).unwrap_err();
    assert!(matches!(error, crate::Error::Io(error) if error.kind() == ErrorKind::InvalidData));
    assert_eq!(column(&store, SAID), first);

    let place = "SELECT id FROM node WHERE kind = 'message' ORDER BY at";
    let before = column(&store, place);
    said.extend([
        json!({"role": "user", "ts": START + 20_000, "content": [
            {"type": "text", "text": "<mode_notice>The user switched.</mode_notice><user_input mode=\"plan\"><user_command slash=\"team\">Now the docs</user_command></user_input>"},
            {"type": "image", "data": "AAAA", "mediaType": "image/png"}]}),
        json!({"role": "assistant", "ts": START + 21_000, "content": [{"type": "text", "text": "No credit."}], "metadata": {"displayOnly": true, "displayRole": "error"}}),
    ]);
    write(&dir, ID, &said);
    write_about(&dir, "Coupons and docs", json!({}));
    ingest(&mut store, &dir);
    assert_eq!(column(&store, place)[..2], before);
    assert_eq!(
        column(&store, SAID)[2..],
        ["user 03:04:20 [Picture]\n/team Now the docs", "assistant 03:04:21 No credit."]
    );
    assert_eq!(paused(&store.conn).unwrap()[ID].why, Why::Error);
    write_about(&dir, "Only a new title", json!({}));
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SESSIONS), ["Only a new title claude-sonnet-5"]);

    // After an undo the later messages are gone.
    write(&dir, ID, &said[..1]);
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SAID), first[..1]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn each_command_and_file_of_one_call_is_a_step() {
    let (dir, mut store) = setup("steps");
    write_about(&dir, "Coupons", json!({}));
    write(&dir, ID, &turn());
    ingest(&mut store, &dir);
    let answer = "SELECT rowid FROM node WHERE kind = 'message' AND label = 'assistant'";
    let answer: i64 = store.conn.query_row(answer, [], |r| r.get(0)).unwrap();
    let steps = stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap();
    let told: Vec<_> = steps.iter().map(|step| (step.kind, &*step.text, step.failed)).collect();
    assert_eq!(
        told,
        [
            (Kind::Thought, "", false),
            (Kind::Read, "a.rs", false),
            (Kind::Read, "b.rs", true),
            (Kind::Ran, "cargo test", true),
            (Kind::Ran, "git status", false),
            (Kind::Changed, "/none/shop/new.rs", false),
            (Kind::Changed, "/none/shop/a.rs", true),
            (Kind::Changed, "/none/shop/c.rs", false),
            (Kind::Asked, "Look at the docs", false),
        ]
    );
    assert_eq!(
        (&*steps[0].more, steps[3].ms, &*steps[3].more),
        ("Where is the cart?", Some(3000), "one test failed\nexit 1")
    );
    let record = steps::record(&store.conn, &format!("session:{ID}")).unwrap().unwrap();
    let output = |id: &str| record.output(id).unwrap().unwrap().text;
    assert_eq!(output("c2.1").as_deref(), Some("clean"));
    assert_eq!(output("c6").as_deref(), Some("The docs are fine."));

    let files = wrote(&store.conn, &[format!("session:{ID}")]).unwrap().read(str::to_string).unwrap();
    let files: Vec<_> = files.into_iter().map(|file| (file.path, file.what)).collect();
    assert_eq!(
        files,
        [
            ("/none/shop/new.rs".into(), What::Whole("fn new() {}\n".into())),
            ("/none/shop/c.rs".into(), What::Parts(vec![("x".into(), "y".into())])),
        ]
    );
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_commit_is_found_in_what_a_command_printed() {
    let (dir, mut store) = setup("commit");
    write_about(&dir, "Coupons", json!({}));
    let commit = json!({"commands": ["cargo test", "git commit -m 'Add coupons to the cart'"]});
    let printed = json!([{"result": "ok", "success": true}, {"result": "[main 1234567] Add coupons to the cart\n 1 file changed", "success": true}]);
    write(
        &dir,
        ID,
        &[person(1, "Commit it"), agent(2, json!([uses("c1", "run_commands", commit)])), back(3, "c1", printed)],
    );
    ingest(&mut store, &dir);
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["1234567 Add coupons to the cart"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_sub_agent_belongs_to_its_session() {
    let (dir, mut store) = setup("helpers");
    write_about(&dir, "Coupons", json!({}));
    write(&dir, ID, &turn());
    // Cline fills this file only when the sub-agent has ended.
    write(&dir, "agent_1", &[]);
    ingest(&mut store, &dir);
    let helpers = "SELECT n.id || ' ' || n.label || ' ' || replace(n.body, char(10), ' ') FROM node n WHERE kind = 'subagent' ORDER BY 1";
    assert_eq!(column(&store, helpers), [format!("subagent:{ID}/agent_1 Untitled sub-agent 0 ")]);
    let began = "SELECT at FROM edge WHERE rel = 'part_of' AND at <> ''";
    assert_eq!(column(&store, began).len(), 1);
    let done = json!([uses("s", "submit_and_exit", json!({"summary": "The docs are fine.", "verified": true}))]);
    let said = [person(3, "Look at the docs"), agent(4, done), back(5, "s", json!("The docs are fine."))];
    write(&dir, "agent_1", &said);
    write(&dir, "reviewer__x1", &said);
    ingest(&mut store, &dir);
    assert_eq!(
        column(&store, helpers),
        [
            format!("subagent:{ID}/agent_1 Look at the docs ended "),
            format!("subagent:{ID}/reviewer__x1 Look at the docs ended reviewer")
        ]
    );
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'submessage' ORDER BY id")[1], "The docs are fine.");
    let last = "SELECT substr(at, 12, 8) FROM node WHERE id LIKE 'subagent:%reviewer__x1'";
    assert_eq!(column(&store, last), ["03:04:04"]);
    assert_eq!(column(&store, "SELECT DISTINCT session FROM usage"), [format!("session:{ID}")]);
    assert_eq!(column(&store, SAID).len(), 2);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_cline_imported_from_another_agent_is_not_read_twice() {
    let (dir, mut store) = setup("import");
    write_about(&dir, "Coupons", json!({"importedFrom": {"tool": "codex", "importedAt": "2026-01-02T03:05:00.000Z"}}));
    let log = write(&dir, ID, &[person(1, "Said in Codex")]);
    let mark = |log: &Path| {
        let text = std::fs::read_to_string(log).unwrap().replace(r#""mode": "user""#, r#""mode": "import""#);
        std::fs::write(log, text).unwrap();
    };
    mark(&log);
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SESSIONS), [""; 0]);
    mark(&write(&dir, ID, &[person(1, "Said in Codex"), person(70, "Said in Cline")]));
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SAID), ["user 03:05:10 Said in Cline"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}
