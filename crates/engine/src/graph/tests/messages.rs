use super::*;

#[test]
fn a_line_is_plain_text() {
    assert_eq!(
        lines("```rust\n\n## The **cart** uses `cents`\n\n- more?\n").collect::<Vec<_>>(),
        ["The cart uses cents", "more?"]
    );
    let long = format!("{}. And the old orders?", "word ".repeat(30));
    assert_eq!(ending(long), "And the old orders?");
    assert_eq!(ending("Done. More?".into()), "Done. More?");
}

#[test]
fn an_older_search_does_not_stop_the_newest() {
    let graph = graph("turns");
    let older = graph.search_turn(|| {
        assert!(graph.latest_search.try_lock().is_err(), "a newer one waits until this one has stopped the others")
    });
    assert_eq!(graph.search_turn(|| {}), older + 1);
}

#[test]
fn paging_reads_every_message_once_and_in_order() {
    let graph = graph("page");
    let store = graph.store();
    let page = |place| messages(&store.conn, "session:a", place).unwrap();
    let mut all = page(Place::Latest);
    assert_eq!(all.messages.last().unwrap().body, "note 149 about coupons");
    while all.older {
        let mut before = page(Place::Before(all.messages[0].key));
        before.messages.append(&mut all.messages);
        all = before;
    }
    let bodies: Vec<_> = all.messages.iter().map(|m| m.body.clone()).collect();
    assert_eq!(bodies, (0..150).map(|i| format!("note {i} about coupons")).collect::<Vec<_>>());

    let middle = page(Place::Around(all.messages[75].key));
    assert!(middle.older && middle.newer);
    assert_eq!(middle.messages[59].body, "note 75 about coupons");
    let end = page(Place::After(all.messages[140].key));
    assert_eq!((end.messages.len(), end.newer), (9, false));
}

#[test]
fn work_with_the_time_of_its_question_stands_above_the_answer() {
    let (graph, at) = (graph("same-time"), "2026-03-01T10:00:00.000Z");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    for (key, who) in [("0", "user"), ("1", "assistant")] {
        let id = format!("message:b:{key}");
        put_node(&tx, &id, "message", who, "Text", at).unwrap();
        put_edge(&tx, &id, "said_in", "session:b", at).unwrap();
    }
    put_node(&tx, "file:b", "file", "src/cart.rs", "", at).unwrap();
    put_edge(&tx, "session:b", "edited", "file:b", at).unwrap();
    tx.commit().unwrap();
    let all = messages(&store.conn, "session:b", Place::Latest).unwrap().messages;
    assert_eq!(all.iter().map(|m| m.files.len()).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_message_has_the_work_since_the_one_before_it() {
    let graph = graph("work");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    for (key, who, at) in [("0", "user", "10:00:00"), ("1", "assistant", "10:04:10"), ("2", "assistant", "10:05:00")] {
        let (id, at) = (format!("message:b:{key}"), format!("2026-03-01T{at}.000Z"));
        put_node(&tx, &id, "message", who, "Text", &at).unwrap();
        put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
    }
    for (id, kind, label, rel, at) in [
        ("file:b", "file", "src/cart.rs", "edited", "10:02:00"),
        ("commit:b", "commit", "1a2b3c4 Round once", "committed", "10:04:10"),
        // Nothing was said after it yet.
        ("file:c", "file", "src/late.rs", "edited", "10:06:00"),
    ] {
        let at = format!("2026-03-01T{at}.000Z");
        put_node(&tx, id, kind, label, "", &at).unwrap();
        put_edge(&tx, "session:b", rel, id, &at).unwrap();
    }
    tx.commit().unwrap();
    let read = |place| messages(&store.conn, "session:b", place).unwrap().messages;
    let all = read(Place::Latest);
    assert_eq!(all.iter().map(|m| m.after).collect::<Vec<_>>(), [None, Some(250), Some(50)]);
    assert_eq!(all[1].files, ["src/cart.rs"]);
    assert_eq!(all[1].commits[0].message, "Round once");
    assert!(all[0].files.is_empty() && all[2].files.is_empty() && all[2].commits.is_empty());
    assert_eq!(read(Place::After(all[0].key))[..], all[1..]);
    assert_eq!(read(Place::From(all[1].key))[..], all[1..]);
    assert!(all[1].worked && !all[2].worked, "nothing takes four minutes without a step");
    let made: Vec<_> =
        changed(&store.conn, all[1].key).unwrap().into_iter().map(|step| (step.kind, step.text, step.more)).collect();
    assert_eq!(
        made,
        [
            (Kind::Changed, "src/cart.rs".into(), String::new()),
            (Kind::Committed, "Round once".into(), "1a2b3c4".into())
        ]
    );
    assert_eq!(owner(&store.conn, all[1].key).unwrap(), "session:b");

    store
        .conn
        .execute_batch(
            "INSERT INTO thought(owner, key, at, title, ms, text) VALUES
               ('session:b', '1', '2026-03-01T10:01:00.000Z', 'Counting', 2000, 1), ('session:b', '2', '2026-03-01T10:02:00.000Z', '', 1500, 0),
               ('session:b', '3', '2026-03-01T10:05:00.000Z', '', NULL, 0);
             INSERT INTO worked VALUES ('session:b', '2026-03-01T10:04:30.000Z');
             INSERT INTO turn_time VALUES ('session:b', '2026-03-01T10:05:01.000Z', 301000, 1);",
        )
        .unwrap();
    let read = |place| messages(&store.conn, "session:b", place).unwrap().messages;
    // Claude Code names the model with its answer, Codex right before the question. Both are about the question.
    for at in ["2026-03-01T10:04:00.000Z", "2026-03-01T09:59:59.000Z"] {
        store.conn.execute("INSERT INTO model_change VALUES ('session:b', ?1, 'claude-opus-5-5')", [at]).unwrap();
        let models: Vec<_> = read(Place::Latest).into_iter().map(|m| (m.who == "user", m.model)).collect();
        assert_eq!(models.iter().filter(|(_, model)| model.is_some()).count(), 1, "{models:?}");
        assert!(models.iter().all(|(asks, model)| *asks || model.is_none()), "{models:?}");
        store.conn.execute("DELETE FROM model_change", []).unwrap();
    }
    let change = |at: &str, model: &str| {
        store.conn.execute("INSERT INTO model_change VALUES ('session:b', ?1, ?2)", [at, model]).unwrap();
        read(Place::Latest).into_iter().find_map(|m| m.model)
    };
    assert_eq!(change("2026-03-01T09:59:58.000Z", ""), None);
    assert_eq!(change("2026-03-01T10:01:00.000Z", "claude-opus-5-5").as_deref(), Some("Claude Opus 5.5"));
    let other = change("2026-03-01T10:04:00.000Z", "claude-sonnet-5");
    assert_eq!(other.as_deref(), Some("Claude Sonnet 5 (changed outside AgentMind)"), "nobody chose it here");
    store.conn.execute("DELETE FROM model_change", []).unwrap();
    store.note_mode("b", "Auto, by Shop", agentmind::live::seconds("2026-03-01T10:04:00Z").unwrap()).unwrap();
    let modes: Vec<_> = read(Place::Latest).into_iter().filter_map(|m| m.mode.map(|mode| (m.at, mode))).collect();
    assert!(matches!(&modes[..], [(_, mode)] if mode == "Auto, by Shop"), "{modes:?}");
    let all = read(Place::Latest);
    let thought = |title: &str, ms, text| Some(Thought { title: title.into(), ms, text });
    assert_eq!(
        all.iter().map(|m| m.thought.clone()).collect::<Vec<_>>(),
        [None, thought("Counting", Some(3500), true), thought("", None, false)]
    );
    assert!(all[2].worked);
    assert_eq!(
        all.iter().map(|m| m.ended.as_ref().and_then(|ended| ended.seconds)).collect::<Vec<_>>(),
        [None, None, Some(301)]
    );

    let ids = |path: &str| -> Vec<Option<String>> {
        store.conn.execute("UPDATE source SET path = ?1 WHERE session = 'b'", [path]).unwrap();
        read(Place::Latest).into_iter().map(|m| m.id).collect()
    };
    let [first, middle, last] = ["0", "1", "2"].map(|id| Some(id.to_string()));
    for path in ["/x/b.jsonl", "/x/rollout-b.jsonl"] {
        assert_eq!(ids(path), [first.clone(), middle.clone(), last.clone()]);
    }
    assert_eq!(ids("/x/events.jsonl"), [None, None, None]);
}

/// Issue 125: its own device made them, and takes them back for a copy that ends there.
#[test]
fn messages_of_another_device_keep_their_ids_where_its_agent_can_copy() {
    let graph = graph("ids-there");
    let ids = |agent: &str| {
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        let (session, at) = (format!("session:@1/{agent}"), "2026-03-01T10:00:00Z");
        let body = format!("\n\n{agent}");
        put_node(&tx, &session, "session", "Theirs", &body, at).unwrap();
        for (key, who) in [("17.0", "user"), ("90.1", "assistant")] {
            let id = format!("message:@1/{agent}:{key}");
            put_node(&tx, &id, "message", who, "Made up", at).unwrap();
            put_edge(&tx, &id, "said_in", &session, at).unwrap();
        }
        tx.commit().unwrap();
        let page = messages(&store.conn, &session, Place::Latest).unwrap();
        page.messages.into_iter().filter_map(|message| message.id).collect::<Vec<_>>()
    };
    for agent in ["claude", "codex", "opencode"] {
        assert_eq!(ids(agent), ["17.0", "90.1"], "{agent}");
    }
    for agent in ["copilot", "cursor", "kiro"] {
        assert!(ids(agent).is_empty(), "{agent}");
    }
}

#[test]
fn questions_come_with_the_start_of_their_answer() {
    let graph = graph("questions");
    let say = |key: &str, who: &str, body: &str, at: &str| {
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        let (id, at) = (format!("message:b:{key}"), format!("2026-03-01T{at}Z"));
        put_node(&tx, &id, "message", who, body, &at).unwrap();
        put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
        tx.commit().unwrap();
    };
    say("0", "assistant", "Hello", "10:00:00");
    // Stored before the message that came first.
    say("3", "user", "Also\nmore", "10:03:00");
    say("1", "user", "\n## Fix the **cart**\nplease", "10:01:00");
    say("2", "assistant", "It is `fixed`.\n\n- Once\n- [secret removed: password]", "10:02:00");
    say("2b", "assistant", "Anything else?", "10:02:30");
    let read = |from| questions(&graph.store().conn, "session:b", from).unwrap();
    let text = |q: &[Question]| q.iter().map(|q| (q.ask.clone(), q.answer.clone())).collect::<Vec<_>>();
    let pair = |ask: &str, answer: &str| (ask.to_string(), answer.to_string());
    let first = read(None);
    assert_eq!(text(&first), [pair("Fix the cart", "It is fixed. Once [secret removed: password]"), pair("Also", "")]);

    say("4", "assistant", "Next", "10:04:00");
    say("5", "user", "Next", "10:05:00");
    // From the last one known, because its answer may have come since.
    let next = read(Some(first[1].key));
    assert_eq!((next[0].key, text(&next)), (first[1].key, vec![pair("Also", "Next"), pair("Next", "")]));
    assert_eq!(read(None)[1..], next[..]);
    assert_eq!(read(Some(-1)), read(None));
    assert_eq!(questions(&graph.store().conn, "session:a", None).unwrap().len(), 150);

    // Of another agent session, which says no id here, and of a teammate.
    let from = |name: &str, words: &str| agentmind::team::signed("Follow-up", name, words).unwrap();
    say("6", "user", &from("Cart (session:)", "Look at it"), "10:06:00");
    say("7", "assistant", "Looked", "10:07:00");
    say("8", "user", &from("Ana", "And the tax?"), "10:08:00");
    let last = read(Some(next[1].key));
    assert_eq!(text(&last), [pair("Next", "Looked"), pair("And the tax?", "")]);
}

#[test]
fn search_finds_messages_commits_and_half_typed_words() {
    let graph = graph("search");
    let found = graph.search("coup", &HashSet::new()).unwrap();
    assert_eq!((found.len(), found[0].session.as_str(), found[0].more), (1, "session:a", Some(148)));
    let hits = &found[0].hits;
    assert_eq!((hits.len(), hits[0].kind.as_str(), hits[0].message), (3, "commit", None));
    assert!(hits[1].message.is_some() && hits[1].text.contains("\u{2}coupons\u{3}"), "{}", hits[1].text);
    assert!(hits[0].text.ends_with("Add \u{2}coupons\u{3}"), "{}", hits[0].text);
    assert_eq!(
        marked("src/Cart.rs, cartons and Übercart", "cart"),
        "src/\u{2}Cart\u{3}.rs, \u{2}cartons\u{3} and Über\u{2}cart\u{3}"
    );
    // Number 7, and 70 to 79.
    assert_eq!(graph.search("note 7 coupons", &HashSet::new()).unwrap()[0].more, Some(8));
    for nothing in ["", "c", "\" OR *", "user", "zebra"] {
        assert!(graph.search(nothing, &HashSet::new()).unwrap().is_empty(), "{nothing}");
    }
}

#[test]
fn a_long_session_does_not_hide_the_others() {
    let graph = graph("others");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    // Much weaker than each of the 150 in the long session.
    for (session, at) in [("b", "2026-01-02"), ("c", "2026-01-03")] {
        let id = format!("message:{session}:0");
        put_node(&tx, &id, "message", "assistant", &format!("coupons {}", "and more ".repeat(200)), at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), at).unwrap();
    }
    for i in 0..5 {
        put_node(&tx, &format!("file:p:{i}"), "file", &format!("src/basket{i}.rs"), "", "2026-02-01").unwrap();
        put_edge(&tx, "session:b", "edited", &format!("file:p:{i}"), "2026-02-01").unwrap();
    }
    tx.commit().unwrap();
    drop(store);
    let found = |query: &str| {
        graph
            .search(query, &HashSet::new())
            .unwrap()
            .iter()
            .map(|f| format!("{} {} {:?}", f.session, f.hits.len(), f.more))
            .collect::<Vec<_>>()
    };
    assert_eq!(found("coupons"), ["session:a 3 Some(148)", "session:c 1 Some(0)", "session:b 1 Some(0)"]);
    assert_eq!(found("basket"), ["session:b 3 Some(2)"]);
}

#[test]
fn of_a_word_in_very_many_messages_the_newest_count() {
    let graph = graph("common");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    // The newest one is not the last one read, and would be the weakest.
    let many = (0..5_000).map(|i| ("b", i, "basket".to_string(), "2026-01-02"));
    let newest = ("c", 0, format!("basket {}", "and more ".repeat(200)), "2026-01-03");
    for (session, i, text, at) in std::iter::once(newest).chain(many) {
        let id = format!("message:{session}:{i}");
        put_node(&tx, &id, "message", "user", &text, at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), at).unwrap();
    }
    tx.commit().unwrap();
    drop(store);
    let found = graph.search("basket", &HashSet::new()).unwrap();
    let found: Vec<_> = found.iter().map(|f| (f.session.as_str(), f.hits.len(), f.more)).collect();
    assert_eq!(found, [("session:c", 1, Some(0)), ("session:b", 3, None)]);
}

#[test]
fn commits_are_split_into_hash_and_message() {
    let graph = graph("commits");
    let store = graph.store();
    let commits = commits(&store.conn, "session:a").unwrap();
    assert_eq!((commits[0].hash.as_str(), commits[0].message.as_str()), ("1a2b3c4", "Add coupons"));
    assert!(commits[0].at.starts_with("2026-0"), "{}", commits[0].at);
    assert!(files(&store.conn, "session:a").unwrap().is_empty());
}

#[test]
fn a_message_says_which_follow_up_it_became() {
    let graph = graph("linked");
    let store = graph.store();
    let page = || messages(&store.conn, "session:a", Place::Latest).unwrap().messages;
    assert!(page().iter().all(|m| m.row.is_none()), "nothing was queued yet");
    let id = agentmind_messaging::enqueue(&store, "a", "note 149 about coupons").unwrap();
    let sql = "UPDATE follow_up SET status = 'given', claimed_at = unixepoch('2026-02-01T00:13:59') WHERE id = ?1";
    store.conn.execute(sql, [id]).unwrap();
    agentmind_messaging::link(&store).unwrap();
    let rows: Vec<_> = page().iter().map(|m| m.row).collect();
    assert_eq!(rows.last(), Some(&Some(id)));
    assert!(rows[..rows.len() - 1].iter().all(Option::is_none));
}
