use super::*;
use crate::ingest::{Agent, Ingester};
use crate::pictures;
use crate::store::Store;
use crate::{edits, steps, usage};
use serde_json::json;

const A: &str = "0a0a0a0a-0000-7000-8000-000000000001";
const B: &str = "0b0b0b0b-0000-7000-8000-000000000002";
const EDIT: &str = "0c0c0c0c-0000-7000-8000-000000000003";

fn row(at: u32, kind: &str, payload: Value) -> String {
    format!("{}\n", json!({ "timestamp": format!("2026-01-01T00:00:{at:02}Z"), "type": kind, "payload": payload }))
}

fn turn(at: u32, ask: &str, answer: &str) -> String {
    let said = |role: &str, text: &str| json!({ "type": "message", "role": role, "content": [{ "text": text }] });
    let ran = json!({ "type": "function_call", "call_id": format!("call-{at}"), "name": "shell", "arguments": r#"{"command":"ls"}"# });
    let rows = [
        ("event_msg", json!({ "type": "task_started", "turn_id": format!("turn-{at}") })),
        ("response_item", said("user", ask)),
        ("response_item", ran),
        ("response_item", said("assistant", answer)),
    ];
    rows.into_iter().enumerate().map(|(i, (kind, payload))| row(at + i as u32, kind, payload)).collect()
}

fn first(id: &str, base: Option<(&str, usize)>) -> String {
    let base = base.map(|(id, end)| json!({ "thread_id": id, "end_ordinal_exclusive": 1, "end_byte_offset": end }));
    row(0, "session_meta", json!({ "id": id, "cwd": "/none/shop", "history_base": base }))
}

#[test]
fn a_fork_has_what_was_said_before_it_and_an_edit_takes_messages_away() {
    let home = std::env::temp_dir().join(format!("agentmind-rollout-{}", std::process::id()));
    let folder = home.join("sessions/2026/01/01");
    std::fs::create_dir_all(&folder).unwrap();
    let file = |time: &str, id: &str| folder.join(format!("rollout-2026-01-01T{time}-{id}.jsonl"));
    let kept = first(A, None) + &turn(1, "One", "First.");
    let whole = file("00-00-00", A);
    std::fs::write(&whole, kept.clone() + &turn(10, "Two", "Second.")).unwrap();
    let (mut store, mut ingester) = (Store::open(Path::new(":memory:")).unwrap(), Ingester::new());
    let mut read = |store: &mut Store, path: &Path| ingester.file(store, Agent::Codex, path).unwrap();
    let said = |store: &Store, id: &str| -> Vec<String> {
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' ORDER BY e.at";
        store.conn.prepare(sql).unwrap().query_map([id], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert!(read(&mut store, &whole));

    let fork = file("00-01-00", B);
    std::fs::write(&fork, first(B, Some((A, kept.len()))) + &turn(20, "Other", "Third.")).unwrap();
    assert!(read(&mut store, &fork) && !read(&mut store, &fork));
    assert_eq!(said(&store, B), ["One", "First.", "Other", "Third."]);
    for answer in ["First.", "Third."] {
        let sql =
            "SELECT n.rowid FROM node n JOIN edge e ON e.src = n.id WHERE e.dst = 'session:' || ?1 AND n.body = ?2";
        let message: i64 = store.conn.query_row(sql, [B, answer], |r| r.get(0)).unwrap();
        assert_eq!(steps::stretch(&store.conn, message).unwrap().unwrap().steps().unwrap().unwrap().len(), 1);
        assert!(pictures::place(&store.conn, message).unwrap().unwrap().read().unwrap().is_empty());
    }
    std::fs::write(
        &fork,
        first(B, Some((A, kept.len()))) + &turn(20, "Other", "Third.") + &turn(30, "More", "Fourth."),
    )
    .unwrap();
    assert!(read(&mut store, &fork));
    assert_eq!(said(&store, B).len(), 6);

    // An edit in Codex itself: the same session, in a new file.
    let edited = file("00-02-00", &format!("{A}_{EDIT}"));
    std::fs::write(&edited, first(A, Some((A, kept.len()))) + &turn(40, "Two, better", "Fifth.")).unwrap();
    assert!(read(&mut store, &edited));
    assert_eq!(said(&store, A), ["One", "First.", "Two, better", "Fifth."]);
    assert!(!Ingester::new().file(&mut store, Agent::Codex, &whole).unwrap(), "the older file has nothing to say");
    assert_eq!(said(&store, B).len(), 6, "the fork stays as it is");
    let sessions: i64 =
        store.conn.query_row("SELECT count(*) FROM node WHERE kind = 'session'", [], |r| r.get(0)).unwrap();
    assert_eq!(sessions, 2);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_thread_that_another_one_began_belongs_to_it_and_its_fork_does_not() {
    let home = std::env::temp_dir().join(format!("agentmind-begun-{}", std::process::id()));
    let folder = home.join("sessions/2026/01/01");
    std::fs::create_dir_all(&folder).unwrap();
    let (mut store, mut ingester) = (Store::open(Path::new(":memory:")).unwrap(), Ingester::new());
    let mut read = |store: &mut Store, id: &str, text: &str| {
        let path = folder.join(format!("rollout-2026-01-01T00-00-00-{id}.jsonl"));
        std::fs::write(&path, text).unwrap();
        assert!(ingester.file(store, Agent::Codex, &path).unwrap());
    };
    let told = |at: u32, name: &str, by: &str| {
        let text = format!(
            "<codex_delegation>\n  <source_thread_id>{by}</source_thread_id>\n  <input>Fix it</input>\n</codex_delegation>"
        );
        let output = json!({ "type": "function_call_output", "name": name, "namespace": "codex_tui", "output": text });
        row(at, "response_item", output)
    };
    // A message from another thread began nothing.
    read(&mut store, A, &(first(A, None) + &turn(1, "One", "First.") + &told(8, "send_message_to_thread", EDIT)));
    assert!(store.app_starters(false).unwrap().is_empty());
    let begun = first(B, None) + &told(10, "create_thread", A) + &turn(11, "More", "Second.");
    read(&mut store, B, &begun);
    let is = [(format!("session:{B}"), format!("session:{A}"))];
    assert_eq!(store.app_starters(false).unwrap(), is.clone().into());
    read(&mut store, EDIT, &(first(EDIT, Some((B, begun.len()))) + &turn(20, "Other", "Third.")));
    assert_eq!(store.app_starters(false).unwrap(), is.into());
    std::fs::remove_dir_all(home).unwrap();
}

fn sub(id: &str, by: &str, about: Value, more: Value) -> String {
    let mut spawn = json!({ "parent_thread_id": by, "depth": 1 });
    spawn.as_object_mut().unwrap().extend(about.as_object().unwrap().clone());
    let mut p = json!({ "id": id, "cwd": "/none/shop", "source": { "subagent": { "thread_spawn": spawn } } });
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    row(0, "session_meta", p)
}

fn rows(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

fn agents(store: &Store) -> Vec<String> {
    rows(
        store,
        "SELECT n.id || '|' || n.label || '|' || replace(n.body, char(10), '|') || '|' || coalesce((SELECT dst FROM edge WHERE src = n.id AND rel = 'started_by'), '') FROM node n WHERE kind = 'subagent' ORDER BY id",
    )
}

const LEAD: &str = "0a0a0a0a-0000-7000-8000-00000000000a";
const PLAIN: &str = "0b0b0b0b-0000-7000-8000-00000000000b";
const FORKED: &str = "0c0c0c0c-0000-7000-8000-00000000000c";
const BELOW: &str = "0d0d0d0d-0000-7000-8000-00000000000d";
const REVIEW: &str = "0e0e0e0e-0000-7000-8000-00000000000e";

fn family(folder: &Path) -> Vec<PathBuf> {
    std::fs::create_dir_all(folder).unwrap();
    let used = |at: u32, thread: &str, n: u32| {
        let usage = json!({ "input_tokens": n, "output_tokens": 1, "total_tokens": n + 1 });
        let record = row(
            at,
            "token_usage_record",
            json!({ "thread_id": thread, "response_id": format!("r{n}"), "model": "gpt-6", "usage": usage }),
        );
        record
            + &row(
                at,
                "event_msg",
                json!({ "type": "token_count", "info": { "last_token_usage": usage, "total_token_usage": usage, "model_context_window": 1000 } }),
            )
    };
    let begins = |at: u32, id: &str| {
        row(
            at,
            "event_msg",
            json!({ "type": "task_started", "turn_id": format!("{}-0000-7000-9000-000000000000", &id[..8]) }),
        )
    };
    let done = |at: u32| row(at, "event_msg", json!({ "type": "task_complete" }));
    let patch = |at: u32, file: &str| {
        row(
            at,
            "response_item",
            json!({ "type": "custom_tool_call", "call_id": "p", "input": format!("*** Begin Patch\n*** Add File: /none/shop/{file}\n+one\n*** End Patch") }),
        )
    };
    let said = |at: u32, role: &str, text: &str| {
        row(at, "response_item", json!({ "type": "message", "role": role, "content": [{ "text": text }] }))
    };
    let lead = first(LEAD, None) + &begins(1, LEAD) + &said(1, "user", "Build it") + &used(2, LEAD, 10);
    let files = [
        (LEAD, lead.clone()),
        (
            PLAIN,
            sub(PLAIN, LEAD, json!({ "agent_nickname": "Rawls", "agent_role": "explorer" }), json!({}))
                + &begins(3, PLAIN)
                + &said(3, "user", "Look at the cart")
                + &patch(4, "cart.rs")
                + &used(4, PLAIN, 20),
        ),
        (
            FORKED,
            sub(
                FORKED,
                LEAD,
                json!({ "agent_path": "/root/count_pears" }),
                json!({ "session_id": LEAD, "forked_from_id": LEAD }),
            ) + &lead
                + &begins(5, FORKED)
                + &said(6, "assistant", "Three pears")
                + &used(6, FORKED, 30)
                + &done(7),
        ),
        (
            BELOW,
            sub(BELOW, PLAIN, json!({ "depth": 2 }), json!({})) + &begins(8, BELOW) + &said(8, "user", "And below"),
        ),
        (
            REVIEW,
            row(
                0,
                "session_meta",
                json!({ "id": REVIEW, "cwd": "/none/shop", "parent_thread_id": LEAD, "source": { "subagent": "review" } }),
            ) + &said(9, "user", "Review it")
                + &patch(9, "notes.md")
                + &used(9, REVIEW, 40),
        ),
    ];
    files
        .iter()
        .enumerate()
        .map(|(n, (id, text))| {
            let path = folder.join(format!("rollout-2026-01-01T00-0{n}-00-{id}.jsonl"));
            std::fs::write(&path, text).unwrap();
            path
        })
        .collect()
}

#[test]
fn a_sub_agent_belongs_to_the_session_that_started_it() {
    let home = std::env::temp_dir().join(format!("agentmind-codex-agents-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let files = family(&home.join("sessions/2026/01/01"));
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    // How many had something new, for a program that has just started.
    let read = |store: &mut Store| {
        files.iter().filter(|path| Ingester::new().file(store, Agent::Codex, path).unwrap()).count()
    };
    let all = |store: &Store| {
        assert_eq!(
            rows(store, "SELECT id || ' ' || label FROM node WHERE kind = 'session'"),
            [format!("session:{LEAD} Build it")]
        );
        assert_eq!(
            agents(store),
            [
                format!("subagent:{LEAD}/{PLAIN}|Look at the cart|1|Rawls [explorer]|"),
                format!("subagent:{LEAD}/{FORKED}|count pears|ended||"),
                format!("subagent:{LEAD}/{BELOW}|And below|0||subagent:{LEAD}/{PLAIN}"),
            ]
        );
        let said = rows(store, "SELECT body FROM node WHERE kind IN ('message', 'submessage') ORDER BY body");
        assert_eq!(
            said,
            ["And below", "Build it", "Look at the cart", "Three pears"],
            "no copy, and nothing of the review"
        );
        let edited = rows(store, "SELECT dst FROM edge WHERE rel = 'edited' AND src LIKE 'session:%' ORDER BY dst");
        assert!(edited.len() == 2 && edited[0].ends_with("cart.rs") && edited[1].ends_with("notes.md"), "{edited:?}");
        let used = usage::of(&store.conn, &format!("session:{LEAD}")).unwrap().unwrap();
        assert_eq!(
            (used.total.total(), used.window.unwrap().used),
            (104, 11),
            "each answer once, and the window of the session alone"
        );
        assert_eq!(rows(store, "SELECT DISTINCT session FROM usage"), [format!("session:{LEAD}")]);
    };
    assert_eq!((read(&mut store), read(&mut store)), (5, 0));
    all(&store);
    let answer: i64 =
        store.conn.query_row("SELECT rowid FROM node WHERE body = 'Three pears'", [], |r| r.get(0)).unwrap();
    assert!(steps::stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap().is_empty());
    assert_eq!(edits::wrote(&store.conn, &[format!("session:{LEAD}")]).unwrap().read(str::to_string).unwrap().len(), 1);

    // As an older AgentMind left them: each a session of its own.
    let before = |store: &Store| {
        for id in [PLAIN, FORKED, BELOW, REVIEW] {
            store.conn.execute_batch(&format!(
                "UPDATE source SET size = size - 1 WHERE session = '{id}'; DELETE FROM edge WHERE src LIKE 'sub%/{id}%' OR dst LIKE 'sub%/{id}%'; DELETE FROM node WHERE id LIKE 'sub%/{id}%';
                 INSERT INTO node(id, kind, label, body, at) VALUES ('session:{id}', 'session', 'Build it', '', '2026-01-01'), ('message:{id}:1.0', 'message', 'user', 'Build it', '2026-01-01');
                 INSERT INTO edge(src, rel, dst, at) VALUES ('message:{id}:1.0', 'said_in', 'session:{id}', '2026-01-01');"
            )).unwrap();
        }
    };
    before(&store);
    store.conn.execute("UPDATE usage SET session = 'session:' || ?1 WHERE key = 'record/codex/r20'", [PLAIN]).unwrap();
    assert_eq!((read(&mut store), read(&mut store)), (4, 0), "the session itself is not read again");
    all(&store);

    before(&store);
    let archive = home.join("archived_sessions");
    std::fs::create_dir_all(&archive).unwrap();
    std::fs::rename(&files[4], archive.join(files[4].file_name().unwrap())).unwrap();
    let tx = store.conn.transaction().unwrap();
    forget_archived(&tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(rows(&store, "SELECT id FROM node WHERE kind = 'session'").len(), 4, "the others are for the reader");
    std::fs::rename(archive.join(files[4].file_name().unwrap()), &files[4]).unwrap();
    assert_eq!((read(&mut store), read(&mut store)), (4, 0));
    all(&store);

    store.delete(&[LEAD.into()]).unwrap();
    assert_eq!(rows(&store, "SELECT id FROM node"), Vec::<String>::new());
    assert_eq!((read(&mut store), read(&mut store)), (0, 0), "and they do not come back");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_first_row_that_is_no_object_starts_no_sub_agent() {
    assert!(started(br#"["subagent"]"#).is_none());
}

#[test]
fn a_known_session_follows_its_file_into_the_archive_and_back() {
    let home = std::env::temp_dir().join(format!("agentmind-rollout-moves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let day = home.join("sessions/2026/01/02");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::create_dir_all(home.join("archived_sessions")).unwrap();
    let name = format!("rollout-2026-01-02T03-04-05-{A}.jsonl");
    let (here, aside) = (day.join(&name), home.join("archived_sessions").join(&name));
    std::fs::write(&here, first(A, None)).unwrap();
    let other = format!("rollout-2026-01-02T03-04-06-{B}.jsonl");
    std::fs::write(home.join("archived_sessions").join(&other), first(B, None)).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 77, ?2, '', '', 0)";
    store.conn.execute(sql, [here.to_str().unwrap(), A]).unwrap();
    let row = || -> (String, i64) {
        store
            .conn
            .query_row("SELECT path, offset FROM source WHERE session = ?1", [A], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    assert!(follow_moves(&store.conn).unwrap().is_empty(), "nothing moved");
    std::fs::rename(&here, &aside).unwrap();
    assert_eq!(follow_moves(&store.conn).unwrap(), std::slice::from_ref(&aside));
    assert_eq!(row(), (aside.to_string_lossy().into(), 77), "the place read up to is kept");
    std::fs::rename(&aside, &here).unwrap();
    assert_eq!(follow_moves(&store.conn).unwrap(), std::slice::from_ref(&here));
    assert_eq!(row(), (here.to_string_lossy().into(), 77));
    let rows: i64 = store.conn.query_row("SELECT count(*) FROM source", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1, "an archived session that nobody knows stays out");
    std::fs::remove_dir_all(&home).unwrap();
}
