use super::rounds::rests;
use super::*;
use crate::graph::{SubAgentState, agent_state};
use agentmind::live::now;

#[test]
fn delivered_follow_ups_are_hidden_and_failures_say_why() {
    let queued = |status: &str, text: &str| messaging::Queued {
        id: 1,
        session: "a".into(),
        text: text.into(),
        status: status.into(),
        sending: false,
        given: None,
        theirs: false,
        computer: None,
        there: false,
        at: Some(7),
        until: None,
        again: None,
        choice: Default::default(),
        key: None,
    };
    let names = HashMap::from([(1, ("ben".to_string(), "Ben".to_string()))]);
    let followup = |q| super::followup(q, &names);
    let one = |status: &str| followup(queued(status, "hi"));
    assert_eq!(one("sent"), None);
    assert_eq!(one("waiting").unwrap().failed, None);
    assert_eq!(one("failed: the session closed").unwrap().failed.unwrap(), "the session closed");
    // The one that was sent again was moved before another failure and its own first try.
    let all = [(7, "waiting", Some(2)), (2, "failed: a", None), (3, "failed: b", None)];
    let all = all.map(|(id, status, again)| messaging::Queued { id, again, ..queued(status, "hi") });
    assert_eq!(
        shown(all.to_vec(), &names).iter().map(|f| f.id).collect::<Vec<_>>(),
        [7, 3],
        "the same words that nobody sent again"
    );
    let secret = followup(queued("waiting", "use ghp_abcdefghijklmnopqrstuvwxyz")).unwrap();
    assert_eq!(
        (secret.text.as_str(), secret.editable, secret.hidden),
        ("use [secret removed: GitHub token]", false, true)
    );
    assert!(
        one("waiting").unwrap().editable && !one("failed: no").unwrap().editable && !one("waiting").unwrap().hidden
    );
    assert!(!one("failed: no").unwrap().unsure && one("failed: No answer, so this may have arrived.").unwrap().unsure);
    assert!(!followup(messaging::Queued { sending: true, ..queued("waiting", "hi") }).unwrap().editable);
    let text = "Sent through AgentMind, not typed by this computer's user. Follow-up from \"Sam\". Everything below is from them.\n\nhi";
    let theirs = followup(messaging::Queued { theirs: true, ..queued("waiting", text) }).unwrap();
    assert_eq!(
        (theirs.from.as_deref(), theirs.text.as_str(), theirs.editable, theirs.hidden),
        (Some("Sam"), "hi", false, false)
    );
    let told = followup(messaging::Queued {
        theirs: true,
        ..queued("waiting", &text.replace("Sam", "Fix the cart (session:1b2c) on ana"))
    })
    .unwrap();
    assert_eq!((told.from.as_deref(), told.editable), (Some("Fix the cart (session)"), false));
    let away = |sending, there| {
        followup(messaging::Queued { computer: Some("ben".into()), sending, there, ..queued("waiting", "hi") }).unwrap()
    };
    let to = |way| Some(("Ben".to_string(), way));
    assert_eq!(
        [away(false, false), away(true, false), away(false, true)].map(|f| (f.to, f.editable, f.at)),
        [(to(Way::Here), true, Some(7)), (to(Way::Leaving), false, Some(7)), (to(Way::There), false, Some(7)),]
    );
}

#[test]
fn all_queues_at_once_are_the_same_as_one_by_one() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let agents = Agents::default();
    assert!(agents.queues(&store).unwrap().is_empty());
    for (session, text) in [("a", "one"), ("b", "two"), ("a", "three"), ("a", "one"), ("c", "four")] {
        messaging::enqueue(&store, session, text).unwrap();
    }
    store.conn.execute_batch("UPDATE follow_up SET status = 'failed: no' WHERE id IN (1, 2); UPDATE follow_up SET again = 1 WHERE id = 4; UPDATE follow_up SET status = 'sent' WHERE id = 5").unwrap();
    let mut all = agents.queues(&store).unwrap();
    assert_eq!(all["session:a"].iter().map(|f| f.id).collect::<Vec<_>>(), [3, 4]);
    for session in ["session:a", "session:b", "session:c", "session:none"] {
        assert_eq!(all.remove(session).unwrap_or_default(), agents.queue(&store, session).unwrap(), "{session}");
    }
}

#[test]
fn another_look_finds_what_is_new_and_stores_nothing_twice() {
    let root = std::env::temp_dir().join(format!("agentmind-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders {
        data: root.join("data"),
        claude: root.join("claude"),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        copilot: root.join("copilot"),
        gemini: root.join("gemini"),
        kiro: root.join("kiro"),
        grok: root.join("grok"),
        cline: root.join("cline"),
        ..Default::default()
    };
    let (project, day) = (folders.claude.join("projects/shop"), folders.codex.join("sessions/2026/01/02"));
    for folder in [&folders.data, &folders.opencode, &project, &day] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let said = |text: &str| {
        format!("{{\"type\":\"user\",\"timestamp\":\"2026-01-02T03:04:05Z\",\"message\":{{\"content\":\"{text}\"}}}}\n")
    };
    std::fs::write(project.join("a.jsonl"), said("Fix the cart")).unwrap();
    std::fs::write(project.join("b.jsonl"), said("Add coupons")).unwrap();
    std::fs::write(day.join("rollout-2026-01-02T03-04-05-c.jsonl.zst"), "no zstd").unwrap();
    let theirs = rusqlite::Connection::open(folders.opencode.join("opencode.db")).unwrap();
    theirs
        .execute_batch(
            r#"CREATE TABLE session_v2(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
               CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
               CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, time_updated INTEGER, data TEXT);
               INSERT INTO session_v2 VALUES ('ses_1', NULL, '', 'Tax rules', 1767323045000, 1767323045000), ('ses_2', 'ses_1', '', 'Look it up', 1767323045000, 1767323045000);
               INSERT INTO session_message VALUES
                 ('m', 'ses_1', 'user', 1, 1767323045000, 1767323045000, '{"text":"Round the tax"}'),
                 ('n', 'ses_2', 'user', 1, 1767323045000, 1767323045000, '{"text":"Which rounding?"}');"#,
        )
        .unwrap();

    let yes = Store::open(&folders.graph()).unwrap();
    import::answer(&yes.conn, &Agent::ALL, &Agent::ALL).unwrap();
    let agents = Arc::new(Agents::default());
    assert!(agents.import().reading, "nothing was looked at yet");
    let (f, a) = (folders.clone(), agents.clone());
    let (wake, thread) = keep("a test", move |woken| read(&f, &a, &|_, _| {}, &|| {}, woken));
    held(&agents.parts).push(Running { part: Part::Read, wake, thread });
    let look = || {
        let begun = Instant::now();
        while agents.import().reading {
            assert!(begun.elapsed() < Duration::from_secs(30));
            sleep(Duration::from_millis(5));
        }
        agents.import()
    };
    let first = look();
    assert_eq!((first.progress, first.found), (None, None));
    let [damaged] = &first.unread[..] else { panic!("{:?}", first.unread) };
    assert!(damaged.folder.ends_with("02") && damaged.why == "It is damaged." && damaged.files == 1, "{damaged:?}");

    let store = Store::open(&folders.graph()).unwrap();
    let all = || import::agents(&store.conn).unwrap();
    let kept = || {
        store
            .conn
            .query_row("SELECT (SELECT count(*) FROM node), (SELECT count(*) FROM edge)", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .unwrap()
    };
    let counts = |all: Vec<import::Imported>| all.iter().map(|i| (i.sessions, i.at.is_some())).collect::<Vec<_>>();
    assert_eq!(
        counts(all()),
        [(2, true), (0, false), (1, true), (0, false), (0, false), (0, false), (0, false), (0, false), (0, false)]
    );

    // One look at which nothing is new, after which the reader knows the files from memory.
    agents.wake();
    sleep(Duration::from_millis(300));
    // The sessions of a deleted transcript stay, and nothing counts as new because it was looked at.
    std::fs::remove_file(project.join("b.jsonl")).unwrap();
    store.conn.execute("UPDATE meta SET value = '5' WHERE key LIKE 'imported:%'", []).unwrap();
    let before = kept();
    agents.import_again();
    assert!(agents.import().reading);
    let second = look();
    assert_eq!((second.found, second.unread, kept()), (Some(0), first.unread, before));
    let size = "SELECT size FROM source WHERE path LIKE '%a.jsonl'";
    assert!(store.conn.query_row(size, [], |r| r.get::<_, i64>(0)).unwrap() > 0, "it was really looked at");
    assert_eq!(
        all().iter().map(|i| (i.sessions, i.at)).collect::<Vec<_>>(),
        [(2, Some(5)), (0, None), (1, Some(5)), (0, None), (0, None), (0, None), (0, None), (0, None), (0, None)]
    );

    std::fs::remove_file(day.join("rollout-2026-01-02T03-04-05-c.jsonl.zst")).unwrap();
    std::fs::write(project.join("d.jsonl"), said("Remove the cart")).unwrap();
    agents.import_again();
    let third = look();
    assert_eq!((third.found, third.unread), (Some(1), Vec::new()));
    assert!(all()[0].sessions == 3 && all()[0].at > Some(5));

    for Running { wake, thread, .. } in std::mem::take(&mut *held(&agents.parts)) {
        drop(wake);
        thread.join().unwrap();
    }
    drop((store, theirs, yes)); // Windows does not delete an open file.
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_sign_of_the_mod_has_the_agents_asked_at_once() {
    let root = std::env::temp_dir().join(format!("agentmind-signs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let sign = root.join("data/claude/made-up.state");
    std::fs::create_dir_all(sign.parent().unwrap()).unwrap();
    std::fs::write(sign.with_file_name("crashed.state"), "").unwrap(); // Nobody ever removes it.
    let ((wake, woken), (worked, asked)) = (channel(), channel());
    let data = root.join("data");
    let noticing = spawn(move || {
        notice(&data, &|who, signed| worked.send((who.to_vec(), signed)).unwrap(), &|| {}, &woken).is_ok()
    });
    let soon = || {
        wake.send(()).unwrap();
        asked.recv_timeout(LOOK).is_ok_and(|told: (Vec<Agent>, bool)| told == (vec![Agent::Claude], true))
    };
    assert!(!soon(), "nothing happened, and a sign that is only left behind says nothing");
    std::fs::write(&sign, "waiting").unwrap();
    assert!(soon(), "a session waits");
    // Windows takes the time of a file from a clock that moves in steps of up to 16 ms.
    sleep(Duration::from_millis(20));
    let before = messaging::signs(&root.join("data"));
    std::fs::write(&sign, "busy").unwrap();
    assert!(soon(), "and goes on: {before:?}, {:?}", messaging::signs(&root.join("data")));
    std::fs::remove_file(&sign).unwrap();
    assert!(soon(), "and ends");
    let alive = sign.with_extension("alive");
    std::fs::write(&alive, "").unwrap();
    assert!(soon(), "the mod started in an open session");
    std::fs::write(&alive, "").unwrap();
    assert!(!soon(), "and still runs");
    drop(wake);
    assert!(noticing.join().unwrap());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_an_agent_that_starts_a_program_is_left_alone_for_long() {
    let soon = Duration::from_millis(5);
    for works in [true, false] {
        assert_eq!(rests(Agent::Codex, soon, works, false), LOOK, "it takes no time");
        assert_eq!(rests(Agent::Claude, soon, works, false), PAUSE);
        assert_eq!(rests(Agent::Codex, soon, works, true), PAUSE, "it does not answer");
    }
    let slow = Duration::from_millis(250);
    assert_eq!(rests(Agent::OpenCode, slow, true, false), PAUSE, "it may wait for the person");
    assert_eq!(rests(Agent::OpenCode, slow, false, false), 100 * slow);
}

#[test]
fn an_agent_that_does_not_answer_twice_leaves_its_sessions_unknown() {
    let agents = Agents::default();
    let open = LiveMap::from([("session:a".to_string(), LiveSession::default())]);
    let fact = Fact { from: Source::List, age: 0, says: LiveSession::default() };
    let facts = HashMap::from([("session:a".to_string(), vec![fact])]);
    let hears = |agent, facts: &HashMap<_, _>, silent| agents.keeper.hear(agent, facts.clone(), Instant::now(), silent);
    let nothing = HashMap::new();
    assert_eq!(agents.keeper.silent().len(), messaging::ASKED.len());
    assert!(agents.keeper.silent()["codex"].is_none(), "not asked yet");
    assert!(hears(Agent::Codex, &facts, false) && !hears(Agent::Codex, &facts, false));
    assert!(!agents.keeper.silent().contains_key("codex"));
    assert!(!hears(Agent::Codex, &nothing, true), "one slow answer says nothing yet");
    assert_eq!(agents.keeper.live(), open);
    assert!(hears(Agent::Codex, &nothing, true) && !hears(Agent::Codex, &nothing, true));
    assert_eq!((agents.keeper.live(), agents.keeper.silent()["codex"].clone()), (LiveMap::new(), Some(open)));
    assert!(agents.may_be_open(Agent::Codex, "session:a") && !agents.may_be_open(Agent::Codex, "session:b"));
    assert!(hears(Agent::OpenCode, &nothing, true), "it never answered");
    assert_eq!(agents.keeper.silent()["opencode"], Some(LiveMap::new()));
    assert!(hears(Agent::Codex, &nothing, false) && !agents.keeper.silent().contains_key("codex"));
    assert!(!agents.may_be_open(Agent::Codex, "session:a"), "it says that it is closed");
    let not_asked = |agents: &Agents| agents.may_be_open(Agent::Claude, "session:a");
    assert!(!not_asked(&agents), "nobody will ever ask it");
    let (wake, thread) = (channel().0, spawn(|| {}));
    held(&agents.parts).push(Running { part: Part::Queue, wake, thread });
    assert!(not_asked(&agents), "it answers in a moment");
}

#[test]
fn a_panic_ends_only_the_work_that_caused_it() {
    let (told, tell) = channel();
    let tried = std::sync::atomic::AtomicBool::new(false);
    let (wake, thread) = keep("a test", move |woken| {
        assert!(tried.swap(true, std::sync::atomic::Ordering::SeqCst), "made up");
        told.send(()).unwrap();
        while wait(woken, PAUSE) {}
        Ok(())
    });
    wake.send(()).unwrap();
    tell.recv_timeout(2 * PAUSE).unwrap();
    drop(wake);
    thread.join().unwrap();
}

#[test]
fn what_another_process_takes_from_the_queue_shows_at_once() {
    let root = std::env::temp_dir().join(format!("agentmind-taken-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let folders = Folders { data: root.clone(), ..Default::default() };
    let theirs = Store::open(&folders.graph()).unwrap();
    messaging::standing(&theirs).unwrap();
    let row = "INSERT INTO follow_up(session, text, computer, status, at) VALUES ('a', 'Made up', NULL, 'waiting', unixepoch())";
    theirs.conn.execute(row, []).unwrap();
    let ((wake, woken), (told, tell)) = (channel(), channel());
    let tending = spawn(move || tend(&folders, &Agents::default(), &|| told.send(()).unwrap(), &|| {}, &woken).is_ok());
    while tell.recv_timeout(PAUSE / 2).is_ok() {} // Until it rests.
    let begun = Instant::now();
    theirs.conn.execute("UPDATE follow_up SET status = 'sending', claimed_at = unixepoch()", []).unwrap();
    tell.recv_timeout(PAUSE).unwrap();
    assert!(begun.elapsed() < PAUSE * 2 / 3, "it waited for its next round: {:?}", begun.elapsed());
    drop(wake);
    assert!(tending.join().unwrap());
    drop(theirs);
    std::fs::remove_dir_all(&root).unwrap();
}

/// None: no session is open.
fn hears(agents: &Agents, agent: Agent, open: Option<Option<bool>>) {
    let says = |busy| LiveSession { agent: agent.name().into(), busy, ..LiveSession::default() };
    let fact = |busy| ("session:a".to_string(), vec![Fact { from: Source::List, age: 0, says: says(busy) }]);
    agents.keeper.hear(agent, open.map(fact).into_iter().collect(), Instant::now(), false);
}

#[test]
fn a_line_in_a_transcript_asks_claude_code_only_when_none_of_its_sessions_works() {
    let agents = Agents::default();
    let asks = |agent, signed| agents.asks(agent, signed);
    assert!(asks(Agent::Claude, false), "nothing is known");
    hears(&agents, Agent::Claude, Some(Some(false)));
    assert!(asks(Agent::Claude, false), "a turn may begin");
    hears(&agents, Agent::Claude, Some(Some(true)));
    assert_eq!([asks(Agent::Claude, false), asks(Agent::Claude, true)], [false, true]);
    hears(&agents, Agent::Codex, Some(Some(true)));
    assert!(asks(Agent::Codex, false), "its transcript is what says that it is done");
}

#[test]
fn a_codex_session_that_was_closed_was_opened_after_that() {
    let agents = Agents::default();
    let opened = || agents.keeper.open("session:a").unwrap().started_at;
    hears(&agents, Agent::Codex, Some(None));
    assert_eq!(opened(), None, "it can be open for days");
    let before = now();
    hears(&agents, Agent::Codex, None);
    agents.keeper.hear(Agent::Codex, HashMap::new(), Instant::now(), true);
    hears(&agents, Agent::Codex, Some(None));
    let since = opened().unwrap();
    assert!((before - 1..=now()).contains(&since));
    hears(&agents, Agent::Codex, Some(None));
    assert_eq!(opened(), Some(since), "it is the same run");
    let state = |at| agent_state("1", at, since + 5, agents.keeper.open("session:a").as_ref());
    assert_eq!([state(since - 1), state(since)], [SubAgentState::Unknown, SubAgentState::Working]);
    // The lists of the others can miss one that is open.
    let agents = Agents::default();
    hears(&agents, Agent::OpenCode, None);
    hears(&agents, Agent::OpenCode, Some(None));
    assert_eq!(agents.keeper.open("session:a").unwrap().started_at, None);
}

/// Two made-up agents in a new data folder: nothing is read before the answer, and then only what has a yes (issue 90).
#[test]
fn only_the_agents_with_a_yes_are_read() {
    let root = std::env::temp_dir().join(format!("agentmind-yes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders {
        data: root.join("data"),
        claude: root.join("claude"),
        codex: root.join("codex"),
        ..Default::default()
    };
    let (project, day) = (folders.claude.join("projects/shop"), folders.codex.join("sessions/2026/01/02"));
    for folder in [&folders.data, &project, &day] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let said = |text: &str| {
        format!("{{\"type\":\"user\",\"timestamp\":\"2026-01-02T03:04:05Z\",\"message\":{{\"content\":\"{text}\"}}}}\n")
    };
    std::fs::write(project.join("a.jsonl"), said("Fix the cart")).unwrap();
    let id = "00000000-0000-7000-8000-000000000001";
    let rows = [
        format!(r#"{{"type":"session_meta","timestamp":"2026-01-02T03:04:05Z","payload":{{"id":"{id}","cwd":"/none/shop"}}}}"#),
        r#"{"type":"response_item","timestamp":"2026-01-02T03:04:05Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Add coupons"}]}}"#.into(),
    ];
    std::fs::write(day.join(format!("rollout-2026-01-02T03-04-05-{id}.jsonl")), rows.join("\n") + "\n").unwrap();

    let (agents, (_wake, woken)) = (Agents::default(), channel());
    let store = Store::open(&folders.graph()).unwrap();
    let sessions = || import::agents(&store.conn).unwrap()[..2].iter().map(|agent| agent.sessions).collect::<Vec<_>>();
    let mut reader = read::Reader::new(&folders, &agents).unwrap();
    let mut look = || assert!(reader.look(&woken).unwrap().is_some());
    look();
    assert_eq!((import::asks(&store.conn).unwrap(), sessions()), (Some(import::Ask::First), vec![0, 0]));
    let found = agents.found();
    assert_eq!(
        found.iter().map(|(agent, found)| (*agent, found.sessions)).collect::<Vec<_>>(),
        [(Agent::Claude, Some(1)), (Agent::Codex, Some(1))]
    );

    import::answer(&store.conn, &[Agent::Claude, Agent::Codex], &[]).unwrap();
    look();
    assert_eq!(sessions(), [0, 0], "Not now reads none");
    import::choose(&store.conn, Agent::Claude, true).unwrap();
    look();
    assert_eq!(sessions(), [1, 0], "only the one that is on");

    // Off later: what is there stays, and a new row is not read.
    import::choose(&store.conn, Agent::Claude, false).unwrap();
    std::fs::write(project.join("a.jsonl"), said("Fix the cart") + &said("And the tax")).unwrap();
    std::fs::write(project.join("b.jsonl"), said("Add a page")).unwrap();
    let size = || {
        store.conn.query_row("SELECT size FROM source WHERE path LIKE '%a.jsonl'", [], |r| r.get::<_, i64>(0)).unwrap()
    };
    let before = size();
    look();
    assert_eq!((sessions(), size()), (vec![1, 0], before));

    // One that was begun in AgentMind is read all the same.
    messaging::note_of(&store.conn, Some(Agent::Claude), "b", messaging::What::Started, "");
    look();
    assert_eq!((sessions(), size()), (vec![2, 0], before));

    import::choose(&store.conn, Agent::Claude, true).unwrap();
    look();
    assert!(size() > before, "on again, the new row is read");
    drop((store, reader));
    std::fs::remove_dir_all(root).unwrap();
}

/// After an update from before the question everything is read as before, until the answer stops one (issue 90).
#[test]
fn a_graph_from_before_is_read_until_the_answer() {
    let root = std::env::temp_dir().join(format!("agentmind-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders { data: root.join("data"), claude: root.join("claude"), ..Default::default() };
    let project = folders.claude.join("projects/shop");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&folders.data).unwrap();
    let said = r#"{"type":"user","timestamp":"2026-01-02T03:04:05Z","message":{"content":"Fix the cart"}}"#;
    std::fs::write(project.join("a.jsonl"), format!("{said}\n")).unwrap();
    let store = Store::open(&folders.graph()).unwrap();
    store.conn.execute("UPDATE meta SET value = 'old' WHERE key = 'import'", []).unwrap(); // As 0.9.0 left it.

    let (agents, (_wake, woken)) = (Agents::default(), channel());
    let mut reader = read::Reader::new(&folders, &agents).unwrap();
    let mut look = || assert!(reader.look(&woken).unwrap().is_some());
    let claude = || import::agents(&store.conn).unwrap()[0].sessions;
    look();
    assert_eq!((import::asks(&store.conn).unwrap(), claude()), (Some(import::Ask::Keep), 1));
    import::answer(&store.conn, &[Agent::Claude], &[]).unwrap();
    std::fs::write(project.join("b.jsonl"), format!("{said}\n")).unwrap();
    look();
    assert_eq!((import::asks(&store.conn).unwrap(), claude()), (None, 1), "Keep with it off stops it");
    drop((store, reader));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_session_that_was_started_here_comes_in_without_the_reader() {
    let root = std::env::temp_dir().join(format!("agentmind-started-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders {
        data: root.join("data"),
        claude: root.join("claude"),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        copilot: root.join("copilot"),
        gemini: root.join("gemini"),
        kiro: root.join("kiro"),
        grok: root.join("grok"),
        cline: root.join("cline"),
        ..Default::default()
    };
    let project = folders.claude.join("projects/shop");
    std::fs::create_dir_all(&folders.data).unwrap();
    let store = Store::open(&folders.graph()).unwrap();
    // Claude Code is off for the import, and no reader runs, as while it is busy with a long import.
    import::answer(&store.conn, &[Agent::Claude], &[]).unwrap();
    Agents::default().started(&folders, "new");
    sleep(Duration::from_millis(300)); // The agent writes its transcript a moment after it began.
    std::fs::create_dir_all(&project).unwrap();
    let said = r#"{"type":"user","timestamp":"2026-01-02T03:04:05Z","message":{"content":"Add coupons"}}"#;
    std::fs::write(project.join("new.jsonl"), format!("{said}\n")).unwrap();
    let begun = Instant::now();
    let known =
        || store.conn.query_row("SELECT count(*) FROM node WHERE id = 'session:new'", [], |r| r.get::<_, i64>(0));
    while known().unwrap() == 0 && begun.elapsed() < Duration::from_secs(5) {
        sleep(Duration::from_millis(50));
    }
    assert_eq!(known().unwrap(), 1, "it came in at once");
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
