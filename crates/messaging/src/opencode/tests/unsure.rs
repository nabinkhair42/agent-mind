//! The server says nothing, too late or something else, and nothing is sent twice.

use super::*;

#[test]
fn a_state_that_nobody_gives_is_unknown_and_not_idle() {
    let dir =
        serve("active", |line, _| Some(if line.contains("/active") { (500, json!({})) } else { (200, one("ses_a")) }));
    assert_eq!(sessions(&dir, &[]).unwrap()[0].busy, None);
    std::fs::remove_dir_all(&dir).unwrap();
    // A helper runs, and whether it waits for its user is not known.
    let dir = serve("asks", |line, _| match () {
        _ if line.contains("/active") => Some((200, json!({ "data": { "ses_child": {} } }))),
        _ if line.contains("ses_child") => None,
        _ => Some((
            200,
            json!({ "data": [{ "id": "ses_a", "time": { "updated": now() } }, { "id": "ses_child", "parentID": "ses_a" }] }),
        )),
    });
    assert_eq!(sessions(&dir, &[]).unwrap()[0].busy, None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_server_that_does_not_answer_is_not_one_that_has_quit() {
    let dir = serve("silent", |_, _| None);
    assert!(sessions(&dir, &[]).is_err());
    std::fs::write(
        dir.join("service.json"),
        json!({ "url": "http://127.0.0.1:1", "password": "quokka-77" }).to_string(),
    )
    .unwrap();
    assert_eq!(sessions(&dir, &[]).unwrap(), [], "it left its address behind");
    std::fs::remove_file(dir.join("service.json")).unwrap();
    assert_eq!(sessions(&dir, &[]).unwrap(), []);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_answer_that_never_ends_is_given_up() {
    let dir = serve("flood", |_, _| Some((200, "x".repeat(LARGEST as usize + 1).into())));
    let error = server(&dir).unwrap().get("/").unwrap_err().to_string();
    assert!(error.contains("too large"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_id_that_was_refused_is_not_used_again() {
    let ids = Arc::new(Mutex::new(Vec::new()));
    let log = ids.clone();
    let dir = serve("taken", move |line, body| match () {
        _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
        _ if line.starts_with("POST") => {
            let mut ids = log.lock().unwrap();
            ids.push(serde_json::from_str::<Value>(body).unwrap()["id"].clone());
            Some((if ids.len() > 1 { 200 } else { 409 }, json!({})))
        }
        _ => Some((200, one("ses_a"))),
    });
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    let homes =
        crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
    let id = crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
    let deliver = || crate::deliver(&store, &homes, Agent::OpenCode).unwrap();
    assert_eq!(deliver(), 0);
    crate::send_again(&store, "ses_a", id).unwrap();
    assert_eq!(deliver(), 1);
    let ids = ids.lock().unwrap();
    assert!(ids.len() == 2 && ids[0] != ids[1], "{ids:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_follow_up_whose_answer_was_lost_keeps_its_id_when_it_is_sent_again() {
    let ids = Arc::new(Mutex::new(Vec::new()));
    let log = ids.clone();
    let dir = serve("lost", move |line, body| match () {
        _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
        _ if line.starts_with("POST") => {
            let mut ids = log.lock().unwrap();
            ids.push(serde_json::from_str::<Value>(body).unwrap()["id"].clone());
            (ids.len() > 1).then(|| (200, json!({}))) // It took the first, but nobody hears so.
        }
        _ => Some((200, one("ses_a"))),
    });
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    let homes =
        crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
    let id = crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
    let deliver = || crate::deliver(&store, &homes, Agent::OpenCode).unwrap();
    assert_eq!(deliver(), 0);
    let status = crate::queued(&store, "ses_a").unwrap()[0].status.clone();
    assert!(
        status.starts_with("failed: OpenCode did not answer")
            && status.contains("does not arrive twice")
            && crate::unsure(&status),
        "{status}"
    );
    crate::send_again(&store, "ses_a", id).unwrap();
    assert_eq!(deliver(), 1);
    crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
    assert_eq!(deliver(), 0, "nothing shows yet that it started on the first");
    crate::tests::arrive(&store, "ses_a", "add a coupon");
    assert_eq!(deliver(), 1);
    let ids = ids.lock().unwrap();
    assert!(ids[0].as_str().unwrap().starts_with("msg_") && ids[0] == ids[1] && ids[1] != ids[2], "{ids:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_stop_that_the_reader_has_not_seen_yet_holds_the_follow_up_back() {
    let ids = ["ses_done", "ses_stopped", "ses_failed", "ses_credit", "ses_spoke"];
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    let dir = serve("behind", move |line, _| match () {
        _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
        _ if line.starts_with("POST") => {
            log.lock().unwrap().push(line.split('/').nth(3).unwrap().to_string());
            Some((200, json!({})))
        }
        _ => Some((200, json!({ "data": ids.map(|id| one(id)["data"][0].clone()) }))),
    });
    let theirs = dir.join("opencode.db");
    let db = rusqlite::Connection::open(&theirs).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
    )
    .unwrap();
    let row = |id: &str, seq: i64, kind: &str, data: Value| {
        // The last one stopped long before the follow-ups were written, the others after it.
        let at = seq + if id == "ses_spoke" { 1700000000000 } else { 4102444800000 };
        db.execute(
            "INSERT INTO session_message VALUES (?1 || ?2, ?1, ?3, ?2, ?4, ?4, ?5)",
            rusqlite::params![id, seq, kind, at, data.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT OR REPLACE INTO session_v2 VALUES (?1, NULL, '/w', 'Coupons', 1, ?2)",
            rusqlite::params![id, at],
        )
        .unwrap();
    };
    let mut store = agentmind::store::Store::open(&dir.join("graph.db")).unwrap();
    for id in ids {
        row(id, 1, "user", json!({ "text": "Add coupons" }));
    }
    agentmind::opencode::read(&mut agentmind::ingest::Ingester::new(), &mut store, &theirs).unwrap();
    for id in ids {
        crate::enqueue(&store, id, "and expiry dates").unwrap();
    }
    // AgentMind is closed, and the turns end.
    row("ses_done", 2, "idle", json!({ "outcome": "succeeded" }));
    row("ses_stopped", 2, "idle", json!({ "outcome": "interrupted" }));
    row(
        "ses_failed",
        2,
        "idle",
        json!({ "outcome": "failed", "error": { "type": "provider.transport", "message": "made up" } }),
    );
    row(
        "ses_credit",
        2,
        "idle",
        json!({ "outcome": "failed", "error": { "type": "provider.quota", "message": "made up" } }),
    );
    row("ses_spoke", 2, "idle", json!({ "outcome": "interrupted" }));
    let homes =
        crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
    assert_eq!(crate::deliver(&store, &homes, Agent::OpenCode).unwrap(), 2);
    assert_eq!(*sent.lock().unwrap(), ["ses_done", "ses_spoke"]);
    assert_eq!(agentmind::turns::paused(&store.conn).unwrap().values().filter(|pause| !pause.over).count(), 3);
    drop((store, db));
    std::fs::remove_dir_all(&dir).unwrap();
}
