use super::*;
use crate::ingest::{Agent, Ingester, transcripts};
use crate::steps::{self, Kind};
use crate::store::Store;

fn setup(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("agentmind-grok-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    (dir, store)
}

fn write(path: &Path, rows: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
}

fn ingest(store: &mut Store, home: &Path) {
    let mut ingester = Ingester::new();
    for (agent, path) in transcripts(&[(Agent::Grok, home)]) {
        assert_eq!(Agent::of_source(&path.to_string_lossy()), Agent::Grok);
        ingester.file(store, agent, &path).unwrap();
    }
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

const SAID: &str =
    "SELECT label || ' ' || substr(at, 1, 19) || ' ' || body FROM node WHERE kind = 'message' ORDER BY at, rowid";
const DID: &str =
    "SELECT e.src || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst WHERE e.rel = 'edited' ORDER BY 1";
const SESSIONS: &str = "SELECT s.id || ' ' || s.label || ' ' || s.body FROM node s WHERE s.kind = 'session' ORDER BY 1";
const USED: &str = "SELECT session || ' ' || model || ' ' || fresh || ' ' || cached || ' ' || output || ' ' || reasoning || ' ' || cost FROM usage ORDER BY key";

/// 2026-01-02T03:04:00Z, in milliseconds.
const START: i64 = 1_767_323_040_000;

fn row(second: i64, update: Value) -> Value {
    json!({"timestamp": START / 1000 + second, "method": "session/update", "params": {"sessionId": "a", "update": update,
        "_meta": {"agentTimestampMs": START + second * 1000, "totalTokens": 1000 + second}}})
}

fn chunk(second: i64, who: &str, text: &str, meta: Value) -> Value {
    row(
        second,
        json!({"sessionUpdate": format!("{who}_chunk"), "content": {"type": "text", "text": text}, "_meta": meta}),
    )
}

fn turn(second: i64, id: &str, usage: Value) -> Value {
    row(second, json!({"sessionUpdate": "turn_completed", "prompt_id": id, "stop_reason": "end_turn", "usage": usage}))
}

#[test]
fn a_session_of_version_1_is_read() {
    let (dir, mut store) = setup("first");
    let group = dir.join("sessions").join("%2Fnone%2Fshop");
    let log = group.join("a").join(LOG);
    let call = |second, id: &str, name: &str, input: Value| {
        row(
            second,
            json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": name, "rawInput": input, "_meta": {"x.ai/tool": {"name": name}}}),
        )
    };
    let ends = |second, id: &str, status: &str, code: i64, text: &str| {
        row(
            second,
            json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": status, "rawOutput": {"exit_code": code},
            "content": [{"type": "content", "content": {"type": "text", "text": text}}]}),
        )
    };
    let first = |n| json!({"promptIndex": n, "modelId": "grok-code"});
    let mut rows = vec![
        json!({"timestamp": START / 1000, "method": "_x.ai/session/update", "params": {"update": {"sessionUpdate": "hook_execution"}}}),
        chunk(1, "user_message", "Add coupons, password=zebrafish1", first(0)),
        chunk(2, "agent_thought", "Where is ", Value::Null),
        chunk(3, "agent_thought", "the cart?", Value::Null),
        call(
            4,
            "c1",
            "search_replace",
            json!({"file_path": "/none/shop/src/cart.rs", "old_string": "a", "new_string": "b"}),
        ),
        ends(5, "c1", "completed", 0, "done"),
        call(6, "c2", "run_terminal_command", json!({"command": "cargo test"})),
        ends(8, "c2", "completed", 1, "one test failed"),
        chunk(9, "agent_message", "Coupons ", Value::Null),
    ];
    write(&log, &rows[..2]);
    ingest(&mut store, &dir); // No summary yet.
    assert_eq!(column(&store, SESSIONS), ["session:a Add coupons, password=[secret removed: password] "]);
    let about = json!({"info": {"id": "a", "cwd": "/none/shop"}, "session_summary": "Add coupons", "generated_title": "Coupons in the cart", "current_model_id": "grok-code", "reasoning_effort": "high"});
    std::fs::write(log.with_file_name("summary.json"), about.to_string()).unwrap();
    write(&log, &rows);
    ingest(&mut store, &dir); // The answer goes on after this.
    rows.extend([
        chunk(10, "agent_message", "work.", Value::Null),
        turn(11, "p1", json!({"inputTokens": 300, "cachedReadTokens": 200, "outputTokens": 40, "reasoningTokens": 8, "costUsdTicks": 20_000_000,
            "modelUsage": {"grok-code": {"inputTokens": 300, "cachedReadTokens": 200, "outputTokens": 40, "reasoningTokens": 8}}})),
        chunk(12, "user_message", "A command ended", json!({"promptIndex": 1, "hideFromScrollback": true})),
        chunk(13, "agent_message", "I saw it.", Value::Null),
        turn(14, "task-completed-1", json!({"inputTokens": 10, "outputTokens": 1})),
        chunk(15, "user_message", "<fork-context>old words</fork-context>Now the docs", first(2)),
    ]);
    write(&log, &rows);
    let helper = group.join("b").join(LOG);
    write(
        &helper,
        &[
            chunk(4, "user_message", "Look for the cart", first(0)),
            chunk(5, "agent_message", "It is in src.", Value::Null),
            turn(6, "p9", json!({"inputTokens": 70, "outputTokens": 7})),
        ],
    );
    std::fs::write(
        helper.with_file_name("summary.json"),
        json!({"session_kind": "subagent", "parent_session_id": "a"}).to_string(),
    )
    .unwrap();
    ingest(&mut store, &dir);

    assert_eq!(
        column(&store, SAID),
        [
            "user 2026-01-02T03:04:01 Add coupons, password=[secret removed: password]",
            "assistant 2026-01-02T03:04:10 Coupons work.",
            "assistant 2026-01-02T03:04:13 I saw it.",
            "user 2026-01-02T03:04:15 Now the docs",
        ]
    );
    assert_eq!(column(&store, SESSIONS), ["session:a Coupons in the cart grok-code\nhigh"]);
    assert_eq!(column(&store, DID), ["session:a src/cart.rs"]);
    assert_eq!(
        column(&store, "SELECT label || ' ' || body FROM node WHERE kind = 'submessage' ORDER BY at"),
        ["user Look for the cart", "assistant It is in src."]
    );
    // Each turn has its own numbers, and what the first one cost.
    assert_eq!(column(&store, USED), ["session:a grok-code 100 200 40 8 2000", "session:a  10 0 1 0 0"]);
    assert_eq!(column(&store, "SELECT session || ' ' || used FROM context"), ["session:a 1015"]);

    let answer = store.conn.query_row("SELECT rowid FROM node WHERE body = 'Coupons work.'", [], |r| r.get(0)).unwrap();
    let steps = steps::stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap();
    let steps: Vec<_> =
        steps.iter().map(|step| (step.kind, step.text.as_str(), step.more.as_str(), step.failed, step.ms)).collect();
    assert_eq!(
        steps,
        [
            (Kind::Thought, "", "Where is the cart?", false, None),
            (Kind::Changed, "/none/shop/src/cart.rs", "", false, Some(1000)),
            (Kind::Ran, "cargo test", "one test failed", true, Some(2000)),
        ]
    );
    let output = steps::record(&store.conn, "session:a").unwrap().unwrap().output("c2").unwrap().unwrap();
    assert_eq!((output.asked.as_str(), output.text.as_deref()), ("cargo test", Some("one test failed")));

    let mut about = about;
    about["generated_title"] = "Coupons".into();
    std::fs::write(log.with_file_name("summary.json"), about.to_string()).unwrap();
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SESSIONS), ["session:a Coupons grok-code\nhigh"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_of_version_2_is_read() {
    let (dir, mut store) = setup("second");
    let host = dir.join("agent-host");
    let logs = host.join("projects").join("none-shop").join("agent-transcripts");
    let says = |role: &str, text: &str| json!({"role": role, "message": {"content": [{"type": "text", "text": text}]}});
    let helper = "00000000-0000-4000-8000-00000000000b";
    let log = logs.join("a").join("a.jsonl");
    let rows = [
        says(
            "user",
            "<timestamp>Thursday, Jan 1, 2026, 10:04 PM (UTC-5)</timestamp>\n<user_query>\nAdd coupons\n</user_query>",
        ),
        says("user", "<available_subagent_types>explore</available_subagent_types>"),
        json!({"role": "assistant", "message": {"content": [{"type": "text", "text": "Working on it"},
            {"type": "tool_use", "id": "call-0\nfc_0", "name": "StrReplace", "input": {"path": "/none/shop/src/cart.rs"}}]}}),
    ];
    write(&log, &rows[..2]);
    ingest(&mut store, &dir);
    assert_eq!(column(&store, SESSIONS), ["session:a Add coupons "], "nothing beside it is no reason to hide it");

    let words = [says("user", "<user_query>Look for the cart</user_query>"), says("assistant", "It is in src.")];
    let below = logs.join("a").join("subagents");
    write(&below.join(helper).join(format!("{helper}.jsonl")), &words);
    write(&below.join(format!("{helper}.jsonl")), &words); // A copy.
    let about = host.join("sessions").join("a");
    std::fs::create_dir_all(&about).unwrap();
    let meta = json!({"title": "Coupons in the cart", "workspacePaths": ["/none/shop"], "createdAtMs": START, "updatedAtMs": START + 60_000});
    std::fs::write(about.join("meta.json"), meta.to_string()).unwrap();
    let turn = |id: &str, input: i64| json!({"turnId": id, "endedAt": "2026-01-02T03:05:00.179312+00:00", "inputTokens": input, "cachedReadTokens": 20, "outputTokens": 9, "reasoningTokens": 2, "primaryModelId": "grok-4.7"});
    let usage = json!({"turns": [turn("t1", 120), turn(&format!("usage:{helper}:71:0:1"), 30)]});
    std::fs::write(about.join("usage.json"), usage.to_string()).unwrap();
    write(&log, &rows);
    ingest(&mut store, &dir);

    assert_eq!(
        column(&store, SAID),
        ["user 2026-01-02T03:04:00 Add coupons", "assistant 2026-01-02T03:04:00 Working on it"]
    );
    assert_eq!(column(&store, SESSIONS), ["session:a Coupons in the cart grok-4.7"]);
    assert_eq!(column(&store, DID), ["session:a src/cart.rs"]);
    assert_eq!(
        column(&store, "SELECT body FROM node WHERE kind = 'submessage' ORDER BY rowid"),
        ["Look for the cart", "It is in src."]
    );
    assert_eq!(column(&store, USED), ["session:a grok-4.7 100 20 9 2 0", "session:a grok-4.7 10 20 9 2 0"]);
    // Caught while it is written, and in a form that nobody knows.
    for usage in ["{\"turns\": [", "[7]"] {
        std::fs::write(about.join("usage.json"), usage).unwrap();
        ingest(&mut store, &dir);
    }
    assert_eq!(column(&store, USED).len(), 2);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_session_does_not_stop_the_reader() {
    let (dir, mut store) = setup("damaged");
    let log = dir.join("sessions").join("x").join("a").join(LOG);
    write(
        &log,
        &[
            json!(["\"role\":", 1]),
            json!({"params": 3, "sessionUpdate": "tool_call"}),
            json!({"params": {"update": {"sessionUpdate": "tool_call"}}}),
            json!({"update": {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Hello"}}}),
            json!({"params": {"update": {"sessionUpdate": "turn_completed", "usage": 7}}}),
        ],
    );
    std::fs::write(log.with_file_name("summary.json"), "[]").unwrap();
    ingest(&mut store, &dir);
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message'"), ["Hello"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_long_answer_stays_one_message_however_often_it_is_read() {
    let (dir, mut store) = setup("long");
    let log = dir.join("sessions").join("x").join("a").join(LOG);
    let mut rows = vec![chunk(1, "user_message", "Tell me all", json!({"promptIndex": 0}))];
    for second in 2..6 {
        rows.push(chunk(second, "agent_message", &format!("part {second} {}", "x".repeat(700_000)), Value::Null));
        write(&log, &rows);
        ingest(&mut store, &dir);
    }
    let said = column(&store, "SELECT substr(body, 1, 7) FROM node WHERE kind = 'message' ORDER BY at, rowid");
    assert_eq!(said, ["Tell me", "part 2"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_used_up_limit_pauses_the_session() {
    let (dir, mut store) = setup("limit");
    let folder = dir.join("sessions").join("%2Fnone%2Fshop").join("a");
    let over = json!({"sessionUpdate": "turn_completed", "prompt_id": "p1", "stop_reason": "rate_limit"});
    write(&folder.join("updates.jsonl"), &[chunk(0, "user_message", "Go on", json!({})), row(1, over)]);
    ingest(&mut store, &dir);
    let paused = crate::turns::paused(&store.conn).unwrap();
    assert_eq!(paused["a"].why, crate::turns::Why::Credit);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(&dir).unwrap();
}
