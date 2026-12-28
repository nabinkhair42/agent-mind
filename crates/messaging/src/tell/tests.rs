use super::*;
use crate::{awaited, claude_next, from_teammates, queued, remove, reword, send_again, send_now, set_status};
use agentmind::store::{States, put_edge, put_node};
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
    assert!(one.text.ends_with(BY_AGENT), "{}", one.text);
    assert!(claude_next(&store, "b", false).unwrap().is_none(), "only the person ends a pause");
    assert!(send_now(&store, "b", one.id).is_err(), "it never goes into a running turn");
    assert!(reword(&store, "b", one.id, &one.text, "mine now", false).is_err());
    turns::go_on(&store.conn, "b").unwrap();
    let next = claude_next(&store, "b", false).unwrap().unwrap();
    assert!(next.contains(r#""asUser":false"#), "{next}");
    set_status(&store, "b", one.id, "failed: no answer").unwrap();
    let again = send_again(&store, "b", one.id).unwrap();
    assert!(queued(&store, "b").unwrap().iter().any(|q| q.id == again && q.theirs));
    remove(&store, "b", again).unwrap();

    // For another computer it goes the way of all follow-ups. A name does where only one session has it.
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
    // Its agent takes it as it stands in the queue.
    let goes = |session: &str, number: i64, ago: i64| {
        let text = queued(&store.borrow(), session).unwrap().into_iter().find(|q| q.id == number).unwrap().text;
        store.borrow().conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
        says(session, "user", &text, ago);
    };

    let one = tell("b");
    is(one, "Waiting: AgentMind does not run here");
    for (state, why) in [
        ("Working", "after the turn that runs"),
        ("Needs you", "after its person has answered"),
        ("Ready", "it begins now"),
    ] {
        open(&[("b", state)], &[]);
        is(one, &format!("Waiting: it begins {}", why.trim_start_matches("it begins ")));
    }
    open(&[], &[]);
    assert!(
        is(tell("b"), "Waiting: AgentMind starts the finished session again for it, and after 1 before it")
            .contains("Go on with your own work")
    );
    turns::stops(&store.borrow().conn, "b", Why::Stopped).unwrap();
    is(one, "Waiting: its person stopped it");
    store.borrow().conn.execute("DELETE FROM turn", []).unwrap();

    // The turn with it: what it said last is the result, and later words change nothing.
    goes("b", one, 400);
    open(&[("b", "Working")], &[]);
    assert!(is(one, "Working\n").contains("> began: 6 minutes ago"));
    open(&[("b", "Needs you")], &[]);
    is(one, "Needs its person: Wants to run ls\n");
    says("b", "assistant", "I look.", 390);
    says("b", "assistant", "Done, password=zebrafish1", 380);
    open(&[("b", "Ready")], &[]);
    let done = is(one, "Answered\n");
    assert!(
        done.contains("> it said last:\n>   Done, password=[secret")
            && !done.contains("I look.")
            && done.contains("It is over."),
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

    // A stop stays one, also when the session goes on.
    let stopped = tell("c");
    goes("c", stopped, 5);
    turns::stops(&store.borrow().conn, "c", Why::Stopped).unwrap();
    crate::tend(&store.borrow()).unwrap();
    store.borrow().conn.execute("DELETE FROM turn", []).unwrap();
    says("c", "user", "Go on", -3);
    says("c", "assistant", "All is well", -4);
    assert!(!is(stopped, "Stopped: its person stopped it\n").contains("All is well"));

    // One that failed goes on under its number when its person sends it again.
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
        .execute("UPDATE follow_up SET status = 'failed: ' || ?2 WHERE id = ?1", (refused, KEPT))
        .unwrap();
    is(refused, "Refused: This session works without checks");

    // Where the agent writes down the end of a turn, that decides, and not what it said until now.
    let exact = tell("d");
    goes("d", exact, 300);
    says("d", "assistant", "First the tests", 290);
    open(&[("d", "Working")], &[]);
    is(exact, "Working\n");
    says("d", "assistant", "Both work", 200);
    store.borrow().conn.execute("INSERT INTO turn_time VALUES ('session:d', ?1, 100000, 1)", [now(199)]).unwrap();
    assert!(is(exact, "Answered\n").contains(">   Both work\n"));

    // On another device.
    let away = tell("theirs");
    is(away, "Waiting: it is on its way");
    open(&[], &["@1"]);
    is(away, "Waiting: its device is offline");
    goes("@1/t", away, 300);
    is(away, "Working: as far as known");
    says("@1/t", "assistant", "Looks good", 200);
    open(&[], &[]);
    assert!(is(away, "Answered\n").contains(">   Looks good\n"));

    // A finished session that can never go on takes none.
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
    for state in [&[("a", "Working")][..], &[("a", "Needs you")], &[]] {
        open(state);
        assert!(heard().is_empty(), "it disturbs no turn, and opens no session: {state:?}");
    }
    open(&[("a", "Ready")]);
    let text = heard().remove(0);
    let begins = format!("Work b (session:b)\". Everything below is from them.\n\ntell:{asked} is over: Failed.");
    assert!(
        text.contains(&begins) && text.contains("> state: Failed: no answer") && text.ends_with(BY_AGENT),
        "{text}"
    );
    assert!(claude_next(&store, "a", false).unwrap().unwrap().contains(r#""asUser":false"#), "no person wrote it");
    assert_eq!(heard().len(), 1, "once");
    assert!(!store.awaits("a").unwrap());
    store.conn.execute("DELETE FROM follow_up WHERE session = 'a'", []).unwrap();

    // Work on another device comes back the same way.
    let away = tell(Some("a"), "session:@1/t", true);
    ends(away, "That computer was removed from the team, so this was not sent.");
    assert!(heard()[0].contains("Work @1/t (session:@1/t)"));
    store.conn.execute("DELETE FROM follow_up WHERE session = 'a'", []).unwrap();

    // Nobody asked for these, nobody knows who did, or it looked already.
    let (silent, unknown, looked) = (tell(Some("a"), "c", false), tell(None, "c", true), tell(Some("a"), "c", true));
    assert!(store.tell_begins(silent, "agentmind").unwrap().contains("Nothing comes back by itself."));
    assert!(store.tell_begins(unknown, "agentmind").unwrap().contains("Nothing comes back by itself."));
    for number in [silent, unknown, looked] {
        ends(number, "no answer");
    }
    store.read(&format!("tell:{looked}"), None, "a", "agentmind").unwrap();
    assert!(heard().is_empty());

    // After twelve hours it hears how far the work is, and where to look when there is no credit for an answer.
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
