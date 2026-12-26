//! A chat of two sessions: what the earlier one showed and changed belongs to the page of the newest, until it is deleted.

use agentmind::ingest::{Agent, Ingester};
use agentmind::store::Store;
use agentmind_engine::Folders;
use agentmind_engine::app::{App, Compare};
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
        (1, &first, json!([{ "type": "text", "text": "Look" }, { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AQID" } }]), "cart.rs"),
        (2, &next, json!(format!("Continue the work of @x \n\nGo\n\n@x\nAnother agent session, quoted by AgentMind.\n> session: session:{first}\n> title: x")), "price.rs"),
    ] {
        let edit = json!([{ "type": "tool_use", "id": "a", "name": "Write", "input": { "file_path": format!("{gone}/{file}"), "content": "x\n" } }]);
        let rows = [("user", said), ("assistant", edit), ("assistant", json!([{ "type": "text", "text": "Done" }]))];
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
    let shown = |session: &str| app.changed_files(session, &Compare::Session).map(|files| files.into_iter().map(|file| file.path).collect::<Vec<_>>());
    assert_eq!(shown(&next).unwrap(), ["cart.rs", "price.rs"]);
    let files = app.changed_files(&next, &Compare::Session).unwrap();
    assert!(app.diffs(&next, &Compare::Session, &files).unwrap().iter().all(|diff| diff.as_ref().unwrap().text.contains("+x")));
    let own = app.messages(&next, Place::Latest).unwrap();
    let above = app.messages(&next, Place::Before(own.messages[0].key)).unwrap();
    let asked = above.messages[0].key;
    assert!(matches!(&app.pictures(asked).unwrap().unwrap()[..], [Picture::Bytes(bytes)] if *bytes == [1, 2, 3]));

    app.delete(&[next.clone(), first]).unwrap();
    assert!(app.pictures(asked).is_err());
    assert!(shown(&next).is_err() && app.diffs(&next, &Compare::Session, &files).is_err(), "nothing of it is kept");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
