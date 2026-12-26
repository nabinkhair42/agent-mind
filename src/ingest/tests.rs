use super::*;
use super::commits::folders;
use super::files::{UNPACKED, Unpacked};
use super::project::{ASK_AGAIN, from_git_bash, join, normalize_remote, parse_ssh_hosts, tidy};
use crate::secrets::clean;
use crate::store::{clip, put_edge};
use crate::team::{BELOW, NOT_TYPED, SIGNED};
use crate::turns::Rights;
use ruzstd::decoding::StreamingDecoder;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::json;
use std::fs::File;
use std::io::{self, Write};
use std::process::Command;
use std::time::Duration;

const A: &str = "11111111-1111-1111-1111-111111111111";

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

fn write(path: &Path, rows: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, rows.iter().map(|r| format!("{r}\n")).collect::<String>()).unwrap();
}

fn append(path: &Path, bytes: &[u8]) {
    File::options().append(true).open(path).unwrap().write_all(bytes).unwrap();
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn messages(store: &Store) -> Vec<String> {
    column(store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id")
}

fn user(at: &str, text: &str) -> Value {
    json!({"type":"user","timestamp":at,"cwd":"/none/shop","origin":{"kind":"human"},"message":{"content":text}})
}

fn assistant(at: &str, part: Value) -> Value {
    json!({"type":"assistant","timestamp":at,"cwd":"/none/shop","message":{"content":[part]}})
}

fn edit(at: &str, file: &str) -> Value {
    assistant(at, json!({"type":"tool_use","id":"e","name":"Edit","input":{"file_path":file}}))
}

fn bash(at: &str, id: &str, cwd: &Path, command: &str) -> Value {
    let mut row = assistant(at, json!({"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}));
    row["cwd"] = json!(cwd);
    row
}

fn result(at: &str, id: &str, output: &str) -> Value {
    json!({"type":"user","timestamp":at,"message":{"content":[{"type":"tool_result","tool_use_id":id,"content":output}]}})
}

fn run_git(dir: &Path, args: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    let out = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t.test"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn claude_session_is_read_incrementally() {
    let (dir, mut store) = setup("claude");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    write(&path, &[
        user(&at, "<system-reminder>x</system-reminder>Add coupon support"),
        json!({"type":"user","isMeta":true,"timestamp":at,"message":{"content":"hidden meta"}}),
        json!({"type":"ai-title","aiTitle":"Coupon support"}),
        assistant(&at, json!({"type":"text","text":"Coupons now work at checkout"})),
        edit(&at, "/none/shop/src/cart.rs"),
        bash(&at, "c1", Path::new("/none/shop"), "git commit -m x"),
        result(&at, "c1", "[main 1a2b3c4] Add coupons\n 1 file changed"),
        result(&at, "c2", "[main 9999999] Printed by something else"),
    ]);
    let half = assistant(&at, json!({"type":"text","text":"Expiry dates too"})).to_string();
    append(&path, &half.as_bytes()[..40]);

    let mut ingester = Ingester::new();
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
    let recent = store.recent("shop", 24).unwrap();
    for want in ["Coupon support", "local/shop", "1a2b3c4 Add coupons", "src/cart.rs", "Coupons now work"] {
        assert!(recent.contains(want), "missing {want} in {recent}");
    }
    assert!(!recent.contains("9999999"));
    assert!(store.search("hidden", "").unwrap().contains("Nothing found"));
    assert!(store.search("expiry", "").unwrap().contains("Nothing found"));
    assert!(!ingester.file(&mut store, Agent::Claude, &path).unwrap(), "a half-written row is not progress");

    append(&path, format!("{}\n", &half[40..]).as_bytes());
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
    assert!(store.search("expiry", "shop").unwrap().contains("Expiry dates too"));
    assert!(store.search("expiry", "other-project").unwrap().contains("Nothing found"));
    let log = store.session(&format!("session:{A}"), 50).unwrap();
    assert_eq!(log.matches("assistant:").count(), 2);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_is_called_what_its_person_called_it_and_keeps_its_other_names() {
    let (dir, mut store) = setup("names");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let title = |name: &str| json!({"type":"ai-title","aiTitle":name});
    let agent_name = |name: &str| json!({"type":"agent-name","agentName":name});
    let label = |store: &Store| column(store, "SELECT label FROM node WHERE kind = 'session'").remove(0);
    let called = |store: &Store| column(store, "SELECT name FROM called ORDER BY name").join(", ");
    write(&path, &[user(&at, "Round the cart"), title("Fix the cart"), agent_name("basket"), title("Cart in cents")]);
    let mut ingester = Ingester::new();
    let mut read = |store: &mut Store| ingester.file(store, Agent::Claude, &path).unwrap();
    read(&mut store);
    assert_eq!((label(&store).as_str(), called(&store).as_str()), ("basket", "Cart in cents, Fix the cart"));

    // `/rename` in a session where nothing else is said. The other row for it says less.
    append(&path, format!("{}\n{}\n", json!({"type":"custom-title","customTitle":"cents, password=zebrafish1"}), agent_name("later")).as_bytes());
    assert!(read(&mut store));
    assert_eq!(label(&store), "cents, password=[secret removed: password]");
    assert_eq!(called(&store), "Cart in cents, Fix the cart, basket, later");

    // A graph from before looks at the end of a transcript once more, and does not lose what it knew.
    store.conn.execute_batch("DELETE FROM meta WHERE key = 'person_names'; UPDATE node SET label = 'Fix the cart' WHERE kind = 'session'; DELETE FROM called; UPDATE source SET title = 'Fix the cart', custom_title = 0, used = 'kept'").unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert!(Ingester::new().file(&mut store, Agent::Claude, &path).unwrap());
    assert_eq!(label(&store), "cents, password=[secret removed: password]");
    assert_eq!(called(&store), "Cart in cents, Fix the cart, basket, later");
    assert_eq!(column(&store, "SELECT used FROM source"), ["kept"]);
    store.delete(&[A.into()]).unwrap();
    assert_eq!(called(&store), "", "a deleted session leaves no name");
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn codex_session_is_read() {
    let (dir, mut store) = setup("codex");
    let at = now(&store);
    let path = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
    let mut rows = vec![json!({"type":"session_meta","timestamp":at,"payload":{"cwd":"/none/web"}})];
    rows.extend(
        [
            json!({"type":"message","role":"developer","content":[{"text":"system text"}]}),
            json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
            json!({"type":"message","role":"user","content":[{"text":"Fix the login bug"}]}),
            json!({"type":"custom_tool_call","call_id":"c","input":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}),
            json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}),
            json!({"type":"custom_tool_call_output","call_id":"d","output":[{"type":"text","text":"[fix/login abcdef1] Fix login"}]}),
        ]
        .map(|payload| json!({"type":"response_item","timestamp":at,"payload":payload})),
    );
    write(&path, &rows);
    assert!(Ingester::new().file(&mut store, Agent::Codex, &path).unwrap());
    let recent = store.recent("", 1).unwrap();
    for want in ["Fix the login bug", "session:22222222-2222-2222-2222-222222222222", "local/web", "src/login.rs", "abcdef1 Fix login"] {
        assert!(recent.contains(want), "missing {want} in {recent}");
    }
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_transcript_says_why_the_next_follow_up_has_to_wait() {
    use crate::turns::{Why::*, paused};
    let (dir, mut store) = setup("turns");
    let mut ingester = Ingester::new();
    let clock = std::cell::Cell::new(0);
    // Each row a second later than the one before.
    let mut read = |agent: Agent, id: &str, path: &Path, row: Value| {
        clock.set(clock.get() + 1);
        let mut row = row;
        row["timestamp"] = json!(format!("2026-12-24T01:{:02}:{:02}.000Z", clock.get() / 60, clock.get() % 60));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::options().append(true).create(true).open(path).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
        ingester.file(&mut store, agent, path).unwrap();
        paused(&store.conn).unwrap().remove(id).map(|pause| (pause.why, pause.until))
    };

    let claude = dir.join(format!("{A}.jsonl"));
    let mut read_claude = |row| read(Agent::Claude, A, &claude, row);
    let said = |text: &str| assistant("", json!({"type":"text","text":text}));
    let failed = |error: &str, more: Value| {
        let mut row = said("made up");
        (row["isApiErrorMessage"], row["error"], row["quotaLimits"]) = (json!(true), json!(error), more);
        row
    };
    assert_eq!(read_claude(user("", "Fix the cart")), None);
    assert_eq!(read_claude(user("", "[Request interrupted by user]")), Some((Stopped, None)));
    assert_eq!(read_claude(user("", "Go on")), Some((Stopped, None)), "nothing was answered yet");
    assert_eq!(read_claude(said("Done")), None);
    assert_eq!(read_claude(failed("rate_limit", json!({"status":"rejected","resetsAt":4102444800_i64}))), Some((Credit, Some(4102444800))));
    assert_eq!(read_claude(failed("rate_limit", Value::Null)), Some((Error, None)), "only too busy for a moment");
    assert_eq!(read_claude(failed("billing_error", Value::Null)), Some((Credit, None)));
    let mut helper = said("words of a helper");
    helper["isSidechain"] = json!(true);
    assert_eq!(read_claude(helper), Some((Credit, None)));

    let id = "22222222-2222-2222-2222-222222222222";
    let codex = dir.join(format!("rollout-2026-12-24T01-02-03-{id}.jsonl"));
    let mut read_codex = |payload: Value| read(Agent::Codex, id, &codex, json!({"type":"event_msg","payload":payload}));
    let limits = |used: f64| json!({"type":"token_count","rate_limits":{"primary":{"used_percent":used,"resets_at":4102444800_i64},"secondary":{"used_percent":7.0,"resets_at":4102444900_i64}}});
    let ends = |error: &str| json!({"type":"task_complete","error":{"message":"made up","codex_error_info":error}});
    assert_eq!(read_codex(json!({"type":"task_started","started_at":1})), None);
    assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"interrupted"})), Some((Stopped, None)));
    assert_eq!(read_codex(json!({"type":"task_complete"})), None);
    assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"replaced"})), None);
    assert_eq!(read_codex(limits(100.)), None);
    assert_eq!(read_codex(ends("usage_limit_exceeded")), Some((Credit, Some(4102444800))));
    assert_eq!(read_codex(ends("server_overloaded")), Some((Error, None)));
    read_codex(limits(12.));
    assert_eq!(read_codex(ends("api_key_spend_limit_exceeded")), Some((Credit, None)));
    let context = json!({"type":"turn_context","timestamp":"2026-12-24T01:30:00.000Z","payload":{"sandbox_policy":{"type":"workspace-write"}}});
    File::options().append(true).open(&codex).unwrap().write_all(format!("{context}\n").as_bytes()).unwrap();

    let (id, copilot) = ("c1", dir.join("session-state/c1/events.jsonl"));
    let mut read_copilot = |kind: &str, data: Value| read(Agent::Copilot, id, &copilot, json!({"type":kind,"data":data}));
    assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), Some((Stopped, None)));
    assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
    assert_eq!(read_copilot("session.error", json!({"errorType":"quota"})), Some((Credit, None)));
    assert_eq!(read_copilot("session.error", json!({"errorType":"query"})), Some((Error, None)));

    // A graph from before the turns were kept looks for the last one once, and stores no message again.
    let kept = "SELECT session || why || rights || started || ended FROM turn WHERE started <> ''";
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    let before = column(&store, kept);
    assert!(before[0].contains("creditwrite2026"), "{before:?}");
    store.conn.execute_batch("DELETE FROM turn WHERE started <> ''").unwrap();
    assert!(Ingester::new().file(&mut store, Agent::Codex, &codex).is_ok() && column(&store, kept) == before);
    let looked = store.conn.total_changes();
    assert!(!Ingester::new().file(&mut store, Agent::Codex, &codex).unwrap() && store.conn.total_changes() == looked);

    // A transcript that is written anew says all of it again.
    std::fs::write(&claude, format!("{}\n", user("2026-12-24T02:00:00.000Z", "Fix the cart"))).unwrap();
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert!(!paused(&store.conn).unwrap().contains_key(A));
    assert_eq!(column(&store, "SELECT substr(started, 12, 8) || ' ' || substr(ended, 12, 8) FROM turn WHERE started <> ''"), ["01:00:09 01:00:17"]);

    // The last permission mode counts, also one that was chosen and not used yet.
    let mut goes_on_with = |row: Value| {
        File::options().append(true).open(&claude).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
        ingester.file(&mut store, Agent::Claude, &claude).unwrap();
        crate::turns::rights(&store.conn).unwrap().get(A).copied()
    };
    let mut asked = user("2026-12-24T02:00:01.000Z", "Go on");
    asked["permissionMode"] = json!("acceptEdits");
    assert_eq!(goes_on_with(asked), Some(Rights::Write));
    assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":"plan"})), Some(Rights::Read));
    assert_eq!(goes_on_with(said("Done")), Some(Rights::Read));
    for judged in ["auto", "default", "dontAsk", "bypassPermissions"] {
        assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":judged})), None, "{judged}");
    }
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn copilot_sessions_keep_apart_what_a_person_typed() {
    let (dir, mut store) = setup("copilot");
    let at = now(&store);
    let path = dir.join("session-state").join(A).join("events.jsonl");
    let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
    let mut helper = row("assistant.message", json!({"content":"words of a helper"}));
    helper["agentId"] = json!("h1");
    write(&path, &[
        row("session.start", json!({"sessionId":A,"context":{"cwd":"/none/shop"}})),
        row("user.message", json!({"content":"Add coupon support","transformedContent":"hidden"})),
        row("user.message", json!({"content":"from another agent","source":"agent-7"})),
        row("user.message", json!({"content":"go on","isAutopilotContinuation":true})),
        helper,
        row("assistant.message", json!({"content":"Coupons work now"})),
        row("tool.execution_start", json!({"toolCallId":"c1","toolName":"bash","arguments":{"command":"git commit -m x"}})),
    ]);
    assert_eq!(transcripts(&[(Agent::Copilot, &dir)]), [(Agent::Copilot, path.clone())]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Copilot, &path).unwrap();
    let printed = "[main (root-commit) 1a2b3c4] Add coupons\n<exited with exit code 0>";
    let done = [
        row("tool.execution_complete", json!({"toolCallId":"c0","success":true,"fileEdits":[{"path":"/none/shop/src/cart.rs","kind":"edit"}]})),
        row("tool.execution_complete", json!({"toolCallId":"c1","success":true,"result":{"content":printed}})),
    ];
    append(&path, done.map(|r| format!("{r}\n")).concat().as_bytes());
    ingester.file(&mut store, Agent::Copilot, &path).unwrap();
    assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
    let session = column(&store, "SELECT DISTINCT src FROM edge WHERE rel IN ('committed', 'edited')");
    assert_eq!(session, [format!("session:{A}")]);
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind"), ["1a2b3c4 Add coupons", "src/cart.rs"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_knows_the_model_it_last_used() {
    let (dir, mut store) = setup("models");
    let at = "2026-01-02T03:04:05.000Z";
    let used = |store: &Store| column(store, "SELECT replace(body, char(10), ' ') FROM node WHERE kind = 'session'").remove(0);
    let mut ingester = Ingester::new();
    let answer = |model: &str, effort: Option<&str>| {
        let mut row = assistant(at, json!({"type":"text","text":"Done."}));
        (row["message"]["model"], row["effort"]) = (json!(model), json!(effort));
        row
    };
    let claude = dir.join(format!("projects/shop/{A}.jsonl"));
    write(&claude, &[user(at, "Fix it"), answer("claude-opus-5-5", Some("high"))]);
    assert!(ingester.file(&mut store, Agent::Claude, &claude).unwrap());
    assert_eq!(used(&store), "claude-opus-5-5 high");
    // Claude Code's own words name no model, and a helper's model is not that of the session.
    let mut helper = answer("claude-haiku-5-5", None);
    helper["isSidechain"] = json!(true);
    append(&claude, format!("{}\n{helper}\n", answer("<synthetic>", None)).as_bytes());
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert_eq!(used(&store), "claude-opus-5-5 high");
    append(&claude, format!("{}\n", answer("claude-sonnet-5-5", None)).as_bytes());
    ingester.file(&mut store, Agent::Claude, &claude).unwrap();
    assert_eq!(used(&store), "claude-sonnet-5-5");

    // A graph from before it knew models looks for them once, and stores nothing else again.
    store.conn.execute_batch("UPDATE node SET body = ''; ALTER TABLE source DROP COLUMN used;").unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    // Only now: a graph that opens with an empty list of changes shares everything for the first time.
    store.conn.execute_batch("DELETE FROM change").unwrap();
    assert!(Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
    assert_eq!(used(&store), "claude-sonnet-5-5");
    assert_eq!(column(&store, "SELECT id FROM change"), [format!("session:{A}")], "only this goes to teammates");
    assert!(!Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
    drop(store);

    let (_, mut store) = setup("models");
    let codex = dir.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{A}.jsonl"));
    let turn = |model: &str, effort: Option<&str>| json!({"type":"turn_context","timestamp":at,"payload":{"cwd":"/none/shop","model":model,"effort":effort}});
    let said = json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix it"}]}});
    write(&codex, &[turn("gpt-6-sol", Some("low")), said]);
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    assert_eq!(used(&store), "gpt-6-sol low");
    append(&codex, format!("{}\n", turn("gpt-6.3-astra", None)).as_bytes());
    ingester.file(&mut store, Agent::Codex, &codex).unwrap();
    assert_eq!(used(&store), "gpt-6.3-astra", "also before anything is said in the new turn");
    drop(store);

    let (_, mut store) = setup("models");
    let copilot = dir.join(format!("session-state/{A}/events.jsonl"));
    let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
    write(
        &copilot,
        &[
            row("session.start", json!({"context":{"cwd":"/none/shop"},"selectedModel":"auto","reasoningEffort":"medium"})),
            row("user.message", json!({"content":"Fix it"})),
            row("assistant.message", json!({"content":"Done.","model":"gpt-6-sol"})),
        ],
    );
    ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
    assert_eq!(used(&store), "gpt-6-sol medium");
    append(&copilot, format!("{}\n", row("session.model_change", json!({"newModel":"claude-opus-5-5"}))).as_bytes());
    ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
    assert_eq!(used(&store), "claude-opus-5-5");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn antigravity_steps_can_repeat_and_the_uncut_log_is_preferred() {
    let (dir, mut store) = setup("antigravity");
    let logs = dir.join("antigravity-cli").join("brain").join(A).join(".system_generated").join("logs");
    let (short, full) = (logs.join("transcript.jsonl"), logs.join("transcript_full.jsonl"));
    let step = |n: u8, source: &str, kind: &str, content: &str| {
        json!({"step_index":n,"source":source,"type":kind,"created_at":now(&store),"content":content})
    };
    let mut works = step(1, "MODEL", "PLANNER_RESPONSE", "Working on it");
    works["tool_calls"] = json!([
        {"name":"run_command","args":{"CommandLine":"git commit -m x","Cwd":"/none/shop"},"output":"[main 1a2b3c4] Add coupons"},
        {"name":"write_file","args":{"Path":"/none/shop/src/cart.rs"}},
    ]);
    let rows = [
        step(0, "USER_EXPLICIT", "USER_INPUT", "Add coupon support"),
        works,
        step(2, "MODEL", "VIEW_FILE", "text of a file"),
        step(3, "SYSTEM", "NOTE", "text of the program"),
        step(1, "MODEL", "PLANNER_RESPONSE", "Coupons work now"),
    ];
    write(&short, &rows[..1]);
    assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, short)]);
    write(&full, &rows[..1]);
    assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, full.clone())]);
    let mut ingester = Ingester::new();
    let projects = |store: &Store| column(store, "SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in'");
    ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
    assert_eq!(projects(&store), ["local/unknown"]);
    append(&full, rows[1..].iter().map(|r| format!("{r}\n")).collect::<String>().as_bytes());
    ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
    assert_eq!(projects(&store), ["local/shop"]);
    assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind"), ["1a2b3c4 Add coupons", "src/cart.rs"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_patch_names_its_files_however_it_is_escaped() {
    let raw = "*** Begin Patch\n*** Update File: src\\new.rs\n+x\n*** Add File: b c.rs\n+y\n*** End Patch";
    let once = json!({"input": raw}).to_string();
    let twice = json!({"code": once}).to_string();
    for input in [raw, &raw.replace('\n', "\r\n"), &once, &twice, "a('*** Begin Patch' + '\\n*** Update File: src/new.rs\\n+x')"] {
        let row = json!({"type":"response_item","payload":{"type":"function_call","call_id":"c","arguments":input}});
        let mut pass = Pass { session: "s".into(), ..Pass::new(Source::default(), None) };
        let files = codex_events(&row, &mut pass).into_iter().filter_map(|e| if let Event::Edited(file) = e { Some(file.replace('\\', "/")) } else { None });
        assert_eq!(files.collect::<Vec<_>>(), ["src/new.rs", "b c.rs"][..if input.starts_with('a') { 1 } else { 2 }], "{input}");
    }
}

#[test]
fn a_transcript_goes_on_after_codex_compresses_and_unpacks_it() {
    let (dir, mut store) = setup("compressed");
    let day = ["sessions", "2026", "12", "24"].iter().fold(dir.clone(), |folder, part| folder.join(part));
    let plain = day.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
    let zst = plain.with_extension("jsonl.zst");
    let at = now(&store);
    let row = |payload: Value| format!("{}\n", json!({"type":"response_item","timestamp":at,"payload":payload}));
    let say = |text: &str| row(json!({"type":"message","role":"user","content":[{"text":text}]}));
    let pack = |text: &str| compress_to_vec(text.as_bytes(), CompressionLevel::Fastest);
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Codex, &dir)]);
        assert_eq!(found.len(), 1);
        ingester.file(store, found[0].0, &found[0].1)
    };
    let commit = row(json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}));
    let mut text = say("one") + &say(&"long ".repeat(500_000)) + &commit;
    write(&plain, &[]);
    std::fs::write(&plain, &text).unwrap();
    assert!(scan(&mut store).unwrap());
    let before = messages(&store);

    std::fs::write(&zst, pack("not this one")).unwrap();
    assert!(!scan(&mut store).unwrap(), "the plain file comes first");
    std::fs::write(&zst, pack(&text)).unwrap();
    std::fs::remove_file(&plain).unwrap();
    assert!(!scan(&mut store).unwrap(), "nothing new");
    assert_eq!(messages(&store), before);

    // More was said before the file was compressed than was read.
    text += &row(json!({"type":"custom_tool_call_output","call_id":"d","output":"[main abcdef1] Fix login"}));
    text += &say("two");
    std::fs::write(&zst, pack(&text)).unwrap();
    assert!(scan(&mut store).unwrap());
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["abcdef1 Fix login"]);

    std::fs::write(&plain, text + &say("three")).unwrap();
    std::fs::remove_file(&zst).unwrap();
    assert!(scan(&mut store).unwrap());
    let mut said = messages(&store);
    said.retain(|m| !before.contains(m));
    assert_eq!(said, ["two", "three"]);
    assert_eq!(messages(&store).len(), 4);
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'session'").len(), 1);
    assert_eq!(column(&store, "SELECT path FROM source"), [plain.to_string_lossy()]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_damaged_compressed_transcript_is_an_error_until_it_changes() {
    let (dir, mut store) = setup("damaged");
    let zst = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl.zst");
    let row = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}});
    let good = compress_to_vec(format!("{row}\n").as_bytes(), CompressionLevel::Fastest);
    let mut ingester = Ingester::new();
    for bad in [&good[..good.len() - 9], b"no zstd", &[&good[..], b"more"].concat()] {
        std::fs::write(&zst, bad).unwrap();
        assert!(ingester.file(&mut store, Agent::Codex, &zst).is_err());
        assert!(messages(&store).is_empty());
    }
    std::fs::write(&zst, &good).unwrap();
    assert!(ingester.file(&mut store, Agent::Codex, &zst).unwrap());
    assert_eq!(messages(&store), ["hello"]);

    let read = |left| {
        let frame = StreamingDecoder::new(&good[..]).unwrap();
        Unpacked { frame, left }.read_to_end(&mut Vec::new())
    };
    let size = read(UNPACKED).unwrap() as u64;
    assert!(read(size).is_ok() && read(size - 1).is_err());
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn threads_codex_imported_are_not_read_twice() {
    let (dir, mut store) = setup("imports");
    let thread = |n: u8| format!("{n}2222222-2222-2222-2222-222222222222");
    std::fs::write(dir.join("original.jsonl"), "").unwrap();
    let record = |n, file: &str| json!({"imported_thread_id": thread(n), "source_path": dir.join(file)});
    let list = json!({"records": [record(1, "original.jsonl"), record(2, "deleted.jsonl")]});
    std::fs::write(dir.join("external_agent_session_imports.json"), list.to_string()).unwrap();
    let imported_at = "2026-12-24T00:00:00.000Z";
    let message = |id: Value, text: &str| {
        json!({"type":"response_item","timestamp":imported_at,"payload":{"type":"message","role":"user","id":id,"content":[{"text":text}]}})
    };
    for n in [1, 2] {
        let path = dir.join(format!("sessions/2026/12/24/rollout-2026-12-24T00-00-00-{}.jsonl", thread(n)));
        write(&path, &[
            json!({"type":"event_msg","timestamp":imported_at,"payload":{"type":"task_started","started_at":1767225600}}),
            message(Value::Null, &format!("copied {n}")),
            message(Value::Null, "[external_agent_tool_call: Bash]"),
            message(json!("m1"), &format!("continued {n}")),
        ]);
        Ingester::new().file(&mut store, Agent::Codex, &path).unwrap();
    }
    assert_eq!(messages(&store), ["continued 1", "copied 2", "continued 2"]);
    assert_eq!(column(&store, "SELECT at FROM node WHERE body = 'copied 2'"), ["2026-01-01T00:00:00.000Z"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_what_a_person_typed_is_theirs() {
    let (dir, mut store) = setup("typed");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let queued = |kind: &str, text: &str| {
        json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":kind},"prompt":[{"type":"text","text":text}]}})
    };
    let bare = |text: &str| json!({"type":"user","timestamp":at,"message":{"content":text}});
    let mut summary = bare("This session is being continued");
    summary["isCompactSummary"] = json!(true);
    write(&path, &[
        user(&at, "<pasted_content id=\"1\">log</pasted_content> what is this?"),
        user(&at, "<ide_opened_file>x</ide_opened_file>"),
        queued("human", "also this"),
        queued("peer", "from another agent"),
        summary,
        bare("[Request interrupted by user]"),
        bare("<command-name>/clear</command-name>"),
        bare("typed in an older version"),
    ]);
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let mut typed = messages(&store);
    typed.sort();
    assert_eq!(typed, ["<pasted_content id=\"1\">log</pasted_content> what is this?", "also this", "typed in an older version"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn follow_ups_through_the_mod_are_theirs() {
    let (dir, mut store) = setup("mod");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let framed = |text: &str| format!("The agentmind plugin sent a message:\n{text}\n\nThis is how Claude Code surfaces a prompt a plugin submits.");
    let row = |origin: Value, text: &str| json!({"type":"user","timestamp":at,"origin":origin,"message":{"content":text}});
    let queued = |origin: Value, text: &str| {
        json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":origin,"prompt":text}})
    };
    let ours = || json!({"kind":"plugin","name":"agentmind"});
    write(&path, &[
        row(json!({"kind":"plugin","name":"agentmind","asUser":true}), "a my own"),
        row(ours(), &framed("b of Ben\n\nin two parts")),
        queued(ours(), &framed("c of Ben, while it works")),
        row(json!({"kind":"plugin","name":"other"}), "d of another mod"),
    ]);
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let mut typed = messages(&store);
    typed.sort();
    assert_eq!(typed, ["a my own", "b of Ben\n\nin two parts", "c of Ben, while it works"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_teammates_task_is_named_by_its_own_words() {
    let (dir, mut store) = setup("teammate");
    let at = now(&store);
    let mut ingester = Ingester::new();
    let mut title = |agent: Agent, texts: &[&str]| {
        let (path, row): (_, &dyn Fn(&str) -> Value) = match agent {
            Agent::Codex => (dir.join(format!("rollout-2026-12-24T01-02-03-{A}.jsonl")), &|text| {
                json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"text":text}]}})
            }),
            Agent::Copilot => (dir.join(A).join("events.jsonl"), &|text| json!({"type":"user.message","timestamp":at,"data":{"content":text}})),
            Agent::Antigravity => (dir.join(A).join("x/logs/transcript.jsonl"), &|text| {
                json!({"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":at,"content":text})
            }),
            Agent::Kiro => (dir.join("sess_a").join("messages.jsonl"), &|text| json!({"timestamp":at,"payload":{"type":"user","content":text}})),
            _ => (dir.join(format!("{A}.jsonl")), &|text| user(&at, text)),
        };
        store.conn.execute_batch("DELETE FROM source; DELETE FROM node; DELETE FROM edge;").unwrap();
        write(&path, &texts.iter().map(|text| row(text)).collect::<Vec<_>>());
        ingester.file(&mut store, agent, &path).unwrap();
        assert_eq!(messages(&store), texts.iter().map(|text| clean(text)).collect::<Vec<_>>(), "who sent it stays in the conversation");
        column(&store, "SELECT label FROM node WHERE kind = 'session'").remove(0)
    };
    let from = |what: &str, words: &str| format!("{what} from Ana{SIGNED}{words}");
    let new = |what: &str, words: &str| format!("{NOT_TYPED}{what} from \"Ana (8ef6 0283 990a 053e){BELOW}{words}");
    for form in [&from as &dyn Fn(&str, &str) -> String, &new] {
        let (task, more) = (form("Task", "\nAdd a picture\nand a caption"), form("Follow-up", "Make it wider"));
        for agent in [Agent::Claude, Agent::Codex, Agent::Copilot, Agent::Antigravity, Agent::Kiro] {
            assert_eq!(title(agent, &[&task, &more]), "Add a picture");
            assert_eq!(title(agent, &[&more, "Check the page"]), "Check the page");
        }
        assert_eq!(title(Agent::Claude, &[&more]), "Untitled session");
    }
    assert_eq!(title(Agent::Claude, &[&from("Task", "password=zebrafish1 is wrong")]), "password=[secret removed: password] is wrong");
    // Typed by a person: only the beginning of the text counts, on one line, and with words after it.
    for typed in [from("My task", "x"), from("Task from a list\nTask", "x"), from("Task", "").trim().into(), "Task from Ana".into(), new("Task", "").trim().into(), new("My task", "x")] {
        assert_eq!(title(Agent::Claude, &[&typed]), clip(typed.lines().next().unwrap(), 80));
    }
    assert_eq!(title(Agent::Claude, &[&from("Task", &from("Task", "x"))]), from("Task", "").trim());
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn quiet_commits_are_found_and_those_of_others_are_not() {
    let (dir, mut store) = setup("commits");
    let repo = dir.join("repo");
    run_git(&repo, &["init", "-q"]);
    let path = dir.join(format!("{A}.jsonl"));
    write(&path, &[bash(&now(&store), "c1", &repo, "cargo test && git commit -qam \"Add the \\\"big\\\" coupon\"")]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Add the \"big\" coupon"]);
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Work of another agent"]);
    append(&path, format!("{}\n", result(&now(&store), "c1", "abc Work of another agent")).as_bytes());
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    let commits = |store: &Store| column(store, "SELECT label FROM node WHERE kind = 'commit'");
    assert_eq!(commits(&store).len(), 1, "{:?}", commits(&store));
    assert!(commits(&store)[0].ends_with(" Add the \"big\" coupon"));

    let elsewhere = bash(&now(&store), "c2", &dir, &format!("cd {}; git commit -qm 'Fix the login page'", repo.display()));
    append(&path, format!("{elsewhere}\n").as_bytes());
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Fix the login page"]);
    append(&path, format!("{}\n", result(&now(&store), "c2", "")).as_bytes());
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(commits(&store).len(), 2, "{:?}", commits(&store));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_in_quotes_can_have_a_space() {
    let named = |command| folders(command).collect::<Vec<_>>();
    assert_eq!(named(r#"cd "/work/my shop" && git -C 'my blog' commit; cd shop/ && cd "$HOME"/x"#), ["/work/my shop", "my blog", "shop/", "$HOME"]);
    assert_eq!(named(r#"{"cmd":"cd \"/work/my shop\" && git commit","workdir":"C:\\my work\\shop"}"#), ["/work/my shop", r"C:\\my work\\shop"]);
    assert_eq!(named(r#"echo "a cd" && cd /work/shop && git commit -m "Add it""#), ["/work/shop"]);
    assert_eq!(named(r#"workdir: 'shop', cd C:\work\shop; cd "/work"#), ["shop", r"C:\work\shop", "/work"]);

    let (dir, mut store) = setup("space");
    let (shop, path) = (dir.join("my shop"), dir.join(format!("{A}.jsonl")));
    run_git(&shop, &["init", "-q"]);
    let at = now(&store);
    write(&path, &[bash(&at, "c1", &dir, "cd \"my shop\" && git commit -qm 'Add the first coupon'"), result(&at, "c1", "")]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'").len(), 1);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_of_git_bash_is_the_one_that_windows_means() {
    let known = |path| from_git_bash(path).map(|path| tidy(&path));
    assert_eq!(known("/C/Users/me/shop"), Some("c:/Users/me/shop".into()));
    assert_eq!(["/cart/shop", "c/shop", "/", "/é/shop", "../c/shop"].map(known), [None, None, None, None, None]);
    let joined = if cfg!(windows) { "c:/work/shop" } else { "/c/work/shop" };
    assert_eq!(join("c:/work", "/c/work/shop"), joined);
}

#[test]
fn a_folder_can_become_a_repository_and_get_a_remote_while_it_is_read() {
    let (dir, mut store) = setup("becomes");
    let (shop, path) = (dir.join("shop"), dir.join(format!("{A}.jsonl")));
    std::fs::create_dir_all(&shop).unwrap();
    write(&path, &[bash(&now(&store), "c1", &shop, "git init -q && git commit -qm 'Add the first coupon'")]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    let labels = |store: &Store, kind: &str| column(store, &format!("SELECT label FROM node WHERE kind = '{kind}'"));
    let goes_on = |store: &mut Store, ingester: &mut Ingester| {
        append(&path, format!("{}\n", result(&now(store), "c1", "")).as_bytes());
        append(&path, format!("{}\n", json!({"type":"user","timestamp":now(store),"cwd":&shop,"message":{"content":"Go on"}})).as_bytes());
        ingester.file(store, Agent::Claude, &path).unwrap();
    };
    run_git(&shop, &["init", "-q"]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "commit").len(), 1);
    run_git(&shop, &["remote", "add", "origin", "https://github.com/me/shop.git"]);
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "project"), ["local/shop"], "git is not asked each time");
    ingester.projects.values_mut().for_each(|(_, asked)| *asked = asked.checked_sub(ASK_AGAIN).unwrap());
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "project"), ["github.com/me/shop"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_commit_is_not_lost_when_git_does_not_answer() {
    let (dir, mut store) = setup("stuck");
    let (at, repo, path) = (now(&store), dir.join("shop"), dir.join(format!("{A}.jsonl")));
    run_git(&repo, &["init", "-q"]);
    write(&path, &[bash(&at, "c1", &repo, "git commit -m x"), result(&at, "c1", "[main 1a2b3c4] Add coupons")]);
    let mut ingester = Ingester::new();
    ingester.stuck.insert(tidy(&repo.to_string_lossy()), Instant::now());
    assert!(ingester.file(&mut store, Agent::Claude, &path).is_err());
    assert!(!store.recent("", 24).unwrap().contains("1a2b3c4"));
    ingester.stuck.clear();
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap(), "it is read again");
    assert!(store.recent("", 24).unwrap().contains("1a2b3c4 Add coupons"));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_program_that_does_not_answer_is_stopped() {
    let begun = Instant::now();
    let cut = output(Command::new("sleep").arg("20"), Duration::from_millis(100)).unwrap_err();
    assert!(cut.kind() == io::ErrorKind::TimedOut && begun.elapsed() < Duration::from_secs(5));
    assert_eq!(output(Command::new("echo").arg("hi"), Duration::from_secs(5)).unwrap().stdout, b"hi\n");
}

#[test]
fn subagents_add_edits_to_the_session_that_started_them() {
    let (dir, mut store) = setup("subagents");
    let at = now(&store);
    let main = dir.join(format!("projects/p/{A}.jsonl"));
    let sub = dir.join(format!("projects/p/{A}/subagents/workflows/w/agent-1.jsonl"));
    write(&main, &[user(&at, "Build it")]);
    write(&sub, &[user(&at, "Write the cart"), assistant(&at, json!({"type":"text","text":"Done"})), edit(&at, "/none/shop/cart.rs")]);
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        assert_eq!(found.iter().map(|f| &f.1).collect::<Vec<_>>(), [&main, &sub]);
        for (agent, path) in found {
            ingester.file(store, agent, &path).unwrap();
        }
    };
    let edited = "SELECT s.label || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst JOIN node s ON s.id = e.src WHERE rel = 'edited' AND s.kind = 'session'";
    scan(&mut store);
    assert_eq!(messages(&store), ["Build it"]);
    assert_eq!(column(&store, edited), ["Build it cart.rs"]);
    write(&main, &[user(&at, "Build it well")]);
    scan(&mut store);
    assert_eq!(column(&store, edited), ["Build it well cart.rs"], "a rewritten session keeps its subagents' edits");
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

/// Every sub-agent: its task, its state and what it was started as, when it started, and which one started it.
fn agents(store: &Store) -> Vec<String> {
    column(
        store,
        "SELECT n.label || '|' || replace(n.body, char(10), '|') || '|' || substr(e.at, 12, 5) || '|' || coalesce((SELECT p.label FROM edge s
           JOIN node p ON p.id = s.dst WHERE s.src = n.id AND s.rel = 'started_by'), '')
         FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'part_of' WHERE n.kind = 'subagent' ORDER BY n.label",
    )
}

fn said_by_agents(store: &Store) -> Vec<String> {
    column(store, "SELECT n.label || ': ' || n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.kind = 'submessage' ORDER BY n.rowid")
}

#[test]
fn subagents_are_kept_with_their_task_state_and_words() {
    let (dir, mut store) = setup("agents");
    let folder = dir.join(format!("projects/p/{A}/subagents"));
    let at = |minute: u8| format!("2026-01-01T10:{minute:02}:00.000Z");
    let (lead, helper) = (folder.join("agent-a11.jsonl"), folder.join("agent-acompact-0123456789abcdef.jsonl"));
    let about = |path: &Path, about: Value| std::fs::write(path.with_extension("meta.json"), about.to_string()).unwrap();
    write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at(0), "Build it")]);
    let mut prompt = user(&at(1), "<task>Look at the cart</task>");
    prompt["origin"] = json!({"kind": "coordinator"});
    write(&lead, &[prompt, edit(&at(2), "/none/shop/cart.rs")]);
    about(&lead, json!({"description": "Find\nthe cart, token=quokka77", "agentType": "Explore", "spawnDepth": 1}));
    // Started by the other one, in a workflow that wants an answer in a fixed form.
    let below = folder.join("workflows/w/agent-aname-b22.jsonl");
    let form = json!({"type":"tool_use","id":"s","name":"StructuredOutput","input":{}});
    write(&below, &[user(&at(3), "Check it"), assistant(&at(4), form), result(&at(5), "s", "Structured output provided successfully")]);
    about(&below, json!({"description": "Check", "parentAgentId": "a11", "stoppedByUser": "maybe"}));
    write(&below.with_file_name("journal.jsonl"), &[user(&at(6), "not an agent")]);
    // Nobody started this one, and the last one is from before Claude Code wrote anything beside it.
    write(&helper, &[user(&at(6), "Shorten the session"), edit(&at(6), "/none/shop/notes.md")]);
    write(&folder.join("agent-0a1b2c3d.jsonl"), &[user(&at(7), "Old\nprompt"), assistant(&at(8), json!({"type":"text","text":"Maybe done"}))]);

    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        found.into_iter().filter(|(agent, path)| ingester.file(store, *agent, path).unwrap()).count()
    };
    assert_eq!(scan(&mut store), 6);
    assert_eq!(scan(&mut store), 0, "nothing new");
    let task = "Find the cart, token=[secret removed: token]";
    assert_eq!(agents(&store), [&format!("Check|ended||10:03|{task}"), &format!("{task}|1|Explore|10:01|"), "Old|0||10:07|"]);
    assert_eq!(said_by_agents(&store), ["user: Old\nprompt", "assistant: Maybe done", "user: <task>Look at the cart</task>", "user: Check it"]);
    let edits = |store: &Store| column(store, "SELECT src || ' ' || dst FROM edge WHERE rel = 'edited' ORDER BY 1").into_iter().map(|e| e.replace(A, "S").split(':').take(2).collect::<Vec<_>>().join(":")).collect::<Vec<_>>();
    assert_eq!(edits(&store).iter().filter(|e| e.starts_with("session:S ")).count(), 2, "both count for the session");
    assert_eq!(edits(&store).iter().filter(|e| e.starts_with("subagent:S/agent-a11 ")).count(), 1);

    // Nothing about sessions changes.
    assert_eq!((messages(&store).len(), column(&store, "SELECT id FROM node WHERE kind = 'session'").len()), (1, 1));
    assert!(["cart", "Explore"].iter().all(|word| !store.search(word, "").unwrap().contains("Look at")));
    let recent = store.recent("", 1_000_000).unwrap();
    assert!(recent.matches("## ").count() == 1 && !recent.contains("Maybe done"), "{recent}");

    // It goes on, and ends without another row. Only the file beside it says so.
    append(&lead, format!("{}\n", result(&at(9), "e", "ok")).as_bytes());
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], format!("{task}|0|Explore|10:01|"));
    about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "finished": true}));
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], "Find the cart|ended|Explore|10:01|");
    // Then its lead asks for more.
    about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "revivedAt": 1}));
    append(&lead, format!("{}\n", user(&at(20), "And the tests")).as_bytes());
    assert_eq!(scan(&mut store), 1);
    assert_eq!(agents(&store)[1], "Find the cart|0|Explore|10:01|");

    // A transcript written anew replaces what this agent said and edited, but not what the session edited.
    write(&lead, &[user(&at(1), "Look again")]);
    scan(&mut store);
    assert!(said_by_agents(&store).contains(&"user: Look again".into()) && !said_by_agents(&store).iter().any(|s| s.contains("tests")));
    assert_eq!(edits(&store).len(), 2, "{:?}", edits(&store));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_subagent_ended_or_waits_for_its_tools() {
    let tool = |id: &str| json!({"type":"tool_use","id":id,"name":"Bash","input":{}});
    let done = |id: &str| result("", id, "ok");
    let mut last = assistant("", json!({"type":"text","text":"All done"}));
    last["message"]["stop_reason"] = json!("end_turn");
    let stopped = json!({"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}});
    let mut running = Some(0);
    let mut states = Vec::new();
    for row in [user("", "Go"), assistant("", tool("a")), assistant("", tool("b")), done("a"), json!({"type":"progress"}), done("b"), last, user("", "More"), assistant("", tool("c")), stopped] {
        running = claude_running(&row, running);
        states.push(running);
    }
    assert_eq!(states, [Some(0), Some(1), Some(2), Some(1), Some(1), Some(0), None, Some(0), Some(1), None]);
}

#[test]
fn a_graph_from_before_subagents_reads_only_them_again() {
    let (dir, mut store) = setup("before-agents");
    let at = now(&store);
    let sub = dir.join(format!("projects/p/{A}/subagents/agent-a11.jsonl"));
    write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at, "Build it")]);
    write(&sub, &[user(&at, "Find the cart"), edit(&at, "/none/shop/cart.rs")]);
    let mut ingester = Ingester::new();
    let mut scan = |store: &mut Store| {
        let found = transcripts(&[(Agent::Claude, &dir)]);
        found.into_iter().map(|(agent, path)| ingester.file(store, agent, &path).unwrap()).collect::<Vec<_>>()
    };
    scan(&mut store);
    // As that version left it.
    store
        .conn
        .execute_batch(
            "DELETE FROM edge WHERE src GLOB 'sub*'; DELETE FROM node WHERE kind GLOB 'sub*'; UPDATE source SET size = size - 1 WHERE path LIKE '%agent-a11%';
             DELETE FROM meta WHERE key = 'knows_subagents'; INSERT INTO computer(id, cursor) VALUES ('ben', 7);
             DROP TRIGGER search_ai; DROP TRIGGER search_ad; DROP TRIGGER search_au; DROP TRIGGER change_agents_node_ai;
             CREATE TRIGGER node_ai AFTER INSERT ON node BEGIN INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body); END;",
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert_eq!(store.cursor("ben").unwrap(), 0, "teammates are asked for theirs");
    assert_eq!(scan(&mut store), [false, true]);
    assert_eq!(scan(&mut store), [false, false], "only once");
    assert_eq!(agents(&store).len(), 1);
    assert_eq!(said_by_agents(&store), ["user: Find the cart"]);
    let hits = |word: &str| -> i64 { store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get(0)).unwrap() };
    assert_eq!((hits("build"), hits("find")), (2, 0), "a title and a message, and nothing of the sub-agent");
    assert!(column(&store, "SELECT id FROM change").iter().any(|id| id.starts_with("subagent:")), "teammates get it");
    store.conn.execute("UPDATE meta SET value = '0' WHERE key = 'secret_rules'", []).unwrap();
    drop(store);
    let store = Store::open(&dir.join("t.db")).unwrap();
    let found: i64 = store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH 'find OR build'", [], |r| r.get(0)).unwrap();
    assert_eq!(found, 2, "also after the index was made again");
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_rewritten_transcript_replaces_what_it_said() {
    let (dir, mut store) = setup("rewritten");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let mut ingester = Ingester::new();
    for texts in [&["one", "two"][..], &["one", "six"], &["zero", "one and more", "three"], &["zero"], &["zero", "appended"]] {
        write(&path, &texts.iter().map(|t| user(&at, t)).collect::<Vec<_>>());
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        let (mut found, mut want) = (messages(&store), texts.to_vec());
        found.sort();
        want.sort();
        assert_eq!(found, want);
    }
    assert!(store.search("three", "").unwrap().contains("Nothing found"));

    append(&path, b"{\"type\":\"user\",\"timestamp\":\"2026-01-01\",\"message\":{\"content\":\"caf\xff\"}}\n");
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    assert!(messages(&store).contains(&"caf\u{fffd}".to_string()), "a broken character must not lose the row");
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_edit_keeps_its_own_time() {
    let (dir, mut store) = setup("times");
    let at = now(&store);
    let (old, new) = (dir.join(format!("{A}.jsonl")), dir.join("33333333-3333-3333-3333-333333333333.jsonl"));
    write(&old, &[edit("2026-01-01T00:00:00.000Z", "/none/shop/cart.rs"), user(&at, "Still here")]);
    write(&new, &[edit(&at, "/none/shop/cart.rs")]);
    for path in [&old, &new] {
        Ingester::new().file(&mut store, Agent::Claude, path).unwrap();
    }
    assert_eq!(store.recent("", 24).unwrap().matches("cart.rs").count(), 1);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sessions_move_with_the_name_of_their_project_and_with_nothing_else() {
    let (dir, mut store) = setup("renamed");
    let (shop, other) = (dir.join("shop"), dir.join("other"));
    std::fs::create_dir_all(shop.join("api")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let said = |cwd: &Path, text: &str| json!({"type":"user","timestamp":now(&store),"cwd":cwd,"message":{"content":text}});
    let file = |name: &str, n: u8| dir.join(name).join(format!("{n}{}.jsonl", &A[1..]));
    // The third worked in two folders, and has a transcript for each.
    write(&file("shop", 1), &[said(&shop, "one")]);
    write(&file("shop", 2), &[said(&shop.join("api"), "two")]);
    write(&file("shop", 3), &[said(&shop, "three")]);
    write(&file("other", 3), &[said(&other, "three")]);
    let more = said(&shop, "more");
    let read = |store: &mut Store, ingester: &mut Ingester, path: &Path| ingester.file(store, Agent::Claude, path).unwrap();
    for path in [file("shop", 1), file("shop", 2), file("shop", 3), file("other", 3)] {
        read(&mut store, &mut Ingester::new(), &path);
    }
    append(&file("shop", 3), format!("{more}\n").as_bytes());
    read(&mut store, &mut Ingester::new(), &file("shop", 3));
    let filed = |store: &Store| column(store, "SELECT substr(e.src, 9, 1) || ' ' || p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' ORDER BY 1");
    assert_eq!(filed(&store), ["1 local/shop", "2 local/api", "3 local/other", "3 local/shop"]);
    // What an older AgentMind left behind: the first stands under both names.
    let origin = |folder: &Path, url: &str| run_git(folder, &["remote", "add", "origin", url]);
    run_git(&shop, &["init", "-q"]);
    origin(&shop, "https://github.com/me/shop.git");
    let at = now(&store);
    let tx = store.conn.transaction().unwrap();
    put_node(&tx, "project:github.com/me/shop", "project", "github.com/me/shop", "", &at).unwrap();
    put_edge(&tx, &format!("session:1{}", &A[1..]), "in", "project:github.com/me/shop", &at).unwrap();
    tx.commit().unwrap();
    let before = store.changes(0).unwrap().cursor;

    // Stopped in the middle, nothing has changed.
    let tx = store.conn.transaction().unwrap();
    Ingester::new().project(&tx, &shop.to_string_lossy()).unwrap();
    drop(tx);
    assert_eq!(filed(&store).len(), 5);
    Ingester::new().move_quiet(&mut store).unwrap();
    assert_eq!(filed(&store), ["1 github.com/me/shop", "2 github.com/me/shop", "3 github.com/me/shop", "3 local/other"]);
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'project' ORDER BY label"), ["github.com/me/shop", "local/other"]);
    // A teammate hears of it as of any other change.
    let sent = store.changes(before).unwrap().rows;
    assert_eq!(sent.iter().filter(|(id, _, links)| id.starts_with("session:") && links.iter().any(|[rel, to, _]| rel == "in" && to == "project:github.com/me/shop")).count(), 3);
    assert!(sent.iter().any(|(id, text, _)| id.starts_with("project:local/") && text.is_none()));

    // Another name later. A second checkout keeps the old one, and so does the session that worked in both.
    run_git(&other, &["init", "-q"]);
    origin(&other, "https://github.com/me/shop.git");
    Ingester::new().move_quiet(&mut store).unwrap();
    run_git(&shop, &["remote", "set-url", "origin", "https://github.com/we/shop.git"]);
    append(&file("shop", 1), format!("{more}\n").as_bytes());
    read(&mut store, &mut Ingester::new(), &file("shop", 1));
    assert_eq!(filed(&store), ["1 github.com/we/shop", "2 github.com/we/shop", "3 github.com/me/shop"]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn files_have_one_id_on_every_system() {
    assert_eq!(tidy("C:\\Me\\.\\app\\"), "c:/Me/app");
    assert_eq!(join("c:/Me/app", "src\\cart.rs"), "c:/Me/app/src/cart.rs");
    assert_eq!(join("/n/app", "../app-two/./a//b.rs"), "/n/app-two/a/b.rs");

    let (dir, mut store) = setup("ids");
    for folder in ["one/app", "two/app", "two/app-two"] {
        run_git(&dir.join(folder), &["init", "-q"]);
    }
    run_git(&dir.join("one/app"), &["remote", "add", "origin", "git@github.com:me/app.git"]);
    let mut ingester = Ingester::new();
    let tx = store.conn.transaction().unwrap();
    let mut id = |cwd: &str, file: &str| {
        let src = Source { cwd: dir.join(cwd).to_string_lossy().into(), ..Source::default() };
        let mut pass = Pass { session: "s".into(), ..Pass::new(src, None) };
        ingester.edited(&tx, &mut pass, &dir.join(file).to_string_lossy(), "").unwrap();
        tx.query_row("SELECT id FROM node ORDER BY rowid DESC LIMIT 1", [], |r| r.get::<_, String>(0)).unwrap()
    };
    assert_eq!(id("one/app/src", "one/app/src/a.rs"), "file:github.com/me/app:src/a.rs");
    assert_eq!(id("one/app", "one/app/.claude/worktrees/w/src/b.rs"), "file:github.com/me/app:src/b.rs");
    let (local, other) = (id("two/app", "two/app/c.rs"), id("two/app", "two/app-two/d.rs"));
    assert!(local.starts_with("file:local/") && local.ends_with(":c.rs") && other.ends_with(":d.rs"), "{local} {other}");
    assert_ne!(local.split(':').nth(1), other.split(':').nth(1));
    assert_eq!(ingester.project(&tx, "").unwrap().label, "local/unknown", "an empty folder is not our own repository");
    drop(tx);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_that_moved_goes_on_from_its_new_folder() {
    let (dir, mut store) = setup("relocated");
    let at = now(&store);
    let said = |folder: &str| {
        let mut row = user(&at, "Go on");
        row["cwd"] = json!(folder);
        row
    };
    let moved = |folder: &str| json!({"type":"relocated","relocatedCwd":folder,"sessionId":A});
    let (first, second) = (dir.join(format!("-none-scratch/{A}.jsonl")), dir.join(format!("-none-shop/{A}.jsonl")));
    let places = |store: &Store| column(store, "SELECT cwd FROM source");
    let projects = |store: &Store| column(store, "SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' UNION SELECT label FROM node WHERE kind = 'project'");
    write(&first, &[said("/none/scratch")]);
    Ingester::new().file(&mut store, Agent::Claude, &first).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/scratch".into()], vec!["local/scratch".into()]));
    // Claude Code moves the transcript along. The rows from before keep their folder.
    std::fs::remove_file(&first).unwrap();
    let rows = [said("/none/scratch"), moved("/none/other"), moved("/none/shop"), said("/none/shop/src")];
    write(&second, &rows);
    Ingester::new().file(&mut store, Agent::Claude, &second).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/shop".into()], vec!["local/shop".into()]));

    // A graph from before this still has the first folder.
    let old = format!(
        "UPDATE source SET cwd = '/none/scratch'; DELETE FROM meta WHERE key = 'relocated';
         INSERT INTO source(path, offset, session, cwd, title, custom_title, size) VALUES ('/p/-none-shop/{A}/subagents/agent-a1.jsonl', 0, 'agent-a1', '/none/shop', '', 0, 5), ('/p/-none-shop/other.jsonl', 0, 'other', '/none/shop', '', 0, 5);"
    );
    store.conn.execute_batch(&old).unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert_eq!(column(&store, "SELECT session FROM source WHERE size = -1"), [A], "only the one that moved is read again");
    store.conn.execute("DELETE FROM source WHERE size = 5", []).unwrap();
    Ingester::new().file(&mut store, Agent::Claude, &second).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/shop".into()], vec!["local/shop".into()]));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_in_a_worktree_belongs_to_the_repository() {
    let (dir, mut store) = setup("in worktrees");
    let dir = if cfg!(unix) { dir.canonicalize().unwrap() } else { dir };
    let (shop, own, inner) = (dir.join("shop"), dir.join("far/shop"), dir.join("shop/.claude/worktrees/cart"));
    run_git(&shop, &["init", "-q", "-b", "main"]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let at = now(&store);
    let said = |folder: &Path| {
        let mut row = user(&at, "Go on");
        row["cwd"] = json!(folder);
        row
    };
    let (moves, starts) = (dir.join(format!("{A}.jsonl")), dir.join("33333333-3333-3333-3333-333333333333.jsonl"));
    write(&moves, &[said(&shop)]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &moves).unwrap();
    run_git(&shop, &["worktree", "add", "-q", "-b", "cart", ".claude/worktrees/cart"]);
    run_git(&shop, &["worktree", "add", "-q", "-b", "own", "../far/shop"]);
    write(&moves, &[said(&shop), said(&inner.join("src"))]);
    write(&starts, &[said(&own)]);
    let places = |store: &Store| -> Vec<(String, String)> {
        let mut stmt = store.conn.prepare("SELECT cwd, worktree FROM source ORDER BY session").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let text = |path: &Path| tidy(&path.to_string_lossy());
    let count = |store: &Store, sql: &str| store.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    for path in [&moves, &starts] {
        ingester.file(&mut store, Agent::Claude, path).unwrap();
    }
    let found = places(&store);
    assert_eq!((tidy(&found[0].0), tidy(&found[0].1)), (text(&shop), text(&inner)), "it moved, and is resumed where it began");
    assert_eq!((tidy(&found[1].0), found[1].1.as_str()), (text(&own), ""));

    // A graph from before this looks at the end of the transcript once more.
    store.conn.execute("UPDATE source SET worktree = '', used = NULL", []).unwrap();
    ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &moves).unwrap();
    assert_eq!(tidy(&places(&store)[0].1), text(&inner));

    // Removed, and the session is read once more.
    run_git(&shop, &["worktree", "remove", "../far/shop"]);
    for mut ingester in [ingester, Ingester::new()] {
        write(&starts, &[said(&own), said(&own), said(&own)]);
        store.conn.execute("DELETE FROM source WHERE cwd LIKE '%far%'", []).unwrap();
        ingester.file(&mut store, Agent::Claude, &starts).unwrap();
        assert_eq!(count(&store, "SELECT count(DISTINCT dst) FROM edge WHERE rel = 'in'"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM node WHERE kind = 'project' AND label = 'local/shop'"), 1);
    }
    let main = |folder: &Path| main_of_removed(&store.conn, folder.to_str().unwrap()).unwrap().map(|main| Path::new(&main).canonicalize().unwrap());
    assert_eq!([main(&own.join("src")), main(&dir)], [Some(shop.canonicalize().unwrap()), None]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn remotes_match_across_computers() {
    let hosts = parse_ssh_hosts("Host work other\n  User git\n  HostName github.com\nHost *\n  Port 22\n");
    for url in [
        "git@github.com:Me/App.git",
        "https://user:p@ss@github.com/me/app/",
        "ssh://git@github.com:22/me/app.git",
        "ssh://git@ssh.github.com:443/me/app.git",
        "git@github.com-work:me/app.git",
        "work:me/app",
    ] {
        assert_eq!(normalize_remote(url, &hosts).as_deref(), Some("github.com/me/app"), "{url}");
    }
    for url in ["/srv/app.git", "../app", "file:///srv/app.git", "C:\\repos\\app"] {
        assert_eq!(normalize_remote(url, &hosts), None, "{url}");
    }
}
