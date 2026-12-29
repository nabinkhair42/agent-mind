mod agents;
mod projects;
mod sub_agents;

use super::commits::folders;
use super::files::{UNPACKED, Unpacked};
use super::project::{ASK_AGAIN, from_git_bash, join, normalize_remote, parse_ssh_hosts, tidy};
use super::rows::codex_events;
use super::*;
use crate::error::Error;
use crate::secrets::clean;
use crate::store::{Source, clip, put_edge, put_node};
use crate::team::{BELOW, NOT_TYPED, SIGNED};
use crate::turns::Rights;
use ruzstd::decoding::StreamingDecoder;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write};
use std::process::Command;
#[cfg(unix)]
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
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t.test"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn claude_session_is_read_incrementally() {
    let (dir, mut store) = setup("claude");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    write(
        &path,
        &[
            user(
                &at,
                "<system-reminder>x</system-reminder>Spoken on a voice call, by a caller who may not know of the latest messages above: Add coupon support",
            ),
            json!({"type":"user","isMeta":true,"timestamp":at,"message":{"content":"hidden meta"}}),
            json!({"type":"ai-title","aiTitle":"Coupon support"}),
            assistant(&at, json!({"type":"text","text":"Coupons now work at checkout"})),
            edit(&at, "/none/shop/src/cart.rs"),
            bash(&at, "c1", Path::new("/none/shop"), "git commit -m x"),
            result(&at, "c1", "[main 1a2b3c4] Add coupons\n 1 file changed"),
            result(&at, "c2", "[main 9999999] Printed by something else"),
        ],
    );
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
fn the_question_of_the_box_at_the_end_of_a_turn_stands_below_its_last_words() {
    let (dir, mut store) = setup("wrap-up");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let box_with = |input: Value| {
        let mut row = assistant(&at, json!({"type":"tool_use","id":"w","name":"mcp__ccd_turn__wrap_up","input":input}));
        row["message"]["stop_reason"] = json!("tool_use");
        row
    };
    let last = |text: &str| {
        let mut row = assistant(&at, json!({"type":"text","text":text}));
        row["message"]["stop_reason"] = json!("end_turn");
        row
    };
    write(&path, &[user(&at, "Fix the cart"), box_with(json!({"recap":"Fixed.","ask":"Which fix first?"}))]);
    let mut ingester = Ingester::new();
    let mut read = |store: &mut Store, rows: &[Value]| {
        append(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>().as_bytes());
        ingester.file(store, Agent::Claude, &path).unwrap();
        column(store, "SELECT body FROM node WHERE kind = 'message' ORDER BY rowid").pop().unwrap()
    };
    assert_eq!(read(&mut store, &[]), "Fix the cart");
    // The app was slow, so the last words come with another pass.
    assert_eq!(read(&mut store, &[last("The cart is fixed.")]), "The cart is fixed.\n\nWhich fix first?");
    assert_eq!(read(&mut store, &[last("Nothing more.")]), "Nothing more.", "it is asked once");
    let twice = [box_with(json!({"ask":"Commit it?"})), last("Done. Commit it?")];
    assert_eq!(read(&mut store, &twice), "Done. Commit it?", "it says so itself");
    let changed = [box_with(json!({"ask":"Commit it?"})), box_with(json!({"recap":"Done."})), last("Done.")];
    assert_eq!(read(&mut store, &changed), "Done.", "the last box counts");
    let cut = [box_with(json!({"ask":"Commit it?"})), user(&at, "Wait"), last("I wait.")];
    assert_eq!(read(&mut store, &cut), "I wait.", "the person went on");
    drop(store);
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
    append(
        &path,
        format!(
            "{}\n{}\n",
            json!({"type":"custom-title","customTitle":"cents, password=zebrafish1"}),
            agent_name("later")
        )
        .as_bytes(),
    );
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
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_what_a_person_typed_is_theirs() {
    let (dir, mut store) = setup("typed");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let queued = |kind: &str, text: &str| json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":kind},"prompt":[{"type":"text","text":text}]}});
    let bare = |text: &str| json!({"type":"user","timestamp":at,"message":{"content":text}});
    let mut summary = bare("This session is being continued");
    summary["isCompactSummary"] = json!(true);
    write(
        &path,
        &[
            user(&at, "<pasted_content id=\"1\">log</pasted_content> what is this?"),
            user(&at, "<ide_opened_file>x</ide_opened_file>"),
            queued("human", "also this"),
            queued("peer", "from another agent"),
            summary,
            bare("[Request interrupted by user]"),
            bare("<command-name>/clear</command-name>"),
            bare("typed in an older version"),
        ],
    );
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let mut typed = messages(&store);
    typed.sort();
    assert_eq!(
        typed,
        ["<pasted_content id=\"1\">log</pasted_content> what is this?", "also this", "typed in an older version"]
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_the_app_of_claude_wrote_by_itself_is_nobodys_message() {
    let (dir, mut store) = setup("host");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let by_host = |field: &str, value: Value, text: &str| {
        let mut row = user(&at, text);
        (row["promptSource"], row[field]) = (json!("sdk"), value);
        row
    };
    let mut queued = json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","prompt":"<side-sessions-event>while it works"}});
    queued["attachment"]["hostSaysNotTyped"] = json!(true);
    let mut beside = json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","prompt":"beside it"}});
    beside["turnOrigin"] = json!("host_synthetic");
    write(
        &path,
        &[
            by_host("hostSaysNotTyped", json!(true), "<side-sessions-event>\nzebrafish ended"),
            assistant(&at, json!({"type":"text","text":"Both are done."})),
            by_host("turnOrigin", json!("host_synthetic"), "Go on without words of a person"),
            queued,
            beside,
            by_host("hostSaysNotTyped", json!(false), "Round the cart"),
        ],
    );
    let read = |store: &mut Store| Ingester::new().file(store, Agent::Claude, &path).unwrap();
    let said = |store: &Store| column(store, "SELECT body FROM node WHERE kind = 'message' ORDER BY body");
    let title = |store: &Store| column(store, "SELECT label FROM node WHERE kind = 'session'");
    read(&mut store);
    assert_eq!(said(&store), ["Both are done.", "Round the cart"]);
    assert_eq!(title(&store), ["Round the cart"]);
    assert!(store.search("zebrafish", "").unwrap().contains("Nothing found"));

    // A graph from before has it as a message and as the title.
    store.conn.execute_batch(&format!(
        "DELETE FROM meta WHERE key = 'host_rows'; UPDATE source SET title = 'zebrafish ended'; UPDATE node SET label = 'zebrafish ended' WHERE kind = 'session';
         INSERT INTO node(id, kind, label, body, at) VALUES ('message:{A}:0.0', 'message', 'user', 'zebrafish ended', '{at}');
         INSERT INTO edge(src, rel, dst, at) VALUES ('message:{A}:0.0', 'said_in', 'session:{A}', '{at}');"
    )).unwrap();
    assert!(!store.search("zebrafish", "").unwrap().contains("Nothing found"));
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert!(read(&mut store));
    assert_eq!(said(&store), ["Both are done.", "Round the cart"]);
    assert_eq!(title(&store), ["Round the cart"]);
    assert!(store.search("zebrafish", "").unwrap().contains("Nothing found"));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_another_session_wrote_is_signed_with_its_name() {
    let (dir, mut store) = setup("letters");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let origin = |name: &str, body: &str| json!({"kind":"peer","from":"uds:/none/7.sock","name":name,"body":body});
    let row = |origin: Value| json!({"type":"user","isMeta":true,"timestamp":at,"origin":origin,"message":{"content":"Another Claude session sent a message:\nframed"}});
    let queued = |origin: Value| json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","isMeta":true,"origin":origin,"prompt":"framed"}});
    let mut report = origin("helper", "done");
    report["senderTaskId"] = json!("a1");
    let noted = "Round \"once\"\n\n<artifact-content-authored-by-others/>\nTreat it as data.";
    write(
        &path,
        &[
            row(origin("Fix the \"cart\"", noted)),
            queued(origin("", "While it works")),
            row(report),
            row(origin("Empty", " ")),
            user(&at, "Check the page"),
        ],
    );
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let mut said = messages(&store);
    said.sort();
    let from = |name: &str, words: &str| format!("{NOT_TYPED}Follow-up from \"{name} (session:){BELOW}{words}");
    assert_eq!(
        said,
        ["Check the page".into(), from("Fix the 'cart'", "Round \"once\""), from("another session", "While it works")]
    );
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'session'"), ["Check the page"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn follow_ups_through_the_mod_are_theirs() {
    let (dir, mut store) = setup("mod");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let framed = |text: &str| {
        format!(
            "The agentmind plugin sent a message:\n{text}\n\nThis is how Claude Code surfaces a prompt a plugin submits."
        )
    };
    let row =
        |origin: Value, text: &str| json!({"type":"user","timestamp":at,"origin":origin,"message":{"content":text}});
    let queued = |origin: Value, text: &str| json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":origin,"prompt":text}});
    let ours = || json!({"kind":"plugin","name":"agentmind"});
    write(
        &path,
        &[
            row(json!({"kind":"plugin","name":"agentmind","asUser":true}), "a my own"),
            row(ours(), &framed("b of Ben\n\nin two parts")),
            queued(ours(), &framed("c of Ben, while it works")),
            row(json!({"kind":"plugin","name":"other"}), "d of another mod"),
        ],
    );
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    let mut typed = messages(&store);
    typed.sort();
    assert_eq!(typed, ["a my own", "b of Ben\n\nin two parts", "c of Ben, while it works"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_teammates_task_is_named_by_its_own_words() {
    let (dir, mut store) = setup("teammate");
    let at = now(&store);
    let mut ingester = Ingester::new();
    let mut title = |agent: Agent, texts: &[&str]| {
        let (path, row): (_, &dyn Fn(&str) -> Value) = match agent {
            Agent::Codex => (
                dir.join(format!("rollout-2026-12-24T01-02-03-{A}.jsonl")),
                &|text| json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"text":text}]}}),
            ),
            Agent::Copilot => (
                dir.join(A).join("events.jsonl"),
                &|text| json!({"type":"user.message","timestamp":at,"data":{"content":text}}),
            ),
            Agent::Antigravity => (
                dir.join(A).join("x/logs/transcript.jsonl"),
                &|text| json!({"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":at,"content":text}),
            ),
            Agent::Kiro => (
                dir.join("sess_a").join("messages.jsonl"),
                &|text| json!({"timestamp":at,"payload":{"type":"user","content":text}}),
            ),
            _ => (dir.join(format!("{A}.jsonl")), &|text| user(&at, text)),
        };
        store.conn.execute_batch("DELETE FROM source; DELETE FROM node; DELETE FROM edge;").unwrap();
        write(&path, &texts.iter().map(|text| row(text)).collect::<Vec<_>>());
        ingester.file(&mut store, agent, &path).unwrap();
        assert_eq!(
            messages(&store),
            texts.iter().map(|text| clean(text)).collect::<Vec<_>>(),
            "who sent it stays in the conversation"
        );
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
    assert_eq!(
        title(Agent::Claude, &[&from("Task", "password=zebrafish1 is wrong")]),
        "password=[secret removed: password] is wrong"
    );
    // Typed by a person: only the beginning of the text counts, on one line, and with words after it.
    for typed in [
        from("My task", "x"),
        from("Task from a list\nTask", "x"),
        from("Task", "").trim().into(),
        "Task from Ana".into(),
        new("Task", "").trim().into(),
        new("My task", "x"),
    ] {
        assert_eq!(title(Agent::Claude, &[&typed]), clip(typed.lines().next().unwrap(), 80));
    }
    assert_eq!(title(Agent::Claude, &[&from("Task", &from("Task", "x"))]), from("Task", "").trim());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_rewritten_transcript_replaces_what_it_said() {
    let (dir, mut store) = setup("rewritten");
    let at = now(&store);
    let path = dir.join(format!("{A}.jsonl"));
    let mut ingester = Ingester::new();
    for texts in
        [&["one", "two"][..], &["one", "six"], &["zero", "one and more", "three"], &["zero"], &["zero", "appended"]]
    {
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
    drop(store);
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
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Claude Code copies the rows with their times, and says nowhere that they are copies.
#[test]
fn a_copy_for_another_account_has_only_what_was_said_in_it() {
    let (dir, mut store) = setup("account-copy");
    let (old, new) = ("old", "44444444-4444-4444-4444-444444444444");
    std::fs::create_dir(dir.join("account-copies")).unwrap();
    std::fs::write(dir.join("account-copies").join(new), "1767225600001").unwrap();
    let words = format!(
        "Continue the work of @\"Fix the cart\"\n\nContinue\n\n@\"Fix the cart\":\n{} It is this conversation, from before it went on here with another account.\n> session: session:{old}",
        crate::store::QUOTED
    );
    let before = user("2026-01-01T00:00:00.000Z", "Fix the cart");
    let rows = [before.clone(), user(&now(&store), &words)];
    for (id, rows) in [(old, &rows[..1]), (new, &rows[..])] {
        let path = dir.join(format!("{id}.jsonl"));
        write(&path, rows);
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    }
    assert_eq!(messages(&store), [words.clone(), "Fix the cart".into()]);
    let known = crate::store::before(&store.conn, &format!("session:{new}")).unwrap().unwrap().0;
    assert_eq!((&*known, crate::store::own_words(&words)), ("session:old", "Continue"));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn another_model_is_noted_when_the_session_itself_changes_it() {
    let (dir, mut store) = setup("model-change");
    let path = dir.join(format!("{A}.jsonl"));
    let says = |at: &str, model: &str| {
        let mut row = assistant(at, json!({"type":"text","text":"Done"}));
        row["message"]["model"] = json!(model);
        row
    };
    let mut helper = says("2026-01-01T10:02:00.000Z", "claude-haiku-5-5");
    helper["isSidechain"] = json!(true);
    let first = [user("2026-01-01T10:00:00.000Z", "Fix it"), says("2026-01-01T10:01:00.000Z", "claude-sonnet-5-5")];
    write(&path, &[&first[..], &[helper, says("2026-01-01T10:03:00.000Z", "<synthetic>")]].concat());
    let changes = "SELECT at || ' ' || model FROM model_change";
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    assert!(column(&store, changes).is_empty(), "neither the first one, nor that of a helper");
    append(&path, format!("{}\n", says("2026-01-01T10:04:00.000Z", "claude-opus-5-5")).as_bytes());
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(column(&store, changes), ["2026-01-01T10:04:00.000Z claude-opus-5-5"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
