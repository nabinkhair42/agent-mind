use super::*;
use crate::delivery::deliver_to;
use crate::{
    LiveSession, Outcome, claude_done, claude_next, ended, enqueue_from, free, next_for, queued, remove, status_for,
    tell, tend, tried,
};
use agentmind::store::{States, put_node};
use serde_json::Value;
use std::path::Path;

/// Neither the session itself nor a copy has time to answer.
const NOW: Patience = Patience::new(Duration::ZERO, Duration::ZERO);

/// `a` and `b` are sessions of Claude Code, `c` is one of Codex and `k` one that takes no messages.
pub(crate) fn device(path: &Path, sessions: &[&str], other: &str, theirs: &[&str]) -> Store {
    let mut store = Store::open(path).unwrap();
    store.update_team(&[other.into(), "sam".into()], &[]).unwrap();
    let tx = store.conn.transaction().unwrap();
    for id in sessions {
        put_node(&tx, &format!("session:{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z").unwrap();
        let path = if *id == "c" { "/x/rollout-c.jsonl".into() } else { format!("/x/{id}.jsonl") };
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        tx.execute(sql, [&path, *id]).unwrap();
    }
    for id in theirs {
        put_node(&tx, &format!("session:@1/{id}"), "session", &format!("Work {id}"), "", "2026-01-01T00:00:00Z")
            .unwrap();
    }
    tx.commit().unwrap();
    store
}

fn open(store: &Store, states: &[(&str, &str)]) {
    let open = states.iter().map(|(id, state)| (format!("session:{id}"), state.to_string())).collect();
    store.note_states(&States { open, ..States::default() }).unwrap();
}

/// What the turn of a session of Claude Code gets at its next step.
pub(crate) fn hears(store: &Store, session: &str) -> Option<String> {
    let next: Value = serde_json::from_str(&claude_next(store, session, true).unwrap()?).unwrap();
    assert_eq!((&next["now"], &next["asUser"]), (&true.into(), &false.into()));
    claude_done(store, next["id"].as_i64().unwrap(), "sent", "").unwrap();
    Some(next["text"].as_str().unwrap().into())
}

/// The same for a session of Codex.
fn codex_hears(store: &Store) -> Option<String> {
    let live = LiveSession { busy: Some(true), joins: true, ..LiveSession::free(Agent::Codex, "c", "") };
    let got = std::cell::RefCell::new(None);
    let send = |_: &LiveSession, one: &crate::delivery::Claimed| {
        *got.borrow_mut() = Some(one.text.clone());
        Ok(())
    };
    deliver_to(store, &[live], send).unwrap();
    got.into_inner()
}

/// Takes all that waits for the other device there. Says why it was refused.
pub(crate) fn carry(from: &Store, me: &str, to: &Store, other: &str) -> Vec<String> {
    let mut refused = Vec::new();
    while let Some(next) = next_for(from, other).unwrap() {
        let sender = Peer { id: me.into(), name: me.into(), synced_at: String::new() };
        let outcome = match enqueue_from(to, &next.session, &sender, &next.text, &next.choice) {
            Ok(_) => Outcome::There,
            Err(why) => {
                refused.push(why.to_string());
                Outcome::Failed(why.to_string())
            }
        };
        tried(from, &next, &outcome).unwrap();
    }
    refused
}

#[test]
fn a_late_answer_comes_by_itself_and_both_can_ask_back() {
    let store = device(Path::new(":memory:"), &["a", "b", "c"], "pc", &[]);
    let homes = Homes::default();
    let ask = |to: &str, patience: &Patience| {
        ask_session(&store, &homes, &Caller::plain(Some("a"), ""), to, "Which port?", patience).unwrap()
    };
    let say = |me: &str, id: &str, words: &str| reply(&store, &homes, Some(me), id, words);
    // A closed one gets no question.
    open(&store, &[("a", "Working")]);
    let closed = ask("c", &NOW);
    assert!(!closed.contains("ask:") && queued(&store, "c").unwrap().is_empty(), "{closed}");

    open(&store, &[("a", "Working"), ("c", "Working")]);
    let first = ask("c", &NOW);
    assert!(
        first.contains("The session itself did not answer")
            && first.contains("comes by itself as a message under ask:1"),
        "{first}"
    );
    let question = codex_hears(&store).unwrap();
    assert!(question.contains(", ask:1\"") && question.contains("reply ask:1 \"<words>\"`"), "{question}");
    assert_eq!(store.exchange("ask:1").unwrap().unwrap().state, "Taken");

    // Codex answers late, Claude asks back, and both write at the same time.
    say("c", "ask:1", "8080, password=zebrafish1").unwrap();
    let answer = hears(&store, "a").unwrap();
    assert!(
        answer.contains("Work c (session:c)")
            && answer.contains("answers ask:1 (2)\"")
            && !answer.contains("zebrafish1"),
        "{answer}"
    );
    assert_eq!(hears(&store, "a"), None, "once");
    say("a", "ask:1", "Also in the tests?").unwrap();
    say("c", "ask:1", "And the host is local").unwrap();
    assert!(codex_hears(&store).unwrap().contains("goes on with ask:1 (3)\""));
    assert!(hears(&store, "a").unwrap().contains("answers ask:1 (4)\""));

    // Nobody else writes in it, and a number that nobody gave is no exchange.
    for (me, id) in [("b", "ask:1"), ("a", "ask:9"), ("a", "tell:1"), ("a", "soon")] {
        assert!(say(me, id, "Me too").unwrap_err().to_string().contains("Nothing was sent"), "{me} {id}");
    }
    assert!(reply(&store, &homes, None, "ask:1", "x").unwrap_err().to_string().contains("which session you are"));

    let one = store.exchanges(Some("a")).unwrap().remove(0);
    assert_eq!((one.id.as_str(), one.question, one.state.as_str(), one.open), ("ask:1", true, "Answered", true));
    assert_eq!(
        (one.began.title.as_str(), one.other.title.as_str(), one.other.agent),
        ("Work a", "Work c", Some(Agent::Codex))
    );
    assert_eq!(one.said.iter().map(|said| said.first).collect::<Vec<_>>(), [true, false, true, false]);
    assert_eq!((store.exchanges(None).unwrap().len(), store.exchanges(Some("b")).unwrap().len()), (1, 0));
    // The conversation has the words that the queue forgot.
    crate::tests::arrive(&store, "a", &answer);
    let said = store.read("ask:1", None, "a", "agentmind").unwrap();
    assert!(
        said.contains("> state: Answered")
            && said.contains(">   8080, password=[secret")
            && said.contains("reply ask:1"),
        "{said}"
    );

    // A day after the last message it is over, and at twenty messages.
    store.conn.execute("UPDATE follow_up SET at = at - 86401", []).unwrap();
    assert!(say("a", "ask:1", "Still?").unwrap_err().to_string().contains("it is over"));
    store.conn.execute("UPDATE follow_up SET at = at + 86401", []).unwrap();
    for _ in 4..20 {
        say("c", "ask:1", "More").unwrap();
    }
    assert!(say("a", "ask:1", "Stop").unwrap_err().to_string().contains("20 messages"));
}

#[test]
fn an_answer_in_time_is_what_the_command_prints_and_nothing_else_comes() {
    let folder = std::env::temp_dir().join(format!("agentmind-exchange-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("graph.db");
    let store = device(&path, &["a", "b"], "pc", &[]);
    open(&store, &[("a", "Working"), ("b", "Ready")]);
    let homes = Homes { data: folder.clone(), ..Homes::default() };
    let (there, own) = (path.clone(), homes.clone());
    let other = std::thread::spawn(move || {
        let store = Store::open(&there).unwrap();
        while hears(&store, "b").is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        reply(&store, &own, Some("b"), "ask:1", "8080").unwrap();
        // The turn that runs the command does not get it.
        claude_next(&store, "a", true).unwrap()
    });
    let patience = Patience::new(Duration::from_secs(20), Duration::from_secs(20));
    let said = ask_session(&store, &homes, &Caller::plain(Some("a"), ""), "b", "Which port?", &patience).unwrap();
    assert!(
        said.contains("session:b itself answers ask:1:") && said.contains("> 8080") && !said.contains("copy"),
        "{said}"
    );
    assert_eq!(other.join().unwrap(), None);
    assert_eq!((hears(&store, "a"), queued(&store, "a").unwrap().len()), (None, 0));
    assert_eq!(store.exchange("ask:1").unwrap().unwrap().said[1].words, "8080");

    // Two sessions that work without checks ask, tell and reply each other in both directions (issue 139).
    free::note(&folder, "a", true).unwrap();
    free::note(&folder, "b", true).unwrap();
    let said = ask_session(&store, &homes, &Caller::plain(Some("a"), ""), "b", "And the host?", &NOW).unwrap();
    assert!(said.contains("comes by itself as a message under ask:3"), "{said}");
    assert!(hears(&store, "b").unwrap().contains("And the host?"));
    reply(&store, &homes, Some("b"), "ask:3", "Local").unwrap();
    assert!(hears(&store, "a").unwrap().contains("Local"));
    reply(&store, &homes, Some("a"), "ask:3", "And the user?").unwrap();
    assert!(hears(&store, "b").unwrap().contains("And the user?"));
    for (me, other) in [("a", "b"), ("b", "a")] {
        let (number, _) = tell(&store, &homes, Some(me), "shop", other, "Push it", true).unwrap();
        let work = hears(&store, other).unwrap();
        assert!(work.contains("Push it") && work.contains("no person typed it"), "{work}");
        reply(&store, &homes, Some(other), &format!("tell:{number}"), "Pushed").unwrap();
        assert!(hears(&store, me).unwrap().contains("Pushed"));
    }
    open(&store, &[("a", "Working"), ("b", "Working")]);
    let said = ask_session(&store, &homes, &Caller::plain(Some("b"), ""), "a", "Which branch?", &NOW).unwrap();
    assert!(said.contains("comes by itself as a message under ask:"), "{said}");
    assert!(hears(&store, "a").unwrap().contains("Which branch?"));
    drop(store);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn work_on_another_device_says_how_it_goes_and_when_it_is_done() {
    let homes = Homes::default();
    let mac = device(Path::new(":memory:"), &["a", "b"], "pc", &["c"]);
    let pc = device(Path::new(":memory:"), &["c"], "mac", &["a", "b"]);
    open(&mac, &[("a", "Working"), ("b", "Working"), ("@1/c", "Working")]);
    open(&pc, &[("c", "Working"), ("@1/a", "Working")]);
    // Both devices have a number 1.
    tell(&pc, &homes, Some("c"), "shop", "session:@1/b", "Look at the docs", false).unwrap();
    assert!(carry(&pc, "pc", &mac, "mac").is_empty());
    let (number, _) = tell(&mac, &homes, Some("a"), "shop", "session:@1/c", "Push it", true).unwrap();
    assert_eq!(number, 2);
    assert!(carry(&mac, "mac", &pc, "pc").is_empty());
    let state = |store: &Store, key: &str| store.exchange(key).unwrap().unwrap().state;
    assert_eq!((state(&mac, "tell:2"), state(&pc, "tell:2@mac")), ("Waiting".into(), "Waiting".into()));
    let work = codex_hears(&pc).unwrap();
    assert!(work.contains(", tell:2\"") && work.contains("reply tell:2"), "{work}");
    assert_eq!(state(&pc, "tell:2@mac"), "Taken");

    // It asks back and gets its answer, each in the turn that runs.
    reply(&pc, &homes, Some("c"), "tell:2", "Which branch?").unwrap();
    assert!(carry(&pc, "pc", &mac, "mac").is_empty());
    assert!(hears(&mac, "a").unwrap().contains("answers tell:2 (2)\""));
    reply(&mac, &homes, Some("a"), "tell:2", "main").unwrap();
    assert!(carry(&mac, "mac", &pc, "pc").is_empty());
    assert!(codex_hears(&pc).unwrap().contains("goes on with tell:2 (3)\""));
    reply(&pc, &homes, Some("c"), "tell:2", "Pushed, it deploys").unwrap();
    assert!(carry(&pc, "pc", &mac, "mac").is_empty());
    assert!(hears(&mac, "a").unwrap().contains("Pushed, it deploys"));
    for (store, key) in [(&mac, "tell:2"), (&pc, "tell:2@mac")] {
        let one = store.exchange(key).unwrap().unwrap();
        assert_eq!((one.id.as_str(), one.open, one.said.len()), ("tell:2", true, 4));
        assert_eq!(
            (one.began.computer.is_some(), one.other.computer.is_some()),
            (key.contains('@'), !key.contains('@'))
        );
    }

    // One notice at the end, for all that was said.
    let last = mac
        .conn
        .query_row(
            "SELECT request FROM follow_up WHERE id = (SELECT max(id) FROM follow_up WHERE computer IS NOT NULL)",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    ended(&mac, "pc", &last, "failed: The model broke.").unwrap();
    for _ in 0..2 {
        tend(&mac).unwrap();
    }
    let end = hears(&mac, "a").unwrap();
    assert!(end.contains(") is over: Failed") && end.contains("end of tell:2 ("), "{end}");
    assert_eq!(hears(&mac, "a"), None);

    // Somebody else there, and a teammate, cannot write in it.
    let false_name = |mark: &str| format!("Work z (session:z) in the project shop on PC, {mark}");
    let say = |sender: &str, name: &str| {
        let sender = Peer { id: sender.into(), name: sender.into(), synced_at: String::new() };
        enqueue_from(&mac, "a", &sender, &signed("Follow-up", name, "x").unwrap(), &Choice::default())
    };
    assert!(say("pc", &false_name("answers tell:2 (9)")).unwrap_err().to_string().contains("Only the two sessions"));
    assert!(say("sam", "Work c (session:c) on PC, answers tell:2 (9)").is_err());
    assert!(say("pc", "Work c (session:c) on PC, goes on with tell:7 (2)").is_err());
}

#[test]
fn an_answer_waits_for_a_closed_session_and_a_question_that_was_removed_takes_none() {
    let dir = std::env::temp_dir().join(format!("agentmind-reopened-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = device(&dir.join("graph.db"), &["a", "b"], "pc", &[]);
    store.conn.execute("UPDATE source SET path = 'opencode.db#a' WHERE session = 'a'", []).unwrap();
    let homes = Homes { data: dir.clone(), codex: dir.clone(), opencode: dir.clone(), vscode: dir.clone() };
    open(&store, &[("a", "Working"), ("b", "Working")]);
    ask_session(&store, &homes, &Caller::plain(Some("a"), ""), "b", "Which port?", &NOW).unwrap();
    assert!(store.awaits("a").unwrap(), "its program stays open for the answer");
    hears(&store, "b").unwrap();
    open(&store, &[("b", "Working")]);
    let sent = reply(&store, &homes, Some("b"), "ask:1", "8080").unwrap();
    assert!(sent.contains("not open"), "{sent}");
    assert_eq!(crate::deliver(&store, &homes, Agent::OpenCode).unwrap(), 0, "it starts no session");
    let live = LiveSession { busy: Some(true), joins: true, ..LiveSession::free(Agent::OpenCode, "a", "") };
    assert_eq!(deliver_to(&store, &[live], |_, _| Ok(())).unwrap(), 1, "opened again");

    open(&store, &[("a", "Working"), ("b", "Needs you")]);
    ask_session(&store, &homes, &Caller::plain(Some("a"), ""), "b", "And the host?", &NOW).unwrap();
    let id = queued(&store, "b").unwrap().iter().find(|one| one.status == "waiting" && !one.sending).unwrap().id;
    remove(&store, "b", id).unwrap();
    assert!(reply(&store, &homes, Some("a"), &format!("ask:{id}"), "Hello?").is_err());
    assert_eq!(status_for(&store, id, "pc").unwrap(), None);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

mod window;
