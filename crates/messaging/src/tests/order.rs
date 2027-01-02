use super::*;

#[test]
fn cancelling_and_sending_at_the_same_moment_has_one_winner() {
    let dir = std::env::temp_dir().join(format!("agentmind-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || Store::open(&dir.join("graph.db")).unwrap();
    open().update_team(&["ben".into()], &[]).unwrap();
    let mut won = [0, 0];
    for _ in 0..60 {
        let id = enqueue_to(&open(), "@1/s", "hi", &Choice::default(), None).unwrap();
        let (a, b) = (open(), open());
        let start = std::sync::Barrier::new(2);
        let (taken, removed) = std::thread::scope(|scope| {
            let start = &start;
            let taking = scope.spawn(move || {
                start.wait();
                next_for(&a, "ben").unwrap()
            });
            let removing = scope.spawn(move || {
                start.wait();
                remove(&b, "@1/s", id).is_ok()
            });
            (taking.join().unwrap(), removing.join().unwrap())
        });
        assert_ne!(taken.is_some(), removed);
        won[usize::from(removed)] += 1;
        if let Some(taken) = taken {
            tried(&open(), &taken, &Outcome::There).unwrap();
        }
    }
    println!("sent, cancelled: {won:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_paused_queue_keeps_its_order_until_the_person_lets_it_go_on() {
    let dir = std::env::temp_dir().join(format!("agentmind-paused-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let file = || signal(&dir, "a", "waiting").exists();
    let take = |store: &Store| claim(store, "a").unwrap().map(|c| c.id);
    let ids = ["one", "two", "three"].map(|text| enqueue(&store, "a", text).unwrap());
    assert_eq!(take(&store), Some(ids[0]));
    set_status(&store, "a", ids[0], "sent").unwrap();
    assert!(file());

    claude_ended(&store, "a", "answer").unwrap();
    assert!(file() && claude_ended(&store, "../a", "aborted").is_err());
    for (reason, why) in [("error", Why::Error), ("aborted", Why::Stopped)] {
        claude_ended(&store, "a", reason).unwrap();
        assert_eq!((take(&store), file(), turns::paused(&store.conn).unwrap()["a"].why), (None, false, why));
    }
    let told = signed("Follow-up", "Fix it (session:x) on PC", "from outside").unwrap();
    enqueue_from(&store, "a", &sam("Sam"), &told, &Choice::default()).unwrap();
    assert_eq!(take(&store), None, "an agent does not end the pause");
    go_on(&store, "a").unwrap();
    assert!(file());
    // An agent's words stand before those that wait.
    let agents = take(&store).unwrap();
    set_status(&store, "a", agents, "sent").unwrap();
    assert_eq!(take(&store), Some(ids[1]));
    // One that failed holds up the others, and sending it again lets them go on.
    set_status(&store, "a", ids[1], "failed: no").unwrap();
    assert!(take(&store).is_none() && !file());
    send_again(&store, "a", ids[1]).unwrap();
    assert_eq!(take(&store), Some(ids[2]));
    set_status(&store, "a", ids[2], "sent").unwrap();

    let until = |until: &str| {
        let sql = format!(
            "INSERT OR REPLACE INTO turn(session, paused, why, until) VALUES ('a', strftime('%Y-%m-%dT%H:%M:%fZ'), 'credit', unixepoch() + {until})"
        );
        store.conn.execute(&sql, []).unwrap();
        tend(&store).unwrap();
    };
    until("3600");
    assert!(take(&store).is_none() && !file());
    enqueue(&store, "a", "new words bring no credit").unwrap();
    assert!(take(&store).is_none());
    // The person signed in to another account of the agent.
    go_on(&store, "a").unwrap();
    let next = take(&store);
    assert!(next.is_some());
    set_status(&store, "a", next.unwrap(), "sent").unwrap();
    until("3600");
    assert!(take(&store).is_none() && !file(), "that one has no credit either");
    until("-61");
    assert!(file() && take(&store).is_some());
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_follow_up_that_somebody_edits_stays_with_those_behind_it() {
    let dir = std::env::temp_dir().join(format!("agentmind-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("graph.db")).unwrap();
    let file = || signal(&dir, "a", "waiting").exists();
    let ids = ["one", "two", "three"].map(|text| enqueue(&store, "a", text).unwrap());
    hold(&store, "a", ids[1], true).unwrap();
    let one = claim(&store, "a").unwrap().unwrap();
    assert_eq!(one.id, ids[0], "those before it go");
    assert!(hold(&store, "a", one.id, true).is_err() && hold(&store, "a", one.id, false).is_ok());
    set_status(&store, "a", one.id, "sent").unwrap();
    assert!(claim(&store, "a").unwrap().is_none() && !file());
    hold(&store, "a", ids[1], false).unwrap();
    assert!(file());
    hold(&store, "a", ids[1], true).unwrap();
    set(&store, "held = held - 31");
    tend(&store).unwrap();
    assert!(file() && claim(&store, "a").unwrap().unwrap().id == ids[1]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();

    let store = with_team(&["for ben"]);
    let id = queued(&store, "@1/s").unwrap()[0].id;
    hold(&store, "@1/s", id, true).unwrap();
    assert_eq!(next_for(&store, "ben").unwrap(), None);
    hold(&store, "@1/s", id, false).unwrap();
    assert!(next_for(&store, "ben").unwrap().is_some());
}

#[test]
fn one_that_is_sent_now_joins_the_running_turn_or_goes_first_as_a_normal_one() {
    let mut store = memory();
    let deliver = |store: &Store, busy, joins| {
        let went = RefCell::new(None);
        let send = |_: &LiveSession, followup: &Claimed| {
            *went.borrow_mut() = Some((followup.id, followup.now));
            Ok(())
        };
        deliver_to(store, &[LiveSession { agent: Agent::OpenCode, joins, ..live("a", Some(busy)) }], send).unwrap();
        went.into_inner()
    };
    let given = |store: &Store| queued(store, "a").unwrap().iter().filter_map(|q| q.given).collect::<Vec<_>>();
    let ids = ["one", "two", "three", "four"].map(|text| enqueue(&store, "a", text).unwrap());
    assert_eq!(deliver(&store, true, true), None, "nobody asked for it");
    assert_eq!(deliver(&store, false, true), Some((ids[0], false)));
    send_now(&store, &Homes::default(), "a", ids[0]).unwrap(); // It has left already, and does not go twice.
    send_now(&store, &Homes::default(), "a", ids[2]).unwrap();
    assert_eq!(deliver(&store, true, false), None, "its agent cannot do that");
    assert_eq!((deliver(&store, true, true), deliver(&store, true, true)), (Some((ids[2], true)), None));
    assert_eq!(given(&store), [Given::NotStarted, Given::Now]);

    send_now(&store, &Homes::default(), "a", ids[3]).unwrap();
    ["one", "three"].iter().for_each(|text| arrive(&store, "a", text));
    confirm(&store).unwrap();
    assert_eq!((deliver(&store, false, true), given(&store)), (Some((ids[3], false)), vec![Given::NotStarted]));
    assert_eq!(statuses(&store, "a"), ["sent", "waiting", "sent", "waiting"]);

    store.update_team(&["sam".into()], &[]).unwrap();
    let theirs = enqueue_from(&store, "a", &sam("Sam"), "hi", &Choice::default()).unwrap();
    let command = enqueue_command(&store, "a", "/compact", &Choice::default(), None).unwrap();
    for id in [command, 99] {
        assert!(send_now(&store, &Homes::default(), "a", id).is_err());
    }
    send_now(&store, &Homes::default(), "a", theirs).unwrap(); // It counts as typed here.
}

#[test]
fn sending_again_keeps_the_sender() {
    let mut store = memory();
    store.update_team(&["sam".into()], &[]).unwrap();
    let next =
        || serde_json::from_str::<serde_json::Value>(&claude_next(&store, "a", false).unwrap().unwrap()).unwrap();
    let id = enqueue_from(&store, "a", &sam("Sam"), "tidy up", &Choice::default()).unwrap();
    assert!(send_again(&store, "a", id).is_err(), "it has not failed");
    let first = next();
    claude_done(&store, id, "dropped", "a hook said no").unwrap();
    assert!(send_again(&store, "b", id).is_err(), "another session's");
    let again = send_again(&store, "a", id).unwrap();
    let second = next();
    assert_eq!((&second["text"], &second["asUser"]), (&first["text"], &true.into()));
    claude_done(&store, again, "dropped", "a hook said no").unwrap();
    store.update_team(&[], &["sam".into()]).unwrap();
    assert!(send_again(&store, "a", again).is_err(), "its sender was removed");
}

#[test]
fn a_follow_up_moves_among_those_that_wait_and_is_sent_in_that_order() {
    let mut store = memory();
    let ids: Vec<i64> = ["a", "b", "c", "d"].iter().map(|text| enqueue(&store, "s", text).unwrap()).collect();
    let other = enqueue(&store, "other", "x").unwrap();
    let moved = |id: i64, before: Option<i64>, want: &str| {
        move_to(&store, "s", id, before).unwrap();
        assert_eq!(texts(&store, "s").concat(), want);
    };
    moved(ids[3], Some(ids[0]), "dabc");
    moved(ids[3], Some(ids[2]), "abdc");
    moved(ids[0], None, "bdca");
    moved(ids[0], Some(ids[0]), "bdca");
    assert!(
        move_to(&store, "s", other, None).is_err()
            && move_to(&store, "s", ids[0], Some(other)).is_err()
            && move_to(&store, "s", 99, None).is_err()
    );
    let taken = claim(&store, "s").unwrap().unwrap();
    assert_eq!(taken.text, "b");
    assert!(move_to(&store, "s", taken.id, None).unwrap_err().to_string().contains("being sent"));
    move_to(&store, "s", ids[0], Some(taken.id)).unwrap();
    assert_eq!(texts(&store, "s").concat(), "badc");
    set_status(&store, "s", taken.id, "failed: made up").unwrap();
    enqueue(&store, "s", "new").unwrap();
    assert_eq!(texts(&store, "s").concat(), "badcnew", "a new one is the last");
    let mut sent = Vec::new();
    while let Some(next) = claim(&store, "s").unwrap() {
        set_status(&store, "s", next.id, "sent").unwrap();
        sent.push(next.text);
    }
    assert_eq!(sent, ["a", "d", "c", "new"]);

    store.update_team(&["sam".into(), "kim".into()], &[]).unwrap();
    let from = |sender: &str, text: &str| {
        enqueue_from(&store, "t", &Peer { id: sender.into(), ..sam(sender) }, text, &Choice::default()).unwrap()
    };
    let (one, _mine, two, kim) =
        (from("sam", "1"), enqueue(&store, "t", "mine").unwrap(), from("sam", "2"), from("kim", "3"));
    move_from(&store, two, Some(one), "sam").unwrap();
    let shown: Vec<String> = queued(&store, "t")
        .unwrap()
        .iter()
        .map(|q| q.from().map_or(q.text.clone(), |(_, words)| words.into()))
        .collect();
    assert_eq!(shown, ["2", "mine", "1", "3"]);
    assert!(move_from(&store, kim, None, "sam").is_err());
    move_from(&store, two, None, "sam").unwrap();
    assert_eq!(queued(&store, "t").unwrap()[2].id, two, "the last of theirs, and still before kim's");
}

#[test]
fn what_waits_for_another_computer_moves_until_it_leaves_and_then_there() {
    let store = with_team(&["one", "two", "three", "four"]);
    let ids: Vec<i64> = queued(&store, "@1/s").unwrap().iter().map(|q| q.id).collect();
    assert_eq!(move_there(&store, "@1/s", ids[2], None).unwrap(), None, "it waits here");
    move_to(&store, "@1/s", ids[2], Some(ids[0])).unwrap();
    let next = || next_for(&store, "ben").unwrap().unwrap();
    let three = next();
    assert_eq!(three.text, "three");
    assert!(move_to(&store, "@1/s", three.id, None).is_err(), "it may have arrived");
    tried(&store, &three, &Outcome::Unsure).unwrap();
    move_to(&store, "@1/s", ids[1], Some(three.id)).unwrap();
    assert_eq!(next().text, "three", "it goes again first");
    tried(&store, &three, &Outcome::There).unwrap();
    let two = next();
    assert_eq!(two.text, "two");
    tried(&store, &two, &Outcome::There).unwrap();
    let asked = |id, before| move_there(&store, "@1/s", id, before).unwrap().unwrap();
    assert_eq!(asked(two.id, Some(three.id)), (two.request.clone(), Some(three.request.clone())));
    assert_eq!(
        asked(three.id, Some(ids[0])),
        (three.request.clone(), None),
        "before one that still waits here, so the last there"
    );
    move_to(&store, "@1/s", two.id, Some(three.id)).unwrap();
    assert_eq!(texts(&store, "@1/s"), ["two", "three", "one", "four"]);
    assert_eq!(next().text, "one");
}

#[test]
fn moving_while_an_agent_takes_one_loses_and_repeats_nothing() {
    let dir = std::env::temp_dir().join(format!("agentmind-move-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || Store::open(&dir.join("graph.db")).unwrap();
    let ids: Vec<i64> = (0..60).map(|n| enqueue(&open(), "a", &n.to_string()).unwrap()).collect();
    let mut got = std::thread::scope(|scope| {
        let moving = scope.spawn(|| {
            let store = open();
            ids.iter().rev().filter(|id| move_to(&store, "a", **id, Some(ids[0])).is_ok()).count()
        });
        let (store, mut got) = (open(), Vec::new());
        while let Some(next) = claim(&store, "a").unwrap() {
            set_status(&store, "a", next.id, "sent").unwrap();
            got.push(next.id);
        }
        println!("moved while they were sent: {}", moving.join().unwrap());
        got
    });
    got.sort();
    assert_eq!(got, ids);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_waiting_follow_up_can_be_changed_and_removed_until_it_is_sent() {
    let mut store = memory();
    let texts = |store: &Store| queued(store, "a").unwrap().into_iter().map(|q| q.text).collect::<Vec<_>>();
    let ids: Vec<i64> = ["one", "two", "three"].map(|text| enqueue(&store, "a", text).unwrap()).into();
    reword(&store, "a", ids[1], "two", "2", false).unwrap();
    assert_eq!(texts(&store), ["one", "2", "three"], "it keeps its place");
    assert!(reword(&store, "a", ids[1], "two", "II", false).is_err(), "it is not the text the person saw");
    assert!(
        reword(&store, "a", ids[1], "2", " /clear", false).is_err()
            && reword(&store, "b", ids[1], "2", "II", false).is_err()
    );
    assert!(remove(&store, "b", ids[1]).is_err());

    claim(&store, "a").unwrap().unwrap();
    assert!(queued(&store, "a").unwrap()[0].sending);
    assert!(
        reword(&store, "a", ids[0], "one", "1", false).is_err() && remove(&store, "a", ids[0]).is_err(),
        "it is being sent"
    );
    claude_done(&store, ids[0], "sent", "").unwrap();
    assert!(
        reword(&store, "a", ids[0], "one", "1", false).is_err() && remove(&store, "a", ids[0]).is_err(),
        "it was sent"
    );
    remove(&store, "a", ids[1]).unwrap();
    remove(&store, "a", ids[2]).unwrap();
    assert_eq!(texts(&store), ["one"], "until the record has it");
    arrive(&store, "a", "one");
    link(&store).unwrap();
    assert_eq!(texts(&store), [""], "nobody needs its words any more");

    store.update_team(&["sam".into()], &[]).unwrap();
    let theirs = enqueue_from(&store, "a", &sam("Sam"), "tidy up", &Choice::default()).unwrap();
    let shown = queued(&store, "a").unwrap().pop().unwrap();
    assert_eq!((shown.from(), shown.theirs), (None, true));
    assert!(
        reword(&store, "a", theirs, &shown.text, "mine", false).is_err(),
        "only the device that sent them changes them"
    );
    remove(&store, "a", theirs).unwrap();
}

#[test]
fn a_removed_failure_takes_its_earlier_tries_along() {
    let store = memory();
    let fail = || deliver_to(&store, &[live("a", None)], |_, _| Err("no answer".into())).unwrap();
    let other = enqueue(&store, "a", "one").unwrap();
    fail();
    let first = enqueue(&store, "a", "one").unwrap();
    fail();
    let second = send_again(&store, "a", first).unwrap();
    fail();
    let third = send_again(&store, "a", second).unwrap();
    fail();
    remove(&store, "a", third).unwrap();
    assert_eq!(
        queued(&store, "a").unwrap().iter().map(|q| q.id).collect::<Vec<_>>(),
        [other],
        "the same words, but written twice"
    );
    remove(&store, "a", other).unwrap();
    assert!(!claude_done(&store, second, "sent", "").unwrap(), "a late answer for it does no harm");

    let first = enqueue(&store, "a", "one").unwrap();
    fail();
    let second = send_again(&store, "a", first).unwrap();
    reword(&store, "a", second, "one", "1", false).unwrap();
    assert_eq!(statuses(&store, "a"), ["waiting"]);
}

#[test]
fn a_change_at_the_moment_of_sending_wins_completely_or_not_at_all() {
    let dir = std::env::temp_dir().join(format!("agentmind-reword-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("graph.db");
    let store = Store::open(&path).unwrap();
    let ids: Vec<(i64, String)> =
        (0..60).map(|i| (enqueue(&store, "a", &format!("old {i}")).unwrap(), i.to_string())).collect();
    let (got, mut expected) = (Mutex::new(Vec::new()), Vec::new());
    let together = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let store = Store::open(&path).unwrap();
            together.wait();
            while statuses(&store, "a").contains(&"waiting".to_string()) {
                confirm(&store).unwrap();
                deliver_to(&store, &[live("a", None)], |_, followup| {
                    got.lock().unwrap().push(followup.text.clone());
                    arrive(&store, "a", &followup.text);
                    Ok(())
                })
                .unwrap();
            }
        });
        together.wait();
        for (ix, (id, name)) in ids.iter().enumerate() {
            let old = format!("old {name}");
            if ix % 2 == 0 {
                let changed = reword(&store, "a", *id, &old, &format!("new {name}"), false).is_ok();
                expected.push(if changed { format!("new {name}") } else { old });
            } else if remove(&store, "a", *id).is_err() {
                expected.push(old);
            }
        }
    });
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(got.into_inner().unwrap(), expected);
}

#[test]
fn an_old_failure_leaves_the_record_of_the_same_words_to_the_one_on_its_way() {
    let store = memory();
    let free = [live("a", None)];
    enqueue(&store, "a", "go on").unwrap();
    deliver_to(&store, &free, |_, _| Err(UNSURE.into())).unwrap();
    let again = enqueue(&store, "a", "go on").unwrap();
    assert_eq!(deliver_to(&store, &free, |_, _| Ok(())).unwrap(), 1);
    arrive(&store, "a", "go on");
    confirm(&store).unwrap();
    assert_eq!(statuses(&store, "a"), [format!("failed: {UNSURE}"), "sent".into()]);
    set(&store, "claimed_at = claimed_at - 121");
    give_up(&store, &free, &late(&store).unwrap()).unwrap();
    assert_eq!(queued(&store, "a").unwrap().iter().find(|q| q.id == again).unwrap().status, "sent");
}

#[test]
fn a_failure_that_arrived_after_all_lifts_the_stop_that_it_caused_and_no_other() {
    let store = memory();
    let sessions = [live("a", Some(false)), live("b", Some(false))];
    let round = |want: usize| assert_eq!(deliver_to(&store, &sessions, |_, _| Ok(())).unwrap(), want);
    enqueue(&store, "a", "one").unwrap();
    enqueue(&store, "b", "alone").unwrap();
    round(2);
    enqueue(&store, "a", "two").unwrap();
    set(&store, "claimed_at = claimed_at - 121");
    give_up(&store, &sessions, &late(&store).unwrap()).unwrap();
    // Nothing waits behind the one of "b", so its failure stopped nothing: that stop is its agent's own.
    turns::stops(&store.conn, "b", Why::Error).unwrap();
    round(0);
    ["a", "b"].iter().zip(["one", "alone"]).for_each(|(session, text)| arrive(&store, session, text));
    confirm(&store).unwrap();
    assert_eq!(statuses(&store, "a"), ["sent", "waiting"]);
    round(1);
    assert_eq!((turns::went_on(&store.conn, "a").unwrap(), turns::went_on(&store.conn, "b").unwrap()), (true, false));
}

#[test]
fn send_now_stands_while_the_one_before_it_has_not_started_yet() {
    let store = memory();
    let went = RefCell::new(Vec::new());
    let send = |_: &LiveSession, followup: &Claimed| {
        went.borrow_mut().push(followup.text.clone());
        Ok(())
    };
    enqueue(&store, "a", "one").unwrap();
    assert_eq!(deliver_to(&store, &[live("a", None)], send).unwrap(), 1);
    let two = enqueue(&store, "a", "two").unwrap();
    send_now(&store, &Homes::default(), "a", two).unwrap();
    // Its agent took "one" but does not say that it is busy yet, so nothing can be claimed in between.
    assert_eq!(deliver_to(&store, &[live("a", None)], send).unwrap(), 0);
    let busy = LiveSession { joins: true, ..live("a", Some(true)) };
    assert_eq!(deliver_to(&store, &[busy], send).unwrap(), 1);
    assert_eq!(went.into_inner(), ["one", "two"]);
}
