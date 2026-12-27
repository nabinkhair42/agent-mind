use super::*;
use crate::delivery::{claim, set_status};
use crate::silent::QUIET;
use crate::{Does, enqueue, no_answer, queued, remove, send_again, tell_silent};
use agentmind::turns::{self, Why};

fn memory() -> Store {
    let store = Store::open(Path::new(":memory:")).unwrap();
    store.conn.execute_batch(SCHEMA).unwrap();
    store
}

/// A session of Codex here.
fn session(store: &Store, id: &str) {
    let source = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/x/rollout-' || ?1 || '.jsonl', 0, ?1, '/x', '', 0)";
    store.conn.execute(source, [id]).unwrap();
    store
        .conn
        .execute("INSERT INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', ?1, '', '')", [id])
        .unwrap();
}

/// What the reader finds: somebody said this so many seconds ago.
fn said(store: &Store, session: &str, who: &str, text: &str, ago: i64) {
    let at: String = store
        .conn
        .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', -?1 || ' seconds')", [ago], |r| r.get(0))
        .unwrap();
    let id = format!("message:{session}/{who}/{ago}");
    let does = |sql: &str, with: &[&str]| store.conn.execute(sql, rusqlite::params_from_iter(with)).unwrap();
    does("INSERT INTO node(id, kind, label, body, at) VALUES (?1, 'message', ?2, ?3, ?4)", &[&id, who, text, &at]);
    does("INSERT INTO edge(src, rel, dst, at) VALUES (?1, 'said_in', 'session:' || ?2, ?3)", &[&id, session, &at]);
    does("UPDATE node SET at = ?2 WHERE id = 'session:' || ?1", &[session, &at]);
}

fn whats(store: &Store, session: &str) -> Vec<What> {
    events(store, Some(session), 0).unwrap().iter().rev().map(|event| event.what).collect()
}

#[test]
fn the_log_says_what_became_of_a_message_and_never_its_words() {
    let store = memory();
    session(&store, "a");
    enqueue(&store, "a", "my own words").unwrap();
    let taken = claim(&store, "a").unwrap().unwrap();
    set_status(&store, "a", taken.id, "given").unwrap();
    set_status(&store, "a", taken.id, "sent").unwrap();
    said(&store, "a", "assistant", "from before", 60);
    note_answers(&store, |_| true).unwrap();
    use What::*;
    assert_eq!(whats(&store, "a"), [Queued, Handed, Arrived], "an older answer is none");
    said(&store, "a", "assistant", "an answer", -1);
    note_answers(&store, |_| true).unwrap();
    note_answers(&store, |_| true).unwrap();
    assert_eq!(whats(&store, "a").last(), Some(&FirstAnswer));
    note_answers(&store, |_| false).unwrap();
    note_answers(&store, |_| false).unwrap();
    enqueue(&store, "a", "more").unwrap();
    let taken = claim(&store, "a").unwrap().unwrap();
    set_status(&store, "a", taken.id, "failed: no room in /Users/sam/shop for sam@example.com").unwrap();
    let mut all = whats(&store, "a");
    all.sort_by_key(|what| ALL.iter().position(|(one, ..)| one == what));
    assert_eq!(all, [Queued, Queued, Handed, Handed, Arrived, FirstAnswer, Answered, NotDelivered]);

    let table: String =
        store.conn.query_row("SELECT group_concat(what || why || way) FROM event", [], |r| r.get(0)).unwrap();
    assert!(!table.contains("words") && !table.contains("sam"), "{table}");
    let failed = events(&store, None, 0).unwrap().into_iter().find(|event| event.what.is_problem()).unwrap();
    assert_eq!((failed.says(), failed.way.as_str()), ("Message not delivered".into(), "a program of AgentMind"));
    assert_eq!(failed.why, "no room in [path] for [address]");
}

#[test]
fn an_error_keeps_its_sense_without_what_it_names() {
    for (why, kept) in [
        ("Change its model with /model, or type\n!", "Change its model with /model, or type !"),
        ("open \"/tmp/a b\": denied", "[path] b\": denied"),
        (r"C:\Users\sam is gone", "[path] is gone"),
        ("account 0f3c9a7e-1111-4222-8333-944455556666 (org)", "account [id] (org)"),
        ("invalidconfigurationvalue in 2.1.341", "invalidconfigurationvalue in 2.1.341"),
    ] {
        let plain = plain(why);
        assert!(plain == kept || plain == kept.replacen("[path]", "open [path]", 1), "{plain}");
    }
}

#[test]
fn every_event_has_a_name_and_old_ones_go() {
    let store = memory();
    for (what, ..) in ALL {
        note_of(&store.conn, Some(Agent::Claude), "a", what, "");
    }
    let all = events(&store, None, 0).unwrap();
    assert_eq!(all.len(), ALL.len());
    assert!(all.iter().all(|event| !event.says().is_empty() && !event.says().contains('{')));
    assert_eq!(all.last().unwrap().at.len(), "2026-01-31 14:05:09".len());
    let nobody = Event { agent: None, what: What::Broke, ..all[0].clone() };
    assert_eq!(nobody.says(), "The agent stopped with an error");
    assert_eq!(nobody.line(Some("Shop")), "Shop: the agent stopped with an error");
    let silent = Event { agent: Some(Agent::Claude), what: What::NoAnswer, ..nobody.clone() };
    assert_eq!(silent.line(Some("Shop")), "Shop: Claude took a message and never answered");
    let handed = Event { what: What::Handed, ..silent };
    assert_eq!(handed.line(Some("Shop")), "Shop: message handed to Claude");
    store.conn.execute("UPDATE event SET at = at - 15 * 86400 WHERE id < 10", []).unwrap();
    tend(&store).unwrap();
    assert_eq!(events(&store, None, 0).unwrap().len(), ALL.len() - 9);
    note(&store.conn, "a", What::Queued, "");
    store.conn.execute("UPDATE event SET id = ?1 WHERE id = (SELECT max(id) FROM event)", [MOST + 20]).unwrap();
    tend(&store).unwrap();
    assert_eq!(events(&store, None, 0).unwrap().len(), ALL.len() - 19);
}

#[test]
fn a_stop_and_a_limit_that_only_the_transcript_shows_are_noted_once() {
    let store = memory();
    for (id, why) in [("a", Why::Credit), ("b", Why::Stopped), ("c", Why::Error)] {
        turns::stops(&store.conn, id, why).unwrap();
    }
    tend(&store).unwrap();
    tend(&store).unwrap();
    assert_eq!(
        [whats(&store, "a"), whats(&store, "b"), whats(&store, "c")],
        [[What::Limit], [What::Stopped], [What::Broke]]
    );
}

#[test]
fn a_message_without_an_answer_comes_back_with_a_reason() {
    let store = memory();
    let quiet = QUIET + 60;
    let silent = |id: &str| {
        queued(&store, id).unwrap().into_iter().filter(|f| no_answer(&f.status)).map(|f| f.text).collect::<Vec<_>>()
    };
    let look = |does: Does| tell_silent(&store, true, |_| does).unwrap();
    for id in ["a", "answered", "new", "stopped", "secret", "closed", "ours"] {
        session(&store, id);
        said(&store, id, "assistant", "before", quiet + 60);
    }
    said(&store, "a", "user", "hello", quiet);
    said(&store, "answered", "user", "hello", quiet);
    said(&store, "answered", "assistant", "hi", quiet - 5);
    said(&store, "new", "user", "hello", 20);
    said(&store, "stopped", "user", "hello", quiet);
    turns::stops(&store.conn, "stopped", Why::Stopped).unwrap();
    said(&store, "secret", "user", "use [secret removed: API key]", quiet);
    for does in [Does::Works, Does::Unknown] {
        look(does);
        assert!(silent("a").is_empty(), "{does:?}");
    }
    look(Does::Rests);
    assert_eq!(silent("a"), ["hello"]);
    assert_eq!(silent("secret"), ["Continue"], "the words are not whole");
    for id in ["answered", "new", "stopped"] {
        assert!(silent(id).is_empty(), "{id}");
    }
    assert_eq!(whats(&store, "a"), [What::NoAnswer]);
    // Closed by its person, or without one.
    said(&store, "closed", "user", "hello", quiet);
    said(&store, "ours", "user", "hello", quiet);
    note(&store.conn, "ours", What::Started, "");
    store.conn.execute("UPDATE event SET at = at - 360 WHERE session = 'ours'", []).unwrap();
    look(Does::Closed);
    assert_eq!([silent("closed").len(), silent("ours").len()], [0, 1]);

    // Taken out, it stays out. Sent again, the first one is over.
    let id = queued(&store, "secret").unwrap()[0].id;
    remove(&store, "secret", id).unwrap();
    look(Does::Rests);
    assert!(silent("secret").is_empty());
    send_again(&store, "a", queued(&store, "a").unwrap()[0].id).unwrap();
    assert_eq!(claim(&store, "a").unwrap().unwrap().text, "hello");
    // The agent answered after all.
    said(&store, "ours", "assistant", "late", 1);
    look(Does::Rests);
    assert!(silent("ours").is_empty());
}

#[test]
fn an_error_after_words_of_agentmind_is_told_with_its_reason() {
    let store = memory();
    for id in ["ours", "theirs", "went_on"] {
        session(&store, id);
        said(&store, id, "user", "hello", 20);
        turns::stops(&store.conn, id, Why::Error).unwrap();
    }
    ["ours", "went_on"].iter().for_each(|id| note(&store.conn, id, What::Started, ""));
    turns::go_on(&store.conn, "went_on").unwrap();
    store.conn.execute("UPDATE turn SET said = 'The model broke.'", []).unwrap();
    (0..2).for_each(|_| tell_silent(&store, true, |_| Does::Rests).unwrap());
    let all = |id: &str| queued(&store, id).unwrap().into_iter().map(|f| (f.text, f.status)).collect::<Vec<_>>();
    let told = ("Continue".to_string(), "failed: It stopped with an error. The model broke.".to_string());
    assert_eq!([all("ours"), all("theirs"), all("went_on")], [vec![told.clone()], vec![], vec![]]);
    // The same again after "Send again".
    send_again(&store, "ours", queued(&store, "ours").unwrap()[0].id).unwrap();
    store.conn.execute("UPDATE follow_up SET at = at - 60", []).unwrap();
    let id = claim(&store, "ours").unwrap().unwrap().id;
    set_status(&store, "ours", id, "sent").unwrap();
    said(&store, "ours", "user", "Continue", 0);
    turns::stops(&store.conn, "ours", Why::Error).unwrap();
    store.conn.execute("UPDATE turn SET said = 'The model broke.' WHERE session = 'ours'", []).unwrap();
    tell_silent(&store, true, |_| Does::Rests).unwrap();
    assert_eq!(all("ours").last(), Some(&told));
}

#[test]
fn a_report_names_no_session_and_no_device() {
    let mut store = memory();
    store.update_team(&["ben".into()], &[]).unwrap();
    store.conn.execute("INSERT INTO meta VALUES ('name:ben', 'Ben''s Mac')", []).unwrap();
    session(&store, "secret-id");
    note(&store.conn, "secret-id", What::NotDelivered, "Ben's Mac is offline.");
    note(&store.conn, "secret-id", What::Broke, "");
    let report = report(&store).unwrap();
    assert!(
        report.contains("session 1 (a program of AgentMind): Message not delivered: [device] is offline."),
        "{report}"
    );
    assert!(report.ends_with("session 1 (a program of AgentMind): Codex stopped with an error\n"), "{report}");
    assert!(!report.contains("secret-id") && !report.contains("Ben"), "{report}");
}
