use super::*;
use crate::graph::{Starter, Waits};

fn done() -> (Session, Facts) {
    let started_by = Some(Starter { id: "session:room".into(), title: "Room".into() });
    let session = Session { id: "session:task".into(), state: State::Ready, started_by, ..Session::default() };
    let given = Given { state: "Answered", guessed: false, handed: Some(100), by: "session:room".into() };
    (session, Facts { given: vec![given], wrote: Some(false), ..Facts::default() })
}

#[test]
fn a_finished_task_goes_and_every_reason_keeps_one() {
    let (session, facts) = done();
    assert_eq!(stays(&session, &facts), None);
    assert_eq!(stays(&Session { state: State::Closed, ..session.clone() }, &facts), None, "its program ended");

    type Change = fn(&mut Session, &mut Facts);
    let cases: [(&str, Change); 18] = [
        ("its own device decides", |s, _| s.computer = Some("@1".into())),
        ("no session began it", |s, _| s.started_by = None),
        ("it does not rest", |s, _| s.state = State::Working),
        ("it does not rest", |s, _| s.state = State::Unknown),
        ("it does not rest", |s, _| s.state = State::Limit),
        ("it does not rest", |s, _| s.failed = Some("broke".into())),
        ("it does not rest", |s, _| s.agents_working = 1),
        ("it does not rest", |s, _| s.paused = Some(crate::graph::Paused::Stopped)),
        ("something of it goes on", |_, f| f.queued = true),
        ("something of it goes on", |s, _| s.behind = vec!["tests".into()]),
        ("something of it goes on", |s, _| s.waits = Some(Waits::For("session:other".into()))),
        ("something of it goes on", |_, f| f.awaits = true),
        ("not all of its work was answered", |_, f| f.given.clear()),
        ("not all of its work was answered", |_, f| f.given[0].state = "Stopped"),
        ("the one that gave it did not have the end yet", |_, f| f.given[0].handed = None),
        ("its person wrote in it, or that cannot be read now", |_, f| f.wrote = Some(true)),
        ("its person wrote in it, or that cannot be read now", |_, f| f.wrote = None),
        ("it is pinned", |_, f| f.pinned = true),
    ];
    for (why, change) in cases {
        let (mut session, mut facts) = done();
        change(&mut session, &mut facts);
        assert_eq!(stays(&session, &facts), Some(why));
    }
}

#[test]
fn the_time_begins_anew_after_a_break_or_a_new_line() {
    let clock = std::cell::RefCell::new(Clock::default());
    let long = |now: i64, last: i64| held_long(&mut clock.borrow_mut(), "session:task", (now, last, 600));
    let looks = |from: i64, to: i64, last: i64| (from..=to).step_by(60).map(|now| long(now, last)).collect::<Vec<_>>();
    assert_eq!(looks(1000, 1540, 0), [false; 10]);
    assert!(long(1600, 0), "ten minutes without a break");
    assert!(!long(1610, 1200), "it wrote a line since");
    assert_eq!(looks(1620, 1800, 1200), [false, false, false, true]);
    assert!(!long(5000, 0), "the computer slept, so nobody saw it hold");
    clock.borrow_mut().clear(); // AgentMind started again.
    assert!(!long(5060, 0), "it did not hold in between");
    assert!(looks(5120, 5660, 0).ends_with(&[false, true]));
}

#[test]
fn a_task_whose_giver_went_on_goes_by_itself_and_a_new_tell_keeps_it() {
    use agentmind::store::{put_edge, put_node};
    use agentmind::team::NOT_TYPED;
    let dir = std::env::temp_dir().join(format!("agentmind-finished-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let folders = crate::Folders { data: dir.join("data"), ..Default::default() };
    std::fs::create_dir_all(&folders.data).unwrap();
    // Never started, so it asks no agent and reaches nobody.
    let app = App::open_on(folders, std::sync::Arc::new(|_| unreachable!("no team"))).unwrap();
    let now = now_s();
    {
        let mut store = app.graph().unwrap().store();
        messaging::begun_here(&store).unwrap(); // Makes its tables.
        let at = |ago: i64| {
            let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')";
            store.conn.query_row(sql, [now - ago], |r| r.get::<_, String>(0)).unwrap()
        };
        let (begun, ended, went_on) = (at(900), at(800), at(700));
        for id in ["room", "task"] {
            let path = dir.join(format!("{id}.jsonl"));
            std::fs::write(&path, "made up").unwrap();
            let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title, size) VALUES (?1, 0, ?2, '/none', '', 0, 7)";
            store.conn.execute(sql, [path.to_str().unwrap(), id]).unwrap();
        }
        let sql = "INSERT INTO follow_up(session, text, told, status, back, began, mark, ended, at) VALUES ('task', '', 'session:room', 'sent', 0, 1, 'tell:1', ?1, ?2)";
        store.conn.execute(sql, (format!("Answered\n{ended}\n"), now - 1000)).unwrap();
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, "session:room", "session", "Room", "", &went_on).unwrap();
        put_node(&tx, "session:task", "session", "Task", "", &ended).unwrap();
        put_node(&tx, "project:host/shop", "project", "shop", "", &begun).unwrap();
        for id in ["session:room", "session:task"] {
            put_edge(&tx, id, "in", "project:host/shop", &begun).unwrap();
        }
        let task = format!("{NOT_TYPED}Task from \"Room, tell:1\"");
        for (id, who, text, at, to) in [
            ("message:1", "user", task.as_str(), &begun, "session:task"),
            ("message:2", "assistant", "Done", &ended, "session:task"),
            ("message:3", "assistant", "Next", &went_on, "session:room"),
        ] {
            put_node(&tx, id, "message", who, text, at).unwrap();
            put_edge(&tx, id, "said_in", to, at).unwrap();
        }
        tx.commit().unwrap();
    }
    for id in ["session:room", "session:task"] {
        app.agents.set_open(id, Default::default());
    }
    let archived = || app.overview().unwrap().marks.is_some_and(|marks| marks.archived.contains_key("session:task"));
    let since = |first: i64| held(&app.finished).insert("session:task".into(), (first, now));
    let put = || app.put_away_finished().unwrap();

    app.mark("session:other", Marked::Name(None)).unwrap(); // Loads the marks.
    since(now - 700);
    put();
    assert!(!archived(), "the window has not said yet what is pinned");
    app.note_pins(&["session:task".into()]).unwrap();
    since(now - 700);
    put();
    assert!(!archived(), "pinned");
    app.note_pins(&[]).unwrap();
    held(&app.finished).clear();
    put();
    assert!(!archived(), "it held for a moment only");
    since(now - 700);
    app.put_finished_away(false).unwrap();
    put();
    assert!(!archived(), "switched off");
    app.put_finished_away(true).unwrap();
    app.graph()
        .unwrap()
        .store()
        .conn
        .execute("INSERT INTO follow_up(session, text, at) VALUES ('task', 'More', 0)", [])
        .unwrap();
    since(now - 700);
    put();
    assert!(!archived(), "a tell waits for it");
    app.graph().unwrap().store().conn.execute("DELETE FROM follow_up WHERE text = 'More'", []).unwrap();
    let went_on = "UPDATE edge SET dst = ?1 WHERE src = 'message:3'";
    app.graph().unwrap().store().conn.execute(went_on, ["session:elsewhere"]).unwrap();
    since(now - 700);
    put();
    assert!(!archived(), "the one that gave it did not go on");
    let first = held(&app.finished).get("session:task").map(|(first, _)| *first);
    assert!(first >= Some(now), "the time begins anew, so git is not asked again soon");
    app.graph().unwrap().store().conn.execute(went_on, ["session:room"]).unwrap();
    since(now - 700);
    put();
    assert!(archived());
    let log = app.log(&["session:task".into()]).unwrap().events;
    assert_eq!(log.iter().map(|event| event.what).collect::<Vec<_>>(), [What::PutAway]);

    // Told again: it did something after the archive, so it comes back, and the time begins anew.
    let store = app.graph().unwrap().store();
    store
        .conn
        .execute(
            "UPDATE node SET at = strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch') WHERE id = 'session:task'",
            [now + 60], // A slow run takes longer than a second until here.
        )
        .unwrap();
    app.team.marks.wake(|session| (crate::marks::last_did(&store, session).unwrap_or(0), false));
    drop(store);
    assert!(!archived(), "it came back");
    since(now - 700);
    put();
    assert!(!archived(), "it did something a moment ago");
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}
