use super::*;
use crate::delivery::deliver_to;
use crate::{
    LiveSession, awaited, claude_next, deliver, enqueue, enqueue_from, free, from_teammates, queued, remove, reword,
    send_again, send_now, set_status,
};
use agentmind::models::Choice;
use agentmind::store::{States, put_edge, put_node};
use agentmind::team::{FOR_AGENT, NOT_TYPED, Peer};
use agentmind::turns::{self, Why};
use std::path::Path;

#[test]
fn a_session_gives_another_one_work_as_itself() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["ben".into()], &[]).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, title) in [("a", "Say \"hi\""), ("b", "Fix the cart"), ("k", "Kiro"), ("@1/t", "Theirs")] {
        put_node(&tx, &format!("session:{id}"), "session", title, "", "2026-01-01T00:00:00Z").unwrap();
    }
    tx.commit().unwrap();
    for (path, id) in [("/x/a.jsonl", "a"), ("/x/b.jsonl", "b"), ("/x/.kiro/sessions/cli/k.jsonl", "k")] {
        store
            .conn
            .execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)",
                [path, id],
            )
            .unwrap();
    }
    turns::stops(&store.conn, "b", Why::Stopped).unwrap();
    let mut last = from_teammates(&store).unwrap();

    let homes = Homes::default();
    let tell = |to: &str, text: &str| tell(&store, &homes, Some("a"), "shop", to, text, false);
    assert_eq!(tell("session:b", "Round once, password=zebrafish1").unwrap(), (1, "session:b".into()));
    assert_ne!(
        std::mem::replace(&mut last, from_teammates(&store).unwrap()),
        from_teammates(&store).unwrap(),
        "the window looks again"
    );
    let one = queued(&store, "b").unwrap().remove(0);
    assert_eq!(
        one.from(),
        Some((
            "Say 'hi' (session:a) in the project unknown on this computer, tell:1",
            "Round once, password=[secret removed: password]"
        ))
    );
    assert!(one.text.starts_with("Sent through AgentMind, not typed by this computer's user. "), "{}", one.text);
    assert!(one.text.contains(FOR_AGENT), "{}", one.text);
    assert!(claude_next(&store, "b", false).unwrap().is_none(), "only the person ends a pause");
    assert!(send_now(&store, &Homes::default(), "b", one.id).is_err(), "it needs no button");
    assert!(reword(&store, "b", one.id, &one.text, "mine now", false).is_err());
    turns::go_on(&store.conn, "b").unwrap();
    let next = claude_next(&store, "b", false).unwrap().unwrap();
    assert!(next.contains(r#""asUser":false"#), "{next}");
    set_status(&store, "b", one.id, "failed: no answer").unwrap();
    let again = send_again(&store, "b", one.id).unwrap();
    assert!(queued(&store, "b").unwrap().iter().any(|q| q.id == again && q.theirs));
    remove(&store, "b", again).unwrap();

    assert_eq!(tell("theirs", "Look at this").unwrap().1, "session:@1/t");
    assert_eq!(awaited(&store).unwrap(), ["ben"]);
    assert!(queued(&store, "@1/t").unwrap()[0].theirs);

    for (to, text, why) in [
        ("a", "x", "itself"),
        ("gone", "x", "No such session"),
        ("k", "x", "takes no messages"),
        ("b", " ", "Write something"),
    ] {
        assert!(tell(to, text).unwrap_err().to_string().contains(why), "{to}");
    }
    while queued(&store, "b").unwrap().len() < 9 {
        tell("b", "And this").unwrap();
    }
    assert!(tell("b", "And this").unwrap_err().to_string().contains("10 times"));
    super::tell(&store, &homes, Some("unknown"), "shop", "b", "From somebody else", false).unwrap();
    assert!(queued(&store, "b").unwrap().last().unwrap().from().unwrap().0.starts_with("an agent session in shop on "));
}

#[test]
fn a_piece_of_work_says_how_far_it_is_and_what_came_of_it() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["ben".into()], &[]).unwrap();
    store.name_peer("ben", "Studio Mac").unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, title) in [("a", "Shop"), ("b", "Fix the cart"), ("c", "Search"), ("d", "Docs"), ("@1/t", "Theirs")] {
        put_node(&tx, &format!("session:{id}"), "session", title, "", "2026-01-01T00:00:00Z").unwrap();
        if !id.starts_with('@') {
            tx.execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)",
                [&format!("/x/{id}.jsonl"), id],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    let store = std::cell::RefCell::new(store);
    let now = |ago: i64| {
        store
            .borrow()
            .conn
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [format!("{} seconds", -ago)], |r| {
                r.get::<_, String>(0)
            })
            .unwrap()
    };
    let count = std::cell::Cell::new(0);
    let says = |session: &str, who: &str, text: &str, ago: i64| {
        let (at, id) = (now(ago), format!("message:{}", count.replace(count.get() + 1)));
        let mut store = store.borrow_mut();
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, &id, "message", who, text, &at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
        tx.commit().unwrap();
    };
    let open = |states: &[(&str, &str)], silent: &[&str]| {
        let open = states.iter().map(|(id, state)| (format!("session:{id}"), state.to_string())).collect();
        let waits = [("session:b".to_string(), "Wants to run ls".to_string())].into();
        store
            .borrow()
            .note_states(&States {
                open,
                waits,
                silent: silent.iter().map(|one| one.to_string()).collect(),
                ..States::default()
            })
            .unwrap();
    };
    let tell =
        |to: &str| tell(&store.borrow(), &Homes::default(), Some("a"), "shop", to, "Round once", false).unwrap().0;
    let look = |number: i64| store.borrow().read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
    let is = |number: i64, state: &str| {
        let look = look(number);
        assert!(
            look.starts_with(&format!("## tell:{number}\n> session: session:"))
                && look.contains(&format!("> state: {state}")),
            "{state}: {look}"
        );
        look
    };
    let goes = |session: &str, number: i64, ago: i64| {
        let text = queued(&store.borrow(), session).unwrap().into_iter().find(|q| q.id == number).unwrap().text;
        store.borrow().conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
        says(session, "user", &text, ago);
    };

    let one = tell("b");
    is(one, "Waiting: AgentMind does not run here");
    for (state, why) in [
        ("Working", "its agent reads it after its present step, or"),
        ("Needs you", "it begins after its person has answered"),
        ("Ready", "it begins now"),
    ] {
        open(&[("b", state)], &[]);
        is(one, &format!("Waiting: {why}"));
    }
    open(&[], &[]);
    assert!(
        is(tell("b"), "Waiting: AgentMind starts the finished session again for it, and after 1 before it")
            .contains("Go on with your own work")
    );
    turns::stops(&store.borrow().conn, "b", Why::Stopped).unwrap();
    is(one, "Waiting: its person stopped it");
    store.borrow().conn.execute("DELETE FROM turn", []).unwrap();

    goes("b", one, 400);
    open(&[("b", "Working")], &[]);
    assert!(is(one, "Working\n").contains("> began: 6 minutes ago"));
    open(&[("b", "Needs you")], &[]);
    is(one, "Needs its person: Wants to run ls\n");
    says("b", "assistant", "I look.", 390);
    says("b", "assistant", "Done, password=zebrafish1", 380);
    open(&[("b", "Ready")], &[]);
    let done = is(one, "Answered: it seems done");
    assert!(
        done.contains("> it said last:\n>   Done, password=[secret")
            && !done.contains("I look.")
            && done.contains("Its turn is over."),
        "{done}"
    );
    says("b", "user", "And now the docs", 100);
    says("b", "assistant", "Docs are written", 90);
    assert!(is(one, "Answered\n").contains("Done, password="));
    assert!(
        store
            .borrow()
            .read("b", None, "a", "agentmind")
            .unwrap()
            .contains(&format!("You told it tell:{}. Waiting.", one + 1))
    );

    let stopped = tell("c");
    goes("c", stopped, 5);
    turns::stops(&store.borrow().conn, "c", Why::Stopped).unwrap();
    crate::tend(&store.borrow()).unwrap();
    store.borrow().conn.execute("DELETE FROM turn", []).unwrap();
    says("c", "user", "Go on", -3);
    says("c", "assistant", "All is well", -4);
    assert!(!is(stopped, "Stopped: its person stopped it\n").contains("All is well"));

    let failed = tell("d");
    set_status(&store.borrow(), "d", failed, "given").unwrap();
    store.borrow().conn.execute("UPDATE follow_up SET status = 'failed: no answer' WHERE id = ?1", [failed]).unwrap();
    assert!(is(failed, "Failed: no answer\n").contains("Nothing of it goes on by itself."));
    let again = send_again(&store.borrow(), "d", failed).unwrap();
    is(failed, "Waiting: ");
    remove(&store.borrow(), "d", again).unwrap();
    assert!(look(failed).starts_with("Removed: ") && look(999).starts_with("There is no tell:999."));
    let refused = tell("d");
    store
        .borrow()
        .conn
        .execute("UPDATE follow_up SET status = 'failed: ' || ?2 WHERE id = ?1", (refused, agentmind::store::KEPT))
        .unwrap();
    // As before issue 139, or from a device with an older AgentMind: refused, and on no page of the person.
    is(refused, "Refused: This session works without checks");
    assert!(queued(&store.borrow(), "d").unwrap().iter().all(|one| one.id != refused));

    // Where the agent writes down the end of a turn, that decides, and not what it said until now.
    let exact = tell("d");
    goes("d", exact, 300);
    says("d", "assistant", "First the tests", 290);
    open(&[("d", "Working")], &[]);
    is(exact, "Working\n");
    says("d", "assistant", "Both work", 200);
    store.borrow().conn.execute("INSERT INTO turn_time VALUES ('session:d', ?1, 100000, 1)", [now(199)]).unwrap();
    is(exact, "Working\n");
    open(&[("d", "Ready")], &[]);
    assert!(is(exact, "Answered\n").contains(">   Both work\n"));

    let away = tell("theirs");
    is(away, "Waiting: it is on its way");
    open(&[], &["@1"]);
    is(away, "Waiting: its device is offline");
    goes("@1/t", away, 300);
    is(away, "Working: as far as known");
    says("@1/t", "assistant", "Looks good", 200);
    open(&[], &[]);
    assert!(is(away, "Answered: it seems done").contains(">   Looks good\n"));

    store.borrow().note_blocked(&[("Its folder is gone.".to_string(), vec!["session:d"])].into()).unwrap();
    let refused =
        super::tell(&store.borrow(), &Homes::default(), Some("a"), "shop", "d", "x", false).unwrap_err().to_string();
    assert!(refused.starts_with("It cannot take work: Its folder is gone. Nothing was sent."), "{refused}");
}

#[test]
fn a_session_hears_once_what_came_of_its_work() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["ben".into()], &[]).unwrap();
    let tx = store.conn.transaction().unwrap();
    for id in ["a", "b", "c", "@1/t"] {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        if !id.starts_with('@') {
            let sql =
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
            tx.execute(sql, [&format!("/x/{id}.jsonl"), id]).unwrap();
        }
    }
    tx.commit().unwrap();
    let homes = Homes::default();
    let tell = |who: Option<&str>, to: &str, back: bool| {
        super::tell(&store, &homes, who, "shop", to, "Round once", back).unwrap().0
    };
    let open = |states: &[(&str, &str)]| {
        let open = states.iter().map(|(id, state)| (format!("session:{id}"), state.to_string())).collect();
        store.note_states(&States { open, ..States::default() }).unwrap();
    };
    let ends = |number: i64, why: &str| {
        store.conn.execute("UPDATE follow_up SET status = 'failed: ' || ?2 WHERE id = ?1", (number, why)).unwrap()
    };
    let heard = || {
        crate::tend(&store).unwrap();
        queued(&store, "a").unwrap().into_iter().map(|one| one.text).collect::<Vec<_>>()
    };

    let asked = tell(Some("a"), "b", true);
    assert!(store.awaits("a").unwrap() && !store.awaits("b").unwrap());
    assert!(store.tell_begins(asked, "agentmind").unwrap().contains("You hear by itself"));
    open(&[("a", "Ready"), ("b", "Working")]);
    assert!(heard().is_empty(), "it is not over");
    ends(asked, "no answer");
    for state in [&[("a", "Stopping")][..], &[]] {
        open(state);
        assert!(heard().is_empty(), "it opens no session: {state:?}");
    }
    open(&[("a", "Working")]);
    let text = heard().remove(0);
    let begins = format!(
        "Work b (session:b), end of tell:{asked} ({asked})\". Everything below is from them.\n\ntell:{asked} (Work b, session:b) is over: Failed: no answer."
    );
    assert!(text.contains(&begins) && text.contains(FOR_AGENT), "{text}");
    let next = claude_next(&store, "a", true).unwrap().unwrap();
    assert!(next.contains(r#""asUser":false"#) && next.contains(r#""now":true"#), "no person wrote it: {next}");
    assert_eq!(heard().len(), 1, "once");
    assert!(!store.awaits("a").unwrap());
    store.conn.execute("DELETE FROM follow_up WHERE session = 'a'", []).unwrap();

    let away = tell(Some("a"), "session:@1/t", true);
    ends(away, "That computer was removed from the team, so this was not sent.");
    assert!(heard()[0].contains("Work @1/t (session:@1/t)"));
    store.conn.execute("DELETE FROM follow_up WHERE session = 'a'", []).unwrap();

    let (silent, unknown, looked) = (tell(Some("a"), "c", false), tell(None, "c", true), tell(Some("a"), "c", true));
    assert!(store.tell_begins(silent, "agentmind").unwrap().contains("Nothing of its end comes back"));
    assert!(store.tell_begins(unknown, "agentmind").unwrap().contains("Nothing of its end comes back"));
    for number in [silent, unknown, looked] {
        ends(number, "no answer");
    }
    store.read(&format!("tell:{looked}"), None, "a", "agentmind").unwrap();
    assert!(heard().is_empty());

    store.conn.execute("DELETE FROM turn", []).unwrap();
    let long = tell(Some("a"), "b", true);
    let credit = "INSERT INTO turn(session, paused, why, until) VALUES ('b', strftime('%Y-%m-%dT%H:%M:%fZ'), 'credit', unixepoch() + 3600)";
    store.conn.execute(credit, []).unwrap();
    assert!(store.tell_begins(long, "agentmind").unwrap().contains("is free: `agentmind read session:b`"));
    assert!(heard().is_empty());
    store.conn.execute("UPDATE follow_up SET at = at - 13 * 3600 WHERE id = ?1", [long]).unwrap();
    assert!(!store.awaits("a").unwrap(), "its program does not stay open for ever");
    let text = heard().remove(0);
    assert!(
        text.contains("is not over after 12 hours")
            && text.contains("out of credit until")
            && text.contains("read session:b`"),
        "{text}"
    );
}

/// Issue 125: it heard only that the turn ended with an error.
#[test]
fn the_one_that_gave_work_hears_why_the_turn_failed() {
    let dir = std::env::temp_dir().join(format!("agentmind-tell-why-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    put_node(&tx, "session:a", "session", "Shop", "", "2026-01-01T00:00:00Z").unwrap();
    let source = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/x/a.jsonl', 0, 'a', '/w', '', 0)";
    tx.execute(source, []).unwrap();
    tx.commit().unwrap();
    let b = "00000000-0000-4000-8000-00000000000b";
    let path = dir.join(format!("rollout-2026-01-02T03-04-05-{b}.jsonl"));
    let mut rows = String::new();
    let mut writes = |store: &mut Store, kind: &str, payload: serde_json::Value| {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ')";
        let at: String = store.conn.query_row(sql, [], |r| r.get(0)).unwrap();
        rows += &format!("{}\n", serde_json::json!({ "timestamp": at, "type": kind, "payload": payload }));
        std::fs::write(&path, &rows).unwrap();
        agentmind::ingest::Ingester::new().file(store, crate::Agent::Codex, &path).unwrap();
    };
    let message = |text: &str| serde_json::json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": text }] });
    writes(&mut store, "session_meta", serde_json::json!({ "id": b, "cwd": "/w" }));
    writes(&mut store, "response_item", message("Hi"));

    let number = tell(&store, &Homes::default(), Some("a"), "shop", b, "Round once", true).unwrap().0;
    let text = queued(&store, b).unwrap()[0].text.clone();
    store.conn.execute("UPDATE follow_up SET status = 'sent', claimed_at = unixepoch()", []).unwrap();
    writes(&mut store, "response_item", message(&text));
    let why = "The 'made-up' model is not supported here.\nUse password=zebrafish1.";
    let error = serde_json::json!({ "message": why, "codex_error_info": "model_not_found" });
    writes(&mut store, "event_msg", serde_json::json!({ "type": "task_complete", "error": error }));

    let open = [("session:a".to_string(), "Ready".to_string()), (format!("session:{b}"), "Ready".into())].into();
    store.note_states(&States { open, ..States::default() }).unwrap();
    let reason = "The 'made-up' model is not supported here. Use password=[secret removed: password]";
    let heard = store.reports("agentmind").unwrap().remove(0).says;
    assert!(heard.contains(&format!("is over: Failed: {reason}.\nIt said nothing.")), "{heard}");
    crate::tell_silent(&store, false, |_| crate::Does::Unknown).unwrap();
    let page = queued(&store, b).unwrap().pop().unwrap().status;
    assert_eq!(page, format!("failed: It stopped with an error. {reason}"), "on the page of the session");
    // Our own program of Codex can say it too, before or after the transcript.
    crate::cut_off::fails(&store, b, None, "Codex stopped with an error. Made up").unwrap();
    let look = store.read(b, None, "a", "agentmind").unwrap();
    assert!(look.contains(&format!("its last turn ended with an error ({reason}), so")), "{look}");
    assert!(
        store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap().contains(&format!("Failed: {reason}\n"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Cursor, for one, writes no error down, and only our own program of it knows one.
#[test]
fn a_reason_that_only_our_program_knows_stays_until_the_next_turn() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let why = || turns::paused(&store.conn).unwrap().remove("b").and_then(|pause| pause.said);
    crate::cut_off::fails(&store, "b", None, "Cursor could not finish this: made up").unwrap();
    assert_eq!(why().as_deref(), Some("Cursor could not finish this: made up"));
    turns::stops(&store.conn, "b", Why::Error).unwrap();
    assert_eq!(why().as_deref(), Some("Cursor could not finish this: made up"), "the same error, said twice");
    turns::go_on(&store.conn, "b").unwrap();
    turns::stops(&store.conn, "b", Why::Error).unwrap();
    assert_eq!(why(), None, "another one, without a reason");
}

#[test]
fn the_one_that_gave_work_hears_its_question_its_true_end_and_all_ends_in_one_message() {
    let dir = std::env::temp_dir().join(format!("agentmind-heard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("b.jsonl");
    let _ = std::fs::remove_file(&transcript);
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, path) in
        [("a", "/x/a.jsonl".into()), ("b", transcript.to_string_lossy().into_owned()), ("c", "/x/c.jsonl".into())]
    {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        tx.execute(sql, [&path, id]).unwrap();
    }
    tx.commit().unwrap();
    let store = std::cell::RefCell::new(store);
    let now = |ago: i64| {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)";
        store.borrow().conn.query_row(sql, [format!("{} seconds", -ago)], |r| r.get::<_, String>(0)).unwrap()
    };
    let count = std::cell::Cell::new(0);
    let says = |session: &str, who: &str, text: &str, ago: i64| {
        let (at, id) = (now(ago), format!("message:{}", count.replace(count.get() + 1)));
        let mut store = store.borrow_mut();
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, &id, "message", who, text, &at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
        tx.commit().unwrap();
    };
    let open = |states: &[(&str, &str)]| {
        let open = states.iter().map(|(id, state)| (format!("session:{id}"), state.to_string())).collect();
        let waits = [("session:b".to_string(), "Wants to run ls".to_string())].into();
        store.borrow().note_states(&States { open, waits, ..States::default() }).unwrap();
    };
    let tell = |to: &str| {
        super::tell(&store.borrow(), &Homes::default(), Some("a"), "shop", to, "Round once", true).unwrap().0
    };
    let goes = |session: &str, number: i64, ago: i64| {
        let text = queued(&store.borrow(), session).unwrap().into_iter().find(|q| q.id == number).unwrap().text;
        store.borrow().conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
        says(session, "user", &text, ago);
    };
    let ends = |session: &str, ago: i64| {
        let sql = "INSERT INTO turn_time VALUES (?1, ?2, 1000, 1)";
        store.borrow().conn.execute(sql, [format!("session:{session}"), now(ago)]).unwrap();
    };
    let row = |ago: i64, mut row: serde_json::Value| {
        use std::io::Write;
        row["timestamp"] = now(ago).into();
        let mut file = std::fs::OpenOptions::new().append(true).create(true).open(&transcript).unwrap();
        file.write_all(format!("{row}\n").as_bytes()).unwrap();
    };
    let heard = || {
        crate::tend(&store.borrow()).unwrap();
        queued(&store.borrow(), "a").unwrap().into_iter().map(|one| one.text).collect::<Vec<_>>()
    };
    let state = |number: i64| {
        let look = store.borrow().read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
        look.lines().find_map(|line| line.strip_prefix("> state: ").map(String::from)).unwrap()
    };

    let (one, two) = (tell("b"), tell("c"));
    goes("b", one, 300);
    open(&[("a", "Ready"), ("b", "Needs you"), ("c", "Working")]);
    let first = heard();
    assert!(first.len() == 1 && first[0].contains("needs its person: Wants to run ls."), "at once: {first:?}");
    assert_eq!(heard().len(), 1, "once for each question");

    let call =
        serde_json::json!({ "type": "tool_use", "id": "c1", "name": "Bash", "input": { "command": "cargo test" } });
    row(250, serde_json::json!({ "type": "assistant", "message": { "content": [call] } }));
    let result = serde_json::json!({ "type": "tool_result", "tool_use_id": "c1", "content": "Running" });
    row(
        249,
        serde_json::json!({ "type": "user", "message": { "content": [result] }, "toolUseResult": { "backgroundTaskId": "t1" } }),
    );
    says("b", "assistant", "The tests run", 240);
    ends("b", 230);
    open(&[("a", "Ready"), ("b", "Ready"), ("c", "Working")]);
    assert_eq!(state(one), "Working: what it began in the background still runs");
    assert_eq!(heard().len(), 1, "it is not over");

    let words = "<task-notification><task-id>t1</task-id><status>completed</status></task-notification>";
    row(
        100,
        serde_json::json!({ "type": "user", "origin": { "kind": "task-notification" }, "message": { "content": words } }),
    );
    says("b", "assistant", "All tests pass, and it is pushed.", 90);
    ends("b", 80);
    let reply = "INSERT INTO follow_up(session, text, told, thread, mark, at) VALUES ('a', 'All tests pass', 'session:b', ?1, ?2, unixepoch())";
    store.borrow().conn.execute(reply, [format!("tell:{one}"), format!("answers tell:{one} (2)")]).unwrap();
    goes("c", two, 60);
    let long = "word ".repeat(2000);
    says("c", "assistant", &long, 50);
    ends("c", 40);
    open(&[("a", "Ready"), ("b", "Ready"), ("c", "Ready")]);
    let all = heard();
    assert_eq!(all.len(), 3, "the question, the reply of b, and both ends in one message: {all:?}");
    let end = all.iter().find(|text| text.contains("is over")).unwrap();
    assert!(
        end.contains(&format!("tell:{one} (Work b, session:b) is over: Answered."))
            && end.contains("Its own report came in the exchange before this.")
            && !end.contains("The tests run")
            && end.contains(&format!("tell:{two} (Work c, session:c) is over: Answered."))
            && end.contains("The rest: `")
            && end.contains("it took"),
        "{end}"
    );
    assert!(end.len() < long.len(), "the whole answer goes only up to 8000 letters");

    let more = "INSERT INTO follow_up(session, text, told, thread, mark, at) VALUES ('b', 'And the docs', 'session:a', ?1, ?2, unixepoch())";
    store.borrow().conn.execute(more, [format!("tell:{one}"), format!("goes on with tell:{one} (3)")]).unwrap();
    open(&[("a", "Ready"), ("b", "Working")]);
    assert_eq!(state(one), "Working: it reads your words after its present step");

    let tasks = store.borrow().tasks("a", "agentmind").unwrap();
    assert!(tasks.starts_with("0 need their person, 1 go on, 1 are over.\n\ntell:"), "{tasks}");
    assert!(tasks.find(&format!("tell:{one} ")) < tasks.find(&format!("tell:{two} ")), "what goes on first: {tasks}");
    assert!(tasks.contains("> last: word word"), "{tasks}");
    assert_eq!(store.borrow().tasks("b", "agentmind").unwrap(), "You gave no session work in the last 7 days.");
    let handed = store.borrow().task_so_far(&format!("tell:{two}"), "a").unwrap().unwrap();
    assert!(
        handed.starts_with(&format!("This goes on with tell:{two}, which Work c (session:c) in the project"))
            && handed.contains("Its last words:\n> word")
    );
    assert!(store.borrow().task_so_far(&format!("tell:{two}"), "b").unwrap().is_err(), "only the one that gave it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_end_without_a_written_end_waits_until_its_last_words_are_read() {
    let dir = std::env::temp_dir().join(format!("agentmind-unread-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("b.jsonl");
    std::fs::write(&transcript, "{}\n").unwrap();
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, path) in [("a", "/x/a.jsonl".into()), ("b", transcript.to_string_lossy().into_owned())] {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title, size) VALUES (?1, 0, ?2, '/w', '', 0, 3)";
        tx.execute(sql, [&path, id]).unwrap();
    }
    tx.commit().unwrap();
    let says = |who: &str, text: &str, ago: i64| {
        let at: String = store
            .conn
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [format!("{} seconds", -ago)], |r| r.get(0))
            .unwrap();
        let id = format!("message:{who}{ago}");
        let tx = rusqlite::Transaction::new_unchecked(&store.conn, rusqlite::TransactionBehavior::Deferred).unwrap();
        put_node(&tx, &id, "message", who, text, &at).unwrap();
        put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
        tx.commit().unwrap();
    };
    let number = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", true).unwrap().0;
    let text = queued(&store, "b").unwrap().remove(0).text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
    says("user", &text, 60);
    says("assistant", "Committing now", 30);
    let open = [("session:a".to_string(), "Ready".to_string()), ("session:b".to_string(), "Ready".to_string())];
    store.note_states(&States { open: open.into(), ..States::default() }).unwrap();
    let heard = || {
        crate::tend(&store).unwrap();
        queued(&store, "a").unwrap().into_iter().map(|one| one.text).collect::<Vec<_>>()
    };

    // Its program wrote the final words when the turn ended, and the reader has not taken them in.
    std::fs::write(&transcript, "{}\n{\"final\": 1}\n").unwrap();
    assert!(heard().is_empty(), "nothing yet");
    says("assistant", "Committed, all tests pass", 11);
    let size = std::fs::metadata(&transcript).unwrap().len() as i64;
    store.conn.execute("UPDATE source SET size = ?1 WHERE session = 'b'", [size]).unwrap();
    let all = heard();
    assert!(
        all.len() == 1 && all[0].contains("Committed, all tests pass") && !all[0].contains("Committing now"),
        "{all:?}"
    );
    assert_eq!(heard().len(), 1, "once");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_answer_with_a_character_that_no_agent_takes_comes_back_without_it() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    for id in ["a", "b"] {
        put_node(&tx, &format!("session:{id}"), "session", id, "", "2026-01-01T00:00:00Z").unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        tx.execute(sql, [&format!("/x/{id}.jsonl"), id]).unwrap();
    }
    tx.commit().unwrap();
    let (number, _) = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", true).unwrap();
    store.conn.execute("UPDATE follow_up SET status = ?2 WHERE id = ?1", (number, "failed: do\0ne")).unwrap();
    let open = [("session:a".to_string(), "Ready".to_string())].into();
    store.note_states(&States { open, ..States::default() }).unwrap();
    report(&store).unwrap();
    assert!(queued(&store, "a").unwrap()[0].text.contains("Failed: done"));
}

/// With sessions of Claude Code, and `o` of OpenCode.
fn sessions(path: &Path, all: &[&str]) -> Store {
    let mut store = Store::open(path).unwrap();
    store.update_team(&["pc".into(), "sam".into()], &[]).unwrap();
    let tx = store.conn.transaction().unwrap();
    for id in all {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        let file = if *id == "o" { "opencode.db#o".into() } else { format!("/x/{id}.jsonl") };
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        tx.execute(sql, [&file, *id]).unwrap();
    }
    tx.commit().unwrap();
    store
}

#[test]
fn what_an_agent_writes_goes_into_the_running_turn_or_stands_first() {
    let store = sessions(Path::new(":memory:"), &["a", "b"]);
    let homes = Homes::default();
    let tell = |text: &str| tell(&store, &homes, Some("a"), "shop", "b", text, false).unwrap().0;
    let from = |id: &str, text: &str| {
        let peer = Peer { id: id.into(), name: id.into(), synced_at: String::new() };
        enqueue_from(&store, "b", &peer, text, &Choice::default()).unwrap()
    };
    let away = |id: &str| {
        from(id, &(signed("Follow-up", "Work x (session:x) on PC", "news").unwrap() + FOR_AGENT + "wrote this.)"))
    };
    let order =
        || queued(&store, "b").unwrap().iter().filter(|q| q.status == "waiting").map(|q| q.id).collect::<Vec<_>>();
    let live = |busy, joins, needs_you: Option<&str>| LiveSession {
        busy: Some(busy),
        joins,
        needs_you: needs_you.map(String::from),
        ..LiveSession::free(Agent::OpenCode, "b", "")
    };
    let goes = |live: LiveSession| {
        let went = std::cell::Cell::new(None);
        deliver_to(&store, &[live], |_, one| {
            went.set(Some((one.id, one.now)));
            Ok(())
        })
        .unwrap();
        went.get().inspect(|(id, _)| set_status(&store, "b", *id, "sent").unwrap())
    };

    let waits = enqueue(&store, "b", "later").unwrap();
    let (one, two, three) = (tell("one"), away("pc"), tell("three"));
    assert_eq!(order(), [one, two, three, waits], "before all others, in their own order");
    assert_eq!(goes(live(true, false, None)), None, "its agent cannot do that");
    assert_eq!(goes(live(true, true, Some("asks"))), None, "it waits for its person");
    let now = enqueue(&store, "b", "now").unwrap();
    send_now(&store, &Homes::default(), "b", now).unwrap();
    assert_eq!(goes(live(true, true, None)), Some((now, true)), "the person's own words first");
    assert_eq!(goes(live(true, true, None)), Some((one, true)));
    assert_eq!(goes(live(false, false, None)), Some((two, false)), "it was the first in the queue");
    turns::stops(&store.conn, "b", Why::Stopped).unwrap();
    assert_eq!(goes(live(true, true, None)), None, "only the person ends a pause");
    turns::go_on(&store.conn, "b").unwrap();
    assert_eq!(goes(live(true, true, None)), Some((three, true)));
    assert_eq!(goes(live(true, true, None)), None, "these words of the person wait");
    assert_eq!(goes(live(false, true, None)), Some((waits, false)));
}

#[test]
fn a_session_without_checks_takes_work_and_a_closed_one_is_not_opened_by_a_notice() {
    let dir = std::env::temp_dir().join(format!("agentmind-first-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = sessions(&dir.join("graph.db"), &["a", "b", "o"]);
    let homes = Homes { data: dir.clone(), codex: dir.clone(), opencode: dir.clone(), vscode: dir.clone() };
    tell(&store, &homes, Some("a"), "shop", "b", "one", false).unwrap();
    // Its person chose that after the words were written (issue 139).
    free::note(&dir, "b", true).unwrap();
    assert!(claude_next(&store, "b", true).unwrap().unwrap().contains("one"));

    let number = tell(&store, &homes, Some("o"), "shop", "a", "two", true).unwrap().0;
    store.conn.execute("UPDATE follow_up SET status = 'failed: no answer' WHERE id = ?1", [number]).unwrap();
    let open = [("session:o".to_string(), "Needs you".to_string())].into();
    store.note_states(&States { open, ..States::default() }).unwrap();
    crate::tend(&store).unwrap();
    assert_eq!(queued(&store, "o").unwrap().len(), 1, "it waits for the answer of the person");
    assert_eq!(deliver(&store, &homes, Agent::OpenCode).unwrap(), 0);
    assert_eq!(queued(&store, "o").unwrap()[0].status, "waiting", "the session was closed meanwhile");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_without_checks_hears_all_of_what_it_began_and_takes_work_in_its_own_mode() {
    use crate::exchange::tests::hears;
    let dir = std::env::temp_dir().join(format!("agentmind-began-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = sessions(&dir.join("graph.db"), &["a", "b", "c"]);
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    free::note(&dir, "a", true).unwrap();
    let (number, _) = tell(&store, &homes, Some("a"), "shop", "b", "Fix the test", true).unwrap();
    let key = format!("tell:{number}");
    crate::exchange::says(&store, "b", &key, crate::started::BEGUN).unwrap();
    let said = hears(&store, "a").unwrap();
    assert!(said.contains("Your person said yes.") && !said.contains("project  on"), "what AgentMind says: {said}");
    let unknown = crate::exchange::writer(&store, None, "", "tell:9", false).unwrap().1;
    assert!(unknown.starts_with("an agent session on "), "a session that is not read yet: {unknown}");
    crate::exchange::reply(&store, &homes, Some("b"), &key, "Which test?").unwrap();
    assert!(hears(&store, "a").unwrap().contains("Which test?"), "a question back");
    store.conn.execute("UPDATE follow_up SET status = 'failed: no answer' WHERE id = ?1", [number]).unwrap();
    let open = [("session:a".to_string(), "Working".to_string()), ("session:b".into(), "Ready".into())].into();
    store.note_states(&States { open, ..States::default() }).unwrap();
    crate::tend(&store).unwrap();
    assert!(hears(&store, "a").unwrap().contains(&format!("{key} (Work b, session:b) is over")), "the end");

    // Work of another session goes in, in the mode that the session has (issue 139). No agent raises one with checks.
    tell(&store, &homes, Some("c"), "shop", "a", "New work", true).unwrap();
    let next: serde_json::Value =
        serde_json::from_str(&crate::claude_next(&store, "a", true).unwrap().unwrap()).unwrap();
    assert!(next["text"].as_str().unwrap().contains("New work") && next["mode"].is_null(), "{next}");
    assert_eq!(next["asUser"], false, "it is marked as the words of an agent");
    let free = Choice { mode: Some("bypassPermissions".into()), ..Choice::default() };
    let raised = tell_with(&store, &homes, &Caller::plain(Some("c"), "shop"), "b", "Go", false, &free);
    assert_eq!(raised.unwrap_err().to_string(), crate::lead::NO_ROLE);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_account_at_its_limit_gets_no_work_and_the_other_agent_hears_until_when() {
    let dir = std::env::temp_dir().join(format!("agentmind-full-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let other = crate::accounts::add(&dir, Agent::Claude).unwrap();
    let homes = Homes { data: dir.clone(), ..Homes::default() };
    let mut store = sessions(Path::new(":memory:"), &["a", "b", "c"]);
    let theirs = other.folder.join("projects").join("w").join("c.jsonl");
    store.conn.execute("UPDATE source SET path = ?1 WHERE session = 'c'", [theirs.to_str().unwrap()]).unwrap();
    agentmind::usage::claude_limits(&mut store.conn, None, &["five_hour", "100", "-"].map(String::from)).unwrap();
    let tell = |to: &str| {
        tell(&store, &homes, Some("a"), "shop", to, "Round once", false).map(drop).map_err(|why| why.to_string())
    };

    let why = tell("b").unwrap_err();
    assert!(why.starts_with("Its account is at its limit until 2") && why.contains("Nothing was sent."), "{why}");
    assert!(queued(&store, "b").unwrap().is_empty());
    tell("c").expect("the other account has something left");

    // As with an agent that tells no limits and names no time.
    turns::stops(&store.conn, "c", Why::Credit).unwrap();
    let why = tell("c").unwrap_err();
    assert!(why.starts_with("Its account is at its limit, and its agent did not say until when."), "{why}");
    assert_eq!(queued(&store, "c").unwrap().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn two_sessions_that_answer_each_other_end_at_the_limit() {
    let homes = Homes::default();
    // Each is on a device of the same person, and each device counts what its own sessions told.
    let (here, there) = (sessions(Path::new(":memory:"), &["a"]), sessions(Path::new(":memory:"), &["b"]));
    for (store, id) in [(&here, "@1/b"), (&there, "@1/a")] {
        let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Other', '', '2026-01-01T00:00:00Z')";
        store.conn.execute(sql, [id]).unwrap();
    }
    let pc = Peer { id: "pc".into(), name: "PC".into(), synced_at: String::new() };
    let mut turns = 0;
    'all: loop {
        for (from, me, to, other, its) in [(&here, "a", "@1/b", &there, "b"), (&there, "b", "@1/a", &here, "a")] {
            let Ok((number, _)) = tell(from, &homes, Some(me), "shop", &format!("session:{to}"), "And you?", false)
            else {
                break 'all;
            };
            let text = queued(from, to).unwrap().into_iter().find(|q| q.id == number).unwrap().text;
            enqueue_from(other, its, &pc, &text, &Choice::default()).unwrap();
            let next = claude_next(other, its, true).unwrap().expect("it goes into the turn");
            let next: serde_json::Value = serde_json::from_str(&next).unwrap();
            crate::claude_done(other, next["id"].as_i64().unwrap(), "sent", "").unwrap();
            turns += 1;
        }
    }
    assert_eq!(turns, 20, "ten in an hour from each");
}

#[test]
fn work_that_joined_a_turn_is_not_ended_by_the_next_words_of_an_agent() {
    let store = sessions(Path::new(":memory:"), &["a", "b"]);
    let tell = |text: &str| tell(&store, &Homes::default(), Some("a"), "shop", "b", text, false).unwrap().0;
    let numbers = [tell("one"), tell("two")];
    for one in queued(&store, "b").unwrap() {
        store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [one.id]).unwrap();
        crate::tests::arrive(&store, "b", &one.text);
    }
    let open = [("session:b".to_string(), "Working".to_string())].into();
    store.note_states(&States { open, ..States::default() }).unwrap();
    for number in numbers {
        let says = store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
        assert!(says.contains("> state: Working\n"), "{says}");
    }
}

/// Made-up sessions that say nothing by themselves, for the three tests below.
fn told_sessions(all: &[&str]) -> Store {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    for id in all {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        tx.execute(sql, [&format!("/x/{id}.jsonl"), *id]).unwrap();
    }
    tx.commit().unwrap();
    store
}

/// Seconds ago, as the graph writes a time.
fn back_then(store: &Store, ago: i64) -> String {
    let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)";
    store.conn.query_row(sql, [format!("{} seconds", -ago)], |r| r.get(0)).unwrap()
}

fn said_in(store: &Store, session: &str, who: &str, text: &str, ago: i64) {
    let at = back_then(store, ago);
    let id = format!("message:{session}{who}{ago}{}", text.len());
    let tx = rusqlite::Transaction::new_unchecked(&store.conn, rusqlite::TransactionBehavior::Deferred).unwrap();
    put_node(&tx, &id, "message", who, text, &at).unwrap();
    put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
    tx.commit().unwrap();
}

/// Issue 116: words that AgentMind put into a running turn are no answer to the work, whoever wrote them.
#[test]
fn words_that_go_into_a_running_turn_end_no_work() {
    let store = told_sessions(&["a", "b"]);
    let says = |who: &str, text: &str, ago: i64| said_in(&store, "b", who, text, ago);
    // A row as `claim_now` leaves it: AgentMind handed these words into the turn that runs.
    let joined = |text: &str, ago: i64| {
        let sql = "INSERT INTO follow_up(session, text, status, now, claimed_at, at) VALUES ('b', ?1, 'given', 1, unixepoch('now', ?2), unixepoch())";
        store.conn.execute(sql, (text, format!("{} seconds", -ago))).unwrap();
    };
    let state = |number: i64| {
        let look = store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
        look.lines()
            .find_map(|line| line.strip_prefix("> state: ").map(String::from))
            .unwrap_or_else(|| panic!("{look}"))
    };
    let working = |busy: bool| {
        let there = if busy { "Working" } else { "Ready" };
        let open = [("session:a".into(), "Ready".into()), ("session:b".into(), there.into())];
        store.note_states(&States { open: open.into(), ..States::default() }).unwrap()
    };

    let number = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", true).unwrap().0;
    let given = queued(&store, "b").unwrap().remove(0).text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
    says("user", &given, 600);
    says("assistant", "Now I will read the tests", 500);
    working(true);
    assert_eq!(state(number), "Working", "the turn runs");

    // An agent writes into the running turn, and the session goes on with the same piece of work.
    let told = "Sent through AgentMind, not typed by this computer's user. Follow-up from \"Work c\": one more thing";
    joined(told, 400);
    says("user", told, 400);
    says("assistant", "Now I will extend the test", 300);
    assert_eq!(state(number), "Working", "words of an agent in the running turn are no answer");

    // The person's own Send now, in the same turn.
    joined("And look at the docs", 200);
    says("user", "And look at the docs", 200);
    says("assistant", "Now the docs", 100);
    assert_eq!(state(number), "Working", "Send now in the running turn is no answer");

    // Once it truly rests and says nothing for a while, only the time tells, and its own last words are the answer.
    working(false);
    let look = store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
    assert!(look.contains("> state: Answered: it seems done"), "{look}");
    assert!(look.contains("Now the docs") && !look.contains("Now I will read"), "its real last words: {look}");

    // What the person types by themselves, while nothing of AgentMind went into the turn, ends the work at once.
    says("user", "Forget it, do something else", 20);
    assert_eq!(state(number), "Answered", "its own words before that are its answer");

    // An agent that writes its ends down is read from those alone.
    let at = back_then(&store, 90);
    store.conn.execute("INSERT INTO turn_time VALUES ('session:b', ?1, 1000, 1)", [at]).unwrap();
    assert_eq!(state(number), "Answered", "its written end counts, not the words that went into the turn");
}

/// Issue 116: a true end stands, also when words go into a later turn of the same session. Such words are no sign about
/// the work that ended before them, so its end is noted once and told once.
#[test]
fn a_true_end_stands_when_words_join_a_later_turn_of_the_same_session() {
    let store = told_sessions(&["a", "b"]);
    let heard = || {
        crate::tend(&store).unwrap();
        queued(&store, "a").unwrap().into_iter().map(|one| one.text).collect::<Vec<_>>()
    };
    let open = |there: &str| {
        let open = [("session:a".into(), "Ready".into()), ("session:b".into(), there.into())];
        store.note_states(&States { open: open.into(), ..States::default() }).unwrap()
    };
    let number = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", true).unwrap().0;
    let given = queued(&store, "b").unwrap().remove(0).text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
    said_in(&store, "b", "user", &given, 3000);
    said_in(&store, "b", "assistant", "Done, all tests pass", 2900);
    let at = back_then(&store, 2890);
    store.conn.execute("INSERT INTO turn_time VALUES ('session:b', ?1, 1000, 1)", [at]).unwrap();
    open("Ready");

    let all = heard();
    assert!(all.len() == 1 && all[0].contains("Done, all tests pass"), "{all:?}");
    let noted: Option<String> =
        store.conn.query_row("SELECT ended FROM follow_up WHERE id = ?1", [number], |r| r.get(0)).unwrap();
    assert!(noted.as_deref().is_some_and(|note| note.starts_with("Answered\n")), "{noted:?}");

    // Later the same session works on something else, and words are put into that turn.
    let sql = "INSERT INTO follow_up(session, text, status, now, claimed_at, at) VALUES ('b', 'Other work', 'given', 1, unixepoch('now', '-200 seconds'), unixepoch())";
    store.conn.execute(sql, []).unwrap();
    said_in(&store, "b", "user", "Other work", 200);
    said_in(&store, "b", "assistant", "On the other work now", 100);
    open("Working");

    for round in 1..=4 {
        assert_eq!(heard().len(), 1, "round {round}: it hears of that end once, and the note stands");
    }
    let noted: Option<String> =
        store.conn.query_row("SELECT ended FROM follow_up WHERE id = ?1", [number], |r| r.get(0)).unwrap();
    assert!(noted.as_deref().is_some_and(|note| note.starts_with("Answered\n")), "{noted:?}");
}

/// Issue 116: words of an agent that were given to a session that rested begin a turn of their own, so the work before
/// them is over at once, however busy the session is with those new words.
#[test]
fn a_turn_that_another_agents_words_began_ends_the_work_before_it() {
    let store = told_sessions(&["a", "b", "c"]);
    let number = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", true).unwrap().0;
    let given = queued(&store, "b").unwrap().remove(0).text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
    said_in(&store, "b", "user", &given, 600);
    said_in(&store, "b", "assistant", "Done, all tests pass", 500);
    let at = back_then(&store, 490);
    store.conn.execute("INSERT INTO turn_time VALUES ('session:b', ?1, 1000, 1)", [at]).unwrap();

    // The next piece of work stood in the queue and began at once, because the session rested. It is no joined one.
    let second = tell(&store, &Homes::default(), Some("c"), "shop", "b", "And now the docs", true).unwrap().0;
    let next = queued(&store, "b").unwrap().into_iter().find(|one| one.id == second).unwrap().text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [second]).unwrap();
    said_in(&store, "b", "user", &next, 480);
    said_in(&store, "b", "assistant", "Reading the docs", 470);
    let open = [
        ("session:a".to_string(), "Ready".to_string()),
        ("session:b".to_string(), "Working".to_string()),
        ("session:c".to_string(), "Ready".to_string()),
    ];
    store.note_states(&States { open: open.into(), ..States::default() }).unwrap();

    let look = store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap();
    assert!(look.contains("> state: Answered"), "the first work is over at once: {look}");
    assert!(look.contains("Done, all tests pass") && !look.contains("Reading the docs"), "{look}");
    let second = store.read(&format!("tell:{second}"), None, "c", "agentmind").unwrap();
    assert!(second.contains("> state: Working"), "and the one that runs is working: {second}");
}

/// Issue 118: words of an agent are in no queue of the person, so their failure holds back nothing of theirs.
#[test]
fn a_failed_message_of_an_agent_stops_nothing_of_the_person() {
    let store = told_sessions(&["a", "b"]);
    tell(&store, &Homes::default(), Some("a"), "shop", "b", "Round once", false).unwrap();
    let mine = enqueue(&store, "b", "and test it").unwrap();
    // The words of an agent stand before those that wait, so they go first.
    let agents = crate::delivery::claim(&store, "b").unwrap().unwrap().id;
    set_status(&store, "b", agents, "failed: made up").unwrap();
    let next = crate::delivery::claim(&store, "b").unwrap().map(|one| one.id);
    assert_eq!(next, Some(mine), "the words of the person go on");
    assert!(!turns::paused(&store.conn).unwrap().contains_key("b"), "and nothing of theirs stands still");
}

/// Issue 119: what decides whether a finished task goes to the archive by itself.
#[test]
fn work_that_a_session_got_says_when_its_giver_had_the_end() {
    let store = told_sessions(&["a", "b"]);
    store.conn.execute_batch(crate::SCHEMA).unwrap();
    let work = |back: Option<i64>| {
        let sql = "INSERT INTO follow_up(session, text, told, status, back, at) VALUES ('b', '', 'session:a', 'sent', ?1, unixepoch() - 600)";
        store.conn.execute(sql, [back]).unwrap();
        let id = store.conn.last_insert_rowid();
        store.conn.execute("UPDATE follow_up SET mark = 'tell:' || id WHERE id = ?1", [id]).unwrap();
        said_in(&store, "b", "user", &format!("{NOT_TYPED}Task from \"Work a, tell:{id}\""), 500);
        id
    };
    let ends = |id: i64, state: &str, ago: i64| {
        let ended = format!("{state}\n{}\n", back_then(&store, ago));
        store.conn.execute("UPDATE follow_up SET ended = ?2 WHERE id = ?1", (id, ended)).unwrap();
    };
    let given = || store.work_given("b").unwrap().into_iter().map(|one| (one.state, one.handed)).collect::<Vec<_>>();
    let at = |ago: i64| store.conn.query_row("SELECT unixepoch() - ?1", [ago], |r| r.get::<_, i64>(0)).unwrap();

    assert!(given().is_empty());
    let quiet = work(Some(0));
    assert_eq!(given()[0].0, "Working");
    ends(quiet, "Answered", 400);
    assert_eq!(given(), [("Answered", Some(at(400)))], "it wanted no report");
    let heard = work(Some(1));
    ends(heard, "Answered", 300);
    assert_eq!(given()[1], ("Answered", None), "its report was not written yet");
    store.conn.execute("UPDATE follow_up SET back = NULL WHERE id = ?1", [heard]).unwrap();
    let report = "INSERT INTO follow_up(session, text, told, thread, mark, status, claimed_at, at) VALUES ('a', '', 'tell:1', 'tell:1', 'end of tell:1 (1)', ?1, unixepoch() - 200, unixepoch())";
    store.conn.execute(report, ["waiting"]).unwrap();
    assert_eq!(given()[1], ("Answered", None), "its report waits in the queue");
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE session = 'a'", []).unwrap();
    assert_eq!(given()[1], ("Answered", Some(at(200))), "both ends went in one message");
    let stopped = work(Some(0));
    ends(stopped, "Stopped", 100);
    assert_eq!(given()[2], ("Stopped", Some(at(100))));

    assert!(!store.said_since("session:a", at(200)).unwrap());
    said_in(&store, "a", "assistant", "Next", 50);
    assert!(store.said_since("session:a", at(200)).unwrap() && !store.said_since("session:a", at(10)).unwrap());
}

#[test]
fn only_words_of_a_person_make_a_session_theirs() {
    let dir = std::env::temp_dir().join(format!("agentmind-wrote-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("b.jsonl");
    let store = told_sessions(&[]);
    let sql =
        "INSERT INTO source(path, offset, session, cwd, title, custom_title, size) VALUES (?1, 0, 'b', '/w', '', 0, 4)";
    store.conn.execute(sql, [transcript.to_str().unwrap()]).unwrap();
    let tx = store.conn.unchecked_transaction().unwrap();
    put_node(&tx, "session:b", "session", "B", "", "2026-01-01T00:00:00Z").unwrap();
    tx.commit().unwrap();
    let wrote = || store.person_wrote("session:b").unwrap();

    assert_eq!(wrote(), None, "its transcript cannot be read");
    std::fs::write(&transcript, "made").unwrap();
    said_in(&store, "b", "user", &format!("{NOT_TYPED}Task from \"Work a\""), 50);
    assert_eq!(wrote(), Some(false));
    std::fs::write(&transcript, "made up").unwrap();
    assert_eq!(wrote(), None, "the reader has not taken in what it wrote last");
    store.conn.execute("UPDATE source SET size = 7", []).unwrap();
    said_in(&store, "b", "user", "Also the footer", 40);
    assert_eq!(wrote(), Some(true), "typed where it is open");
    store.conn.execute("DELETE FROM edge WHERE dst = 'session:b'", []).unwrap();
    assert_eq!(wrote(), Some(false));
    enqueue(&store, "b", "From the window").unwrap();
    assert_eq!(wrote(), Some(true), "written in AgentMind");
    std::fs::remove_dir_all(dir).unwrap();
}
