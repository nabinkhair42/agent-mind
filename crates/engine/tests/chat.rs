//! A chat of two sessions: what the earlier one showed and changed belongs to the page of the newest, until it is deleted.

use agentmind::ingest::{Agent, Ingester};
use agentmind::store::Store;
use agentmind_engine::Folders;
use agentmind_engine::app::{App, Compare, Pictured};
use agentmind_engine::graph::Place;
use agentmind_engine::pictures::Picture;
use serde_json::{Value, json};

#[test]
fn an_earlier_session_of_a_chat_shows_its_pictures_and_changes_until_it_is_deleted() {
    let root = std::env::temp_dir().join(format!("agentmind-chat-{}", std::process::id()));
    let folders = Folders { data: root.join("data"), claude: root.join("claude"), ..Folders::default() };
    let there = folders.claude.join("projects").join("shop");
    std::fs::create_dir_all(&there).unwrap();
    std::fs::create_dir_all(&folders.data).unwrap();
    // It is not there any more, so git tells nothing.
    let gone = root.join("shop").to_string_lossy().into_owned();
    let [first, next] = [1, 2].map(|n| format!("00000000-0000-4000-8000-{n:012}"));
    let mut store = Store::open(&folders.graph()).unwrap();
    for (n, id, said, file) in [
        (
            1,
            &first,
            json!([{ "type": "text", "text": "Look" }, { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AQID" } }]),
            "cart.rs",
        ),
        (
            2,
            &next,
            json!(format!(
                "Continue the work of @x \n\nGo\n\n@x\nAnother agent session, quoted by AgentMind.\n> session: session:{first}\n> title: x"
            )),
            "price.rs",
        ),
    ] {
        let edit = json!([{ "type": "tool_use", "id": "a", "name": "Write", "input": { "file_path": format!("{gone}/{file}"), "content": "x\n" } }]);
        let looks = json!([{ "type": "tool_use", "id": format!("look {n}"), "name": "Read", "input": { "file_path": "/none/shot.png" } }]);
        let shot = json!([{ "type": "tool_result", "tool_use_id": format!("look {n}"), "content": [{ "type": "image", "source": { "data": "AQID" } }] }]);
        let answer = json!([{ "type": "text", "text": "Done\n\n![Cart](cart.png)" }]);
        let rows = [("user", said), ("assistant", edit), ("assistant", looks), ("user", shot), ("assistant", answer)];
        let row = |(k, (who, content)): (usize, (&str, Value))| {
            json!({ "type": who, "timestamp": format!("2026-03-0{n}T00:00:0{k}Z"), "cwd": gone, "sessionId": id, "uuid": format!("{n}{k}"), "message": { "role": who, "content": content } }).to_string() + "\n"
        };
        let path = there.join(format!("{id}.jsonl"));
        std::fs::write(&path, rows.into_iter().enumerate().map(row).collect::<String>()).unwrap();
        assert!(Ingester::new().file(&mut store, Agent::Claude, &path).unwrap());
    }
    drop(store);

    let app = App::open(folders).unwrap();
    let [first, next] = [first, next].map(|id| format!("session:{id}"));
    let shown = |session: &str| {
        app.changed_files(session, &Compare::Session)
            .map(|files| files.into_iter().map(|file| file.path).collect::<Vec<_>>())
    };
    assert_eq!(shown(&next).unwrap(), ["cart.rs", "price.rs"]);
    let files = app.changed_files(&next, &Compare::Session).unwrap();
    assert!(
        app.diffs(&next, &Compare::Session, &files).unwrap().iter().all(|diff| diff
            .as_ref()
            .unwrap()
            .text
            .contains("+x"))
    );
    let own = app.messages(&next, Place::Latest).unwrap();
    let above = app.messages(&next, Place::Before(own.messages[0].key)).unwrap();
    let asked = above.messages[0].key;
    assert!(matches!(&app.pictures(asked).unwrap().unwrap()[..], [Picture::Bytes(bytes)] if *bytes == [1, 2, 3]));

    // All of them in their order, also those of the page that is not loaded.
    let step = |owner: &str, n: u8| Pictured::Step { owner: owner.into(), step: format!("look {n}"), count: 1 };
    let words = |message: i64| Pictured::Words { message, words: "Done\n\n![Cart](cart.png)".into() };
    let sent = Pictured::Sent { message: asked, count: 1 };
    assert_eq!(
        app.pictured(&next).unwrap(),
        [sent, step(&first, 1), words(above.messages[1].key), step(&next, 2), words(own.messages[1].key)]
    );

    app.delete(&[next.clone(), first]).unwrap();
    assert!(app.pictures(asked).is_err());
    assert!(shown(&next).is_err() && app.diffs(&next, &Compare::Session, &files).is_err(), "nothing of it is kept");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// Codex and Copilot, whose sub-agents were sessions of their own or left out before.
#[test]
fn the_agents_of_a_chat_belong_to_its_newest_session_until_it_is_deleted() {
    let root = std::env::temp_dir().join(format!("agentmind-chat-agents-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders {
        data: root.join("data"),
        codex: root.join("codex"),
        copilot: root.join("copilot"),
        ..Folders::default()
    };
    std::fs::create_dir_all(&folders.data).unwrap();
    let [first, helper] = [1, 2].map(|n| format!("0a0a0a0a-0000-7000-8000-{n:012}"));
    let write = |path: std::path::PathBuf, rows: &[Value]| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    };
    let codex = |id: &str, source: Value, said: &str| {
        let row = |kind: &str, payload: Value| json!({ "timestamp": "2026-03-01T00:00:00Z", "type": kind, "payload": payload });
        let rows = [
            row("session_meta", json!({ "id": id, "cwd": "/none/shop", "source": source })),
            row("event_msg", json!({ "type": "task_started", "turn_id": "1" })),
            row("response_item", json!({ "type": "message", "role": "user", "content": [{ "text": said }] })),
            row("event_msg", json!({ "type": "task_complete" })),
        ];
        write(folders.codex.join(format!("sessions/2026/03/01/rollout-2026-03-01T00-00-00-{id}.jsonl")), &rows);
    };
    codex(&first, json!("cli"), "Build it");
    codex(
        &helper,
        json!({ "subagent": { "thread_spawn": { "parent_thread_id": first, "depth": 1, "agent_nickname": "Rawls" } } }),
        "Count the pears",
    );
    let row = |who: Option<&str>, kind: &str, data: Value| {
        let mut row = json!({ "timestamp": "2026-03-02T00:00:00Z", "type": kind, "data": data });
        row.as_object_mut().unwrap().extend(who.map(|who| ("agentId".into(), who.into())));
        row
    };
    write(
        folders.copilot.join("session-state/next/events.jsonl"),
        &[
            row(None, "session.start", json!({ "context": { "cwd": "/none/shop" } })),
            row(
                None,
                "user.message",
                json!({ "content": format!("Continue the work of @x \n\nGo\n\n@x\nAnother agent session, quoted by AgentMind.\n> session: session:{first}\n> title: x") }),
            ),
            row(
                None,
                "tool.execution_start",
                json!({ "toolCallId": "t", "toolName": "task", "arguments": { "description": "Count the apples", "prompt": "Count" } }),
            ),
            row(Some("a"), "subagent.started", json!({ "toolCallId": "t", "agentName": "explore" })),
            row(Some("a"), "assistant.message", json!({ "content": "Three" })),
        ],
    );
    let mut store = Store::open(&folders.graph()).unwrap();
    let read = |store: &mut Store| {
        folders
            .transcripts()
            .into_iter()
            .filter(|(agent, path)| Ingester::new().file(store, *agent, path).unwrap())
            .count()
    };
    assert_eq!(read(&mut store), 3);
    drop(store);

    let app = App::open(folders.clone()).unwrap();
    let board = || app.overview().unwrap().sessions.iter().map(|session| session.id.clone()).collect::<Vec<_>>();
    assert_eq!(board(), ["session:next"]);
    let agents = app.sub_agents("session:next").unwrap().agents;
    assert_eq!(
        agents.iter().map(|agent| (agent.task.as_str(), agent.role.as_str())).collect::<Vec<_>>(),
        [("Count the apples", "explore"), ("Count the pears", "Rawls")]
    );
    let said = |id: &str| app.messages(id, Place::Latest).unwrap().messages.len();
    assert_eq!(agents.iter().map(|agent| said(&agent.id)).collect::<Vec<_>>(), [2, 1]);

    app.delete(&["session:next".into(), format!("session:{first}")]).unwrap();
    assert!(board().is_empty() && app.sub_agents("session:next").unwrap().agents.is_empty());
    drop(app);
    let mut store = Store::open(&folders.graph()).unwrap();
    assert_eq!(read(&mut store), 0, "and none of them comes back");
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
