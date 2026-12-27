use super::*;
use crate::Folders;
use agentmind::ingest::Ingester;
use agentmind::store::Store;
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentmind-live-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn only_what_is_new_is_read_and_a_row_waits_for_its_end() {
    let dir = folder("tail");
    let path = dir.join("a.jsonl");
    let add = |text: &str| {
        fs::OpenOptions::new().append(true).create(true).open(&path).unwrap().write_all(text.as_bytes()).unwrap()
    };
    let mut tail = Tail::new(path.clone(), false);
    assert_eq!(tail.rows(), (false, vec![]), "there is no file yet");
    // More than is read back, so the first look begins in the middle of a row.
    add(&format!("{}\n", json!({ "long": "x".repeat(BACK as usize) })));
    add("{\"n\":1}\n{\"n\":");
    assert_eq!(tail.rows(), (true, vec![json!({ "n": 1 })]));
    assert_eq!(tail.rows(), (false, vec![]));
    add("2}\nno row\n{\"n\":3}\n");
    assert_eq!(tail.rows(), (false, vec![json!({ "n": 2 }), json!({ "n": 3 })]));
    fs::write(&path, "{\"n\":4}\n").unwrap();
    assert_eq!(tail.rows(), (true, vec![json!({ "n": 4 })]), "it was written anew");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn of_a_document_of_cline_only_the_new_messages_come() {
    let dir = folder("cline");
    let path = dir.join("a.messages.json");
    let said = |words: &[&str]| {
        let all: Vec<_> = words.iter().map(|text| json!({ "role": "user", "content": text, "ts": 1000 })).collect();
        fs::write(&path, json!({ "messages": all, "system_prompt": "x" }).to_string()).unwrap();
    };
    let mut tail = Tail::new(path.clone(), false);
    let mut look = || {
        let (anew, rows) = tail.rows();
        (anew, rows.iter().map(|row| row["message"]["content"][0]["text"].as_str().unwrap().to_string()).collect())
    };
    let new = |anew, words: &[&str]| (anew, words.iter().map(|text| text.to_string()).collect::<Vec<_>>());
    said(&["one"]);
    assert_eq!(look(), new(true, &["one"]));
    fs::write(&path, "{\"messages\": [{\"role\"").unwrap();
    assert_eq!(look(), new(false, &[]), "it is caught half written");
    said(&["one", "two"]);
    assert_eq!(look(), new(false, &["two"]));
    said(&["1"]);
    assert_eq!(look(), new(true, &["1"]), "the person went back");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_turn_that_nobody_ends_does_not_run_for_ever() {
    let open = |busy, started_at| LiveSession {
        agent: "claude".into(),
        session: "a".into(),
        busy,
        started_at,
        needs_you: None,
        can_send: true,
        blocked: None,
        joins: false,
        paused: None,
        does: Default::default(),
    };
    let mut runs = Turn::default();
    runs.take(Did::Began, 1000);
    let mut rests = Turn::default();
    rests.take(Did::Over, 1000);
    for (busy, quiet, running, resting) in [
        (Some(Some(true)), 5, true, false),
        (Some(Some(true)), 5000, true, true),
        (Some(Some(false)), 5, true, false),
        (Some(Some(false)), 15, false, false),
        (Some(None), 300, true, false),
        (Some(None), 5000, false, false),
        (None, 5, true, false),
        (None, 15, false, false),
    ] {
        let session = busy.map(|busy| open(busy, None));
        let works = |turn| works(turn, Known::Listed, session.as_ref(), 1000 + quiet);
        assert_eq!((works(&runs), works(&rests)), (running, resting), "{busy:?} {quiet}");
    }
    let unlisted = |turn: &Turn, quiet: i64| works(turn, Known::Nowhere, None, 1000 + quiet);
    assert_eq!([60, 120].map(|quiet| unlisted(&runs, quiet)), [true, false], "it is an agent without a list");
    let mut waits = Turn::default();
    waits.take(Did::Uses { id: "a".into(), kind: Kind::Ran, about: "make".into() }, 1000);
    assert_eq!([120, 3599, 3600].map(|quiet| unlisted(&waits, quiet)), [true, true, false], "its tool takes long");
    waits.take(Did::Ends("a".into()), 1000);
    assert!(!unlisted(&waits, 120), "it is silent without a tool");
    let now = 1060;
    assert!(works(&runs, Known::BySession, Some(&open(Some(false), Some(500))), now));
    assert!(!works(&runs, Known::BySession, None, now), "its session was closed");
}

#[test]
fn an_open_page_shows_what_a_session_and_its_sub_agent_do() {
    let dir = folder("page");
    let folders = Folders { data: dir.join("data"), claude: dir.join("claude"), ..Folders::default() };
    let lead = "11111111-1111-1111-1111-111111111111";
    let session = folders.claude.join("projects").join("shop").join(format!("{lead}.jsonl"));
    let helper = session.with_extension("").join("subagents").join("agent-abc123.jsonl");
    fs::create_dir_all(helper.parent().unwrap()).unwrap();
    fs::create_dir_all(&folders.data).unwrap();
    let stamp = |ago: i64| {
        let at: String = Connection::open_in_memory()
            .unwrap()
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')", [now() - ago], |r| r.get(0))
            .unwrap();
        at
    };
    let add = |path: &PathBuf, ago: i64, role: &str, part: Value| {
        let row = json!({ "type": role, "sessionId": lead, "cwd": "/none/shop", "timestamp": stamp(ago), "isSidechain": path == &helper,
            "message": { "role": role, "stop_reason": if part["type"] == "tool_use" || part["stop_reason"] == "tool_use" { json!("tool_use") } else { json!("end_turn") }, "content": [part] } });
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap()
            .write_all(format!("{row}\n").as_bytes())
            .unwrap();
    };
    let says = |text: &str| json!({ "type": "text", "text": text });
    let runs = |id: &str, command: &str| json!({ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } });
    add(&session, 7, "user", says("Count the apples"));
    add(&helper, 6, "user", says("Look into the basket"));
    let mut store = Store::open(&folders.graph()).unwrap();
    let mut ingester = Ingester::new();
    let mut read = |store: &mut Store| {
        for path in [&session, &helper] {
            ingester.file(store, Agent::Claude, path).unwrap();
        }
        ingester.doing()
    };
    read(&mut store);

    let app = Arc::new(App::open(folders.clone()).unwrap());
    app.agents.set_open(
        &format!("session:{lead}"),
        LiveSession {
            agent: "claude".into(),
            session: lead.into(),
            busy: Some(true),
            started_at: Some(1),
            needs_you: None,
            can_send: true,
            blocked: None,
            joins: false,
            paused: None,
            does: Default::default(),
        },
    );
    assert_eq!(app.keeps_messages(&format!("session:{lead}")), Some("While it works"));
    let sub_agent = format!("subagent:{lead}/agent-abc123");
    let follow = |id: &str| {
        let (tell, told) = channel();
        (app.follow(id, move |live| drop(tell.send(live))), told)
    };
    let until = |told: &Receiver<Live>, right: &dyn Fn(&Live) -> bool| {
        let mut last = None;
        loop {
            let live =
                told.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("the last picture was {last:?}"));
            if right(&live) {
                return live;
            }
            last = Some(live);
        }
    };
    let (page, told) = follow(&format!("session:{lead}"));
    let (below, helps) = follow(&sub_agent);
    let live = until(&told, &|live| live.doing == Some(Doing::Works));
    assert!((6..=9).contains(&(now() - live.since.unwrap())), "since the person asked");
    let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
    add(&session, 0, "assistant", runs("a", "ls basket"));
    until(&told, &|live| live.doing == ran("ls basket"));
    assert_eq!(wants(&store.conn, &format!("session:{lead}")).as_deref(), Some("Wants to run ls basket"));
    // There is no add-on, and the reader does not run. Each row is on the page in time, and what was done stays there.
    let answer = |id: &str, failed: bool, text: &str| json!({ "type": "tool_result", "tool_use_id": id, "is_error": failed, "content": text });
    let read_file =
        json!({ "type": "tool_use", "id": "c", "name": "Read", "input": { "file_path": "/none/shop/src/cart.rs" } });
    let words = |live: &Live| live.words == ["I look closer."];
    let shown = |live: &Live| {
        live.steps.iter().map(|now| (now.step.text.clone(), now.runs, now.step.failed)).collect::<Vec<_>>()
    };
    let step = |text: &str, runs, failed| (text.to_string(), runs, failed);
    type Shows<'a> = &'a dyn Fn(&Live) -> bool;
    let rows: [(&str, Value, Shows); 4] = [
        ("user", answer("a", true, "No such basket"), &|live| {
            shown(live) == [step("ls basket", false, true)] && live.steps[0].step.more == "No such basket"
        }),
        ("assistant", json!({ "type": "thinking", "thinking": "It has another name." }), &|live| {
            live.steps.len() == 2 && live.doing == Some(Doing::Works)
        }),
        ("assistant", says("I look closer."), &|live| words(live) && live.told && live.steps.len() == 2),
        ("assistant", read_file, &|live| {
            words(live) && !live.told && shown(live) == [step("src/cart.rs", true, false)]
        }),
    ];
    for (role, part, right) in rows {
        let mut row = part.clone();
        row["stop_reason"] = json!("tool_use");
        add(&session, 0, role, row);
        let written = Instant::now();
        until(&told, right);
        assert!(written.elapsed() < Duration::from_millis(500), "{part} took {:?}", written.elapsed());
    }
    // Its list of things to do, first whole and then only what changed.
    let plan = |input: Value| json!({ "type": "tool_use", "id": "p", "name": "mcp__ccd_turn__update_plan", "input": input, "stop_reason": "tool_use" });
    let to_do = |live: &Live| todo::as_text(&live.todos);
    add(
        &session,
        0,
        "assistant",
        plan(
            json!({ "items": [{ "content": "Count", "status": "in_progress" }, { "content": "Say it", "status": "pending" }] }),
        ),
    );
    until(&told, &|live| to_do(live) == "- [~] Count\n- [ ] Say it\n");
    add(&session, 0, "assistant", plan(json!({ "advance": true })));
    until(&told, &|live| to_do(live) == "- [x] Count\n- [~] Say it\n");
    let (again, tells) = follow(&format!("session:{lead}"));
    until(&tells, &|live| to_do(live) == "- [x] Count\n- [~] Say it\n");
    drop(again);
    add(&helper, 0, "assistant", runs("b", "wc -l basket"));
    until(&helps, &|live| live.doing == ran("wc -l basket"));
    // The list of agents gets the same from the reader, without another look at any file.
    assert_eq!(read(&mut store).get(&sub_agent), ran("wc -l basket").as_ref());
    add(&helper, 0, "assistant", says("Three."));
    assert_eq!(until(&helps, &|live| live.doing.is_none()), Live { words: vec!["Three.".into()], ..Live::default() });
    assert!(read(&mut store).is_empty());
    // Nothing of it is in the graph.
    let found: i64 = store
        .conn
        .query_row("SELECT count(*) FROM node WHERE body LIKE '%basket%' OR label LIKE '%ls basket%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(found, 1, "only the task of the sub-agent is, which is a message");
    drop((page, below));
    assert!(
        told.recv_timeout(Duration::from_secs(10)).is_err_and(|e| e == RecvTimeoutError::Disconnected),
        "a closed page is not followed any more"
    );
    drop((app, store));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_page_does_not_take_an_agent_that_was_not_asked_for_one_that_rests() {
    let dir = folder("not-asked");
    let folders = Folders { data: dir.join("data"), ..Folders::default() };
    fs::create_dir_all(&folders.data).unwrap();
    let path = dir.join("a.jsonl");
    let row = json!({ "type": "assistant", "timestamp": { "seconds": now() - 60 }, "message": { "stop_reason": "tool_use",
        "content": [{ "type": "tool_use", "id": "t", "name": "Bash", "input": { "command": "make" } }] } });
    fs::write(&path, format!("{row}\n")).unwrap();
    let store = Store::open(&folders.graph()).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'a', '/none', '', 0)",
            [path.to_str().unwrap()],
        )
        .unwrap();
    let (agents, store) = (Agents::default(), Mutex::new(store));
    let look = || Page::new("session:a").own(&agents, &folders, &store).0.doing;
    assert_eq!(look(), Some(Doing::Uses(Kind::Ran, "make".into())));
    agents.set_open("session:b", LiveSession::default());
    assert_eq!(look(), None, "its agent says that it is closed");
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
