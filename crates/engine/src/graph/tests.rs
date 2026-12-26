use super::search::{LINES, marked};
use super::sessions::{ending, lines};
use super::*;
use agentmind::store::{put_edge, put_node};
use agentmind_sync::LiveSession;
use std::collections::HashSet;
use std::sync::Arc;

fn graph(name: &str) -> Graph {
    let path = std::env::temp_dir().join(format!("agentmind-graph-{name}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let graph = Graph::open(&path).unwrap();
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    for (project, at) in [("me/old", "2026-01-01"), ("me/new", "2026-03-01"), ("me/empty", "2025-01-01")] {
        put_node(&tx, &format!("project:{project}"), "project", project, "", at).unwrap();
    }
    for (id, project, at) in [("a", "me/new", "2026-02-01"), ("b", "me/new", "2026-03-01"), ("c", "me/old", "2026-01-01")] {
        let used = if id == "a" { "gpt-6-sol\nhigh" } else { "" };
        put_node(&tx, &format!("session:{id}"), "session", &format!("Title {id}"), used, at).unwrap();
        put_edge(&tx, &format!("session:{id}"), "in", &format!("project:{project}"), at).unwrap();
    }
    for i in 0..150 {
        // Every ten messages share a time, so paging has to break ties.
        let (id, at) = (format!("message:a:{i}"), format!("2026-02-01T00:{:02}", i / 10));
        put_node(&tx, &id, "message", "user", &format!("note {i} about coupons"), &at).unwrap();
        put_edge(&tx, &id, "said_in", "session:a", &at).unwrap();
    }
    put_node(&tx, "commit:x", "commit", "1a2b3c4 Add coupons", "", "2026-02-01").unwrap();
    put_edge(&tx, "session:a", "committed", "commit:x", "2026-02-01").unwrap();
    for (path, session, cwd) in [("/x/rollout-1.jsonl", "a", "/"), ("/x/b.jsonl", "b", "/no/such/folder")] {
        tx.execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
            [path, session, cwd],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    drop(store);
    graph
}

#[test]
fn a_session_that_goes_on_with_another_shows_the_older_one_above_it() {
    let graph = graph("goes-on");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    let say = |session: &str, n: usize, text: &str| {
        let (id, at) = (format!("message:{session}:{n}"), format!("2026-03-0{n}T00:00"));
        put_node(&tx, &id, "message", if n % 2 == 1 { "user" } else { "assistant" }, text, &at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
    };
    let on = |id: &str| format!("Continue the work of @x \n\nGo\n\n@x\nAnother agent session, quoted by AgentMind.\n> session: session:{id}\n> title: x");
    say("b", 1, &on("a"));
    say("b", 2, "Done");
    say("c", 3, &on("b"));
    // One that names a session that began later, or itself, has nothing above it.
    say("@7/x", 5, &on("b"));
    tx.commit().unwrap();
    let read = |session: &str, place| messages(&store.conn, session, place).unwrap();
    let last = read("session:c", Place::Latest);
    assert_eq!((last.messages.len(), last.older), (1, true));
    let middle = read("session:c", Place::Before(last.messages[0].key));
    assert_eq!((middle.messages.len(), middle.older, middle.newer), (2, true, true));
    assert!(middle.messages.iter().all(|message| message.id.is_none()));
    let (mut key, mut count) = (middle.messages[0].key, 0);
    loop {
        let page = read("session:c", Place::Before(key));
        (key, count) = (page.messages[0].key, count + page.messages.len());
        if !page.older {
            break;
        }
    }
    assert_eq!(count, 150);
    assert!(!read("session:@7/x", Place::Latest).older, "another computer's session is another one");
    // Downwards from a place in the first one, as after a search.
    let (mut page, mut all) = (read("session:c", Place::Around(key)), Vec::new());
    loop {
        all.extend(page.messages.iter().map(|message| (message.key, message.goes_on)));
        if !page.newer {
            break;
        }
        page = read("session:c", Place::After(all[all.len() - 1].0));
    }
    assert_eq!((all.len(), all.iter().filter(|(_, goes_on)| *goes_on).count()), (153, 2));
    assert_eq!(questions(&store.conn, "session:c", None).unwrap().iter().rev().take(2).map(|q| q.ask.as_str()).collect::<Vec<_>>(), ["Go", "Go"]);
    drop(store);

    // One chat in every list, with the name of the first session.
    let chats = || {
        let mut sessions = graph.sessions(&LiveMap::new()).unwrap();
        sessions.iter_mut().filter(|s| s.id == "session:b").for_each(|s| s.queued = 1);
        graph.chats(&graph.store().conn, sessions).unwrap()
    };
    let shown = || chats().into_iter().map(|s| (s.id, s.title, s.earlier)).collect::<Vec<_>>();
    let one = ("session:c".to_string(), "Title a".to_string(), vec!["session:b".to_string(), "session:a".into()]);
    assert_eq!(shown(), [one]);
    let chat = Arc::new(chats().remove(0));
    assert_eq!((chat.queued, chat.itself().queued, chat.speaks.as_ref().map(|s| s.earlier.id.as_str())), (1, 0, Some("session:b")), "an earlier one has a follow-up that waits");
    let found = graph.search("coupons", &HashSet::new()).unwrap();
    assert_eq!(found.iter().map(|f| f.session.as_str()).collect::<Vec<_>>(), ["session:c"]);
    // The answer to what was asked before still belongs to the chat, and a new question does not.
    for (n, who, left) in [(1, "assistant", 1), (2, "user", 2)] {
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        let (id, at) = (format!("message:b:late{n}"), format!("2026-04-0{n}T00:00"));
        put_node(&tx, &id, "message", who, "Late", &at).unwrap();
        put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
        put_node(&tx, "session:b", "session", "Title b", "", &at).unwrap();
        tx.commit().unwrap();
        drop(store);
        assert_eq!(chats().len(), left);
    }
}

#[test]
fn sessions_are_newest_first_with_their_state_and_latest_line() {
    let graph = graph("sessions");
    let live = LiveMap::from([(
        "session:b".into(),
        LiveSession {
            agent: "claude".into(),
            session: "b".into(),
            busy: Some(true),
            started_at: None,
            needs_you: Some("Use password=zebrafish1?".into()),
            can_send: true,
            blocked: None,
            paused: None,
            joins: true,
            does: Default::default(),
        },
    )]);
    let sessions = graph.sessions(&live).unwrap();
    let used = |id: &str| sessions.iter().find(|s| s.id == id).map(|s| (s.model.as_deref(), s.effort.as_deref())).unwrap();
    assert_eq!((used("session:a"), used("session:b")), ((Some("GPT 6 Sol"), Some("high")), (None, None)));
    assert!(!sessions[0].joinable, "it waits for the person");
    let got: Vec<_> = sessions.iter().map(|s| (s.id.as_str(), s.project.as_str(), s.state, s.agent)).collect();
    assert_eq!(
        got,
        [
            ("session:b", "me/new", State::Working, Some(Agent::Claude)),
            ("session:a", "me/new", State::Finished, Some(Agent::Codex)),
            ("session:c", "me/old", State::Elsewhere, None),
        ]
    );
    assert_eq!(sessions[0].needs_you.as_deref(), Some("Use password=[secret removed: password]"));
    assert_eq!(sessions[1].latest.line, "note 149 about coupons");
    assert_eq!(projects(&graph.store().conn).unwrap(), ["me/new", "me/old", "me/empty"]);

    // The second one comes within the same second.
    let theirs = format!("{}Follow-up from \"ana{}Newest", agentmind::team::NOT_TYPED, agentmind::team::BELOW);
    for (at, body, line) in [("2026-02-02T10:00:00.100Z", "## Newer", "Newer"), ("2026-02-02T10:00:00.900Z", &theirs, "Newest")] {
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, &format!("message:a:{line}"), "message", "user", body, at).unwrap();
        put_edge(&tx, &format!("message:a:{line}"), "said_in", "session:a", at).unwrap();
        put_node(&tx, "session:a", "session", "Title a", "", at).unwrap();
        tx.commit().unwrap();
        drop(store);
        assert_eq!(graph.sessions(&live).unwrap()[1].latest.line, line);
    }
}

/// The queries as they were before they were made faster for a large graph.
#[test]
fn faster_queries_answer_the_same() {
    let graph = graph("same");
    let mut store = graph.store();
    let tx = store.conn.transaction().unwrap();
    for i in 0..60 {
        let (session, at) = (format!("session:{}{i}", if i % 3 == 0 { "@1/" } else { "" }), format!("2026-04-01T00:{:02}", i / 4));
        put_node(&tx, &session, "session", &format!("Title {i}"), "", &at).unwrap();
        // Some are in two projects, and some in none.
        for project in ["me/old", "me/new"].iter().take(i % 4) {
            put_edge(&tx, &session, "in", &format!("project:{project}"), &at).unwrap();
        }
        for m in 0..i % 7 {
            // Out of order, some at the same time and some without one.
            let (id, at) = (format!("message:{i}:{m}"), if m == 5 { String::new() } else { format!("2026-04-01T00:{:02}", (m * 5) % 4) });
            put_node(&tx, &id, "message", "assistant", &format!("answer {m}"), &at).unwrap();
            put_edge(&tx, &id, "said_in", &session, &at).unwrap();
        }
        for (n, (kind, rel)) in [("commit", "committed"), ("file", "edited")].into_iter().enumerate() {
            let (id, at) = (format!("{kind}:{i}"), format!("2026-04-02T{:02}:{n}{}", (i * 7) % 24, i % 10));
            put_node(&tx, &id, kind, &format!("{kind} Cart{} {i}", i % 5), "", &at).unwrap();
            for session in [&session, "session:a"] {
                put_edge(&tx, session, rel, &id, &at).unwrap();
            }
        }
    }
    tx.commit().unwrap();
    type Listed = (String, String, String, i64, String);
    let old: Vec<Listed> = store
        .conn
        .prepare(
            "SELECT s.id, s.label, p.label, coalesce(unixepoch(s.at), 0), coalesce((SELECT n.body FROM edge e JOIN node n ON n.id = e.src
               WHERE e.dst = s.id AND e.rel = 'said_in' ORDER BY n.at DESC, n.rowid DESC LIMIT 1), '')
             FROM node s JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst
             WHERE s.kind = 'session' ORDER BY s.at DESC, s.id, p.id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .collect::<Result<_>>()
        .unwrap();
    let found = |label: &str| -> Vec<(String, String)> {
        let sql = "SELECT s.id, n.label FROM node n JOIN edge e ON e.dst = n.id AND e.rel IN ('committed', 'edited') JOIN node s ON s.id = e.src
             WHERE n.kind IN ('commit', 'file') AND s.kind = 'session' AND instr(lower(n.label), lower(?1)) > 0 ORDER BY n.at DESC, s.id";
        let all: Vec<(String, String)> = store.conn.prepare(sql).unwrap().query_map([label], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_>>().unwrap();
        let mut sessions: Vec<&String> = Vec::new();
        for (session, _) in &all {
            if !sessions.contains(&session) {
                sessions.push(session);
            }
        }
        sessions.into_iter().take(10).flat_map(|s| all.iter().filter(move |(of, _)| of == s).take(LINES)).cloned().collect()
    };
    let wanted = ["cart", "CART3", "commit cart1", "file", "Cart2 7", "nowhere"].map(|q| (q, found(q)));
    drop(store);
    let new: Vec<Listed> = graph.sessions(&LiveMap::new()).unwrap().into_iter().map(|s| (s.id, s.title, s.project, s.at, s.latest.line)).collect();
    assert!(new.len() > 60);
    assert_eq!(new, old);
    for (query, want) in wanted {
        let hits = graph.search(query, &HashSet::new()).unwrap().into_iter().flat_map(|f| f.hits.into_iter().map(move |h| (f.session.clone(), h)));
        assert_eq!(hits.filter(|(_, h)| h.message.is_none()).map(|(s, h)| (s, h.text.replace(['\u{2}', '\u{3}'], ""))).collect::<Vec<_>>(), want, "{query}");
    }
}

#[test]
fn a_sub_agent_works_only_while_the_facts_say_so() {
    let live = |started_at| LiveSession { started_at, ..LiveSession::default() };
    let now = 100_000;
    for (body, at, open, want) in [
        ("ended\nExplore", now, Some(live(Some(0))), SubAgentState::Finished),
        ("ended", now, None, SubAgentState::Finished),
        ("0", now - 5, Some(live(Some(0))), SubAgentState::Working),
        ("0", now - 5, Some(live(None)), SubAgentState::Working),
        ("0", now - 5, None, SubAgentState::Unknown),
        // Silent for an hour: a tool can take that long, a model cannot.
        ("2", now - 3600, Some(live(Some(0))), SubAgentState::Working),
        ("0", now - 3600, Some(live(Some(0))), SubAgentState::Unknown),
        ("2", now - 3600, Some(live(None)), SubAgentState::Unknown),
        // While the session waits itself, a tool that long was cut off.
        ("2", now - 3599, Some(LiveSession { busy: Some(false), ..live(Some(0)) }), SubAgentState::Working),
        ("2", now - 3600, Some(LiveSession { busy: Some(false), ..live(Some(0)) }), SubAgentState::Unknown),
        // From before the session was opened again.
        ("2", now - 5, Some(live(Some(now - 1))), SubAgentState::Unknown),
        ("nonsense", 0, Some(live(Some(0))), SubAgentState::Unknown),
    ] {
        assert_eq!(agent_state(body, at, now, open.as_ref()), want, "{body} {at} {open:?}");
    }
}

#[test]
fn three_hundred_sub_agents_are_listed_quickly_and_working_ones_first() {
    let graph = graph("agents");
    let mut store = graph.store();
    let now: String = store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| r.get(0)).unwrap();
    let tx = store.conn.transaction().unwrap();
    for session in ["a", "b"] {
        for i in 0..300 {
            let (id, session) = (format!("subagent:{session}/{i}"), format!("session:{session}"));
            let state = if i % 100 == 7 { "1" } else { "ended" };
            put_node(&tx, &id, "subagent", &format!("Task {i}"), &format!("{state}\nExplore"), &now).unwrap();
            put_edge(&tx, &id, "part_of", &session, &format!("2026-02-01T{:02}:{:02}:00Z", i / 60, i % 60)).unwrap();
            for n in 0..20 {
                put_node(&tx, &format!("file:p:{n}"), "file", &format!("src/{n}.rs"), "", &now).unwrap();
                put_edge(&tx, &id, "edited", &format!("file:p:{n}"), &now).unwrap();
            }
            for n in 0..if i == 7 { 70 } else { 2 } {
                put_node(&tx, &format!("sub{id}:{n}"), "submessage", "assistant", "Text about coupons", &now).unwrap();
                put_edge(&tx, &format!("sub{id}:{n}"), "said_in", &id, &now).unwrap();
            }
        }
    }
    for parent in ["subagent:a/7", "subagent:b/7", "subagent:a/none"] {
        put_edge(&tx, "subagent:a/8", "started_by", parent, &now).unwrap();
    }
    tx.commit().unwrap();

    let live = LiveMap::from([("session:a".into(), LiveSession::default()), ("session:c".into(), LiveSession::default())]);
    let begun = std::time::Instant::now();
    let agents = sub_agents(&store.conn, "session:a", live.get("session:a")).unwrap();
    let listed = begun.elapsed();
    let working = agents_working(&store.conn, &live).unwrap();
    println!("300 sub-agents: listed in {listed:?}, counted in {:?}", begun.elapsed() - listed);
    assert!(cfg!(debug_assertions) || listed.as_millis() < 30, "{listed:?}");
    assert_eq!(working, HashMap::from([("session:a".into(), 3)]), "not the ones of a closed session");
    assert_eq!(agents.iter().take(4).map(|a| a.task.as_str()).collect::<Vec<_>>(), ["Task 207", "Task 107", "Task 7", "Task 299"]);
    assert_eq!((agents.len(), agents[0].files, agents[0].commits, agents[0].role.as_str()), (300, 20, 0, "Explore"));
    let nested: Vec<_> = agents.iter().filter_map(|a| Some((a.id.as_str(), a.parent.as_deref()?))).collect();
    assert_eq!(nested, [("subagent:a/8", "subagent:a/7")]);

    let page = messages(&store.conn, "subagent:a/7", Place::Latest).unwrap();
    assert_eq!((page.messages.len(), page.older, files(&store.conn, "subagent:a/7").unwrap().len()), (60, true, 20));
    drop(store);
    // Many messages of sub-agents, and still only sessions here.
    assert_eq!(graph.sessions(&live).unwrap().len(), 3);
    assert_eq!(graph.search("coupons", &HashSet::new()).unwrap()[0].more, Some(148));
}

#[test]
fn a_line_is_plain_text() {
    assert_eq!(lines("```rust\n\n## The **cart** uses `cents`\n\n- more?\n").collect::<Vec<_>>(), ["The cart uses cents", "more?"]);
    let long = format!("{}. And the old orders?", "word ".repeat(30));
    assert_eq!(ending(long), "And the old orders?");
    assert_eq!(ending("Done. More?".into()), "Done. More?");
}

#[test]
fn an_older_search_does_not_stop_the_newest() {
    let graph = graph("turns");
    let older = graph.search_turn(|| assert!(graph.latest_search.try_lock().is_err(), "a newer one waits until this one has stopped the others"));
    assert_eq!(graph.search_turn(|| {}), older + 1);
}

#[test]
fn the_list_and_an_opened_session_do_not_wait_for_each_other() {
    let graph = graph("connections");
    let _opened = graph.store();
    assert_eq!(graph.sessions(&LiveMap::new()).unwrap().len(), 3);
}

#[test]
fn folders_that_are_gone_are_not_offered() {
    let graph = graph("folders");
    let found = folders(&graph.store().conn).unwrap();
    assert_eq!(found, [Folder { project: "me/new".into(), path: "/".into() }]);
}

#[test]
fn a_worktree_does_not_take_the_place_of_its_project() {
    let graph = graph("worktree folders");
    let dir = std::env::temp_dir().join(format!("agentmind-graph-worktree-{}", std::process::id()));
    let (main, side) = (dir.join("shop"), dir.join("side"));
    for folder in [main.join(".git/worktrees/side"), side.clone()] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(main.join(".git/worktrees/side/HEAD"), "ref: refs/heads/me/cart\n").unwrap();
    std::fs::write(side.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/side").display())).unwrap();
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let place = |session: &str, cwd: &Path, worktree: &str| {
        graph.store().conn.execute("UPDATE source SET cwd = ?2, worktree = ?3 WHERE session = ?1", [session, &text(cwd), worktree]).unwrap();
    };
    place("a", &main, "");
    place("b", &side, "");
    assert_eq!(folders(&graph.store().conn).unwrap(), [Folder { project: "me/new".into(), path: text(&main) }], "although the other one is newer");
    let marks = || -> Vec<_> {
        let sessions = graph.sessions(&LiveMap::new()).unwrap();
        sessions.into_iter().filter(|s| s.project == "me/new").map(|s| (s.id, s.worktree.map(|w| (w.main, w.branch)))).collect()
    };
    let mark = || Some((Some(main.clone()), Some("me/cart".to_string())));
    assert_eq!(marks(), [("session:b".to_string(), mark()), ("session:a".to_string(), None)]);
    place("a", &main, &text(&side));
    assert_eq!((marks()[1].1.clone(), folder(&graph.main, "session:a").unwrap()), (mark(), Some(side.clone())), "it moved there");
    std::fs::remove_dir_all(&side).unwrap();
    assert_eq!((marks()[1].1.clone(), folder(&graph.main, "session:a").unwrap()), (None, Some(main.clone())), "and that is gone");
    std::fs::remove_dir_all(dir).unwrap();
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
    // The same when the page starts there.
    assert_eq!(read(Place::After(all[0].key))[..], all[1..]);
    assert_eq!(read(Place::From(all[1].key))[..], all[1..]);
    assert!(all[1].worked && !all[2].worked, "nothing takes four minutes without a step");
    let made: Vec<_> = changed(&store.conn, all[1].key).unwrap().into_iter().map(|step| (step.kind, step.text, step.more)).collect();
    assert_eq!(made, [(Kind::Changed, "src/cart.rs".into(), String::new()), (Kind::Committed, "Round once".into(), "1a2b3c4".into())]);
    assert_eq!(owner(&store.conn, all[1].key).unwrap(), "session:b");

    // What the reader notes about thoughts, steps and turns.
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
    let all = read(Place::Latest);
    let thought = |title: &str, ms, text| Some(Thought { title: title.into(), ms, text });
    assert_eq!(all.iter().map(|m| m.thought.clone()).collect::<Vec<_>>(), [None, thought("Counting", Some(3500), true), thought("", None, false)]);
    assert!(all[2].worked);
    assert_eq!(all.iter().map(|m| m.ended.as_ref().and_then(|ended| ended.seconds)).collect::<Vec<_>>(), [None, None, Some(301)]);

    // Where its agent can go on from.
    let ids = |path: &str| -> Vec<Option<String>> {
        store.conn.execute("UPDATE source SET path = ?1 WHERE session = 'b'", [path]).unwrap();
        read(Place::Latest).into_iter().map(|m| m.id).collect()
    };
    let [first, middle, last] = ["0", "1", "2"].map(|id| Some(id.to_string()));
    assert_eq!(ids("/x/b.jsonl"), [first.clone(), middle, last.clone()]);
    assert_eq!(ids("/x/rollout-b.jsonl"), [first, None, last], "Codex cuts only between two turns");
    assert_eq!(ids("/x/events.jsonl"), [None, None, None]);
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
}

#[test]
fn search_finds_messages_commits_and_half_typed_words() {
    let graph = graph("search");
    let found = graph.search("coup", &HashSet::new()).unwrap();
    // The commit, and two of the 150 messages.
    assert_eq!((found.len(), found[0].session.as_str(), found[0].more), (1, "session:a", Some(148)));
    let hits = &found[0].hits;
    assert_eq!((hits.len(), hits[0].kind.as_str(), hits[0].message), (3, "commit", None));
    assert!(hits[1].message.is_some() && hits[1].text.contains("\u{2}coupons\u{3}"), "{}", hits[1].text);
    assert!(hits[0].text.ends_with("Add \u{2}coupons\u{3}"), "{}", hits[0].text);
    assert_eq!(marked("src/Cart.rs, cartons and Übercart", "cart"), "src/\u{2}Cart\u{3}.rs, \u{2}cartons\u{3} and Über\u{2}cart\u{3}");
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
    let found = |query: &str| graph.search(query, &HashSet::new()).unwrap().iter().map(|f| format!("{} {} {:?}", f.session, f.hits.len(), f.more)).collect::<Vec<_>>();
    // Of two equal ones the newer comes first.
    assert_eq!(found("coupons"), ["session:a 3 Some(148)", "session:c 1 Some(0)", "session:b 1 Some(0)"]);
    assert_eq!(found("basket"), ["session:b 3 Some(2)"]);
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
