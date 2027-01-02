use super::here::{began, own};
use super::*;
use agentmind::team::Peer;
use agentmind_messaging::Agent;
use agentmind_sync::Live;

#[test]
fn a_computer_that_forgot_this_one_is_new_only_once() {
    let near = |link| {
        [Near {
            peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() },
            link,
            live: Live::default(),
        }]
    };
    let mut gone = HashSet::new();
    let new = [Link::Online, Link::Removed, Link::Removed, Link::Online, Link::Removed]
        .map(|link| newly_gone(&near(link), &mut gone).len());
    assert_eq!(new, [0, 1, 0, 0, 1]);
}

#[test]
fn a_worktree_there_is_known_also_when_that_computer_is_offline() {
    let dir = std::env::temp_dir().join(format!("agentmind-trees-{}", std::process::id()));
    let (tree, main) = (dir.join("tree"), dir.join("shop"));
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(main.join(".git/worktrees/tree")).unwrap();
    std::fs::write(tree.join(".git"), "gitdir: ../shop/.git/worktrees/tree\n").unwrap();
    std::fs::write(main.join(".git/worktrees/tree/HEAD"), "ref: refs/heads/fix/cart\n").unwrap();
    let sources =
        [("a", tree.clone()), ("b", tree), ("c", main)].map(|(id, folder)| (own(id), (Agent::Claude, folder)));
    let live = Live { worktrees: graph::worktrees(&sources.into()), version: "0.9.1".into(), ..Live::default() };
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    note_open(
        &store,
        &Near {
            peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() },
            link: Link::Online,
            live,
        },
        &mut HashMap::new(),
    );
    assert_eq!(worktrees_on(&store, "ben"), ["a", "b"].map(|id| (id.into(), Some("fix/cart".into()))).into());
    assert!(worktrees_on(&store, "cy").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_request_that_may_have_arrived_goes_again_under_its_name() {
    let store = Arc::new(Mutex::new(Store::open(Path::new(":memory:")).unwrap()));
    let others = Others::new(sync::internet(), Arc::default());
    let team = Team::open(Path::new("none"), store, (), sync::internet());
    *held(&others.running) = Some((Arc::new(Runtime::new().unwrap()), team));
    let send = |fails: Option<sync::Error>| {
        let mut used = String::new();
        let done = others.send(["ben", "/work/shop", "hi"], async |_, id| {
            used = id.into();
            fails.map_or(Ok(String::new()), Err)
        });
        (used, done)
    };
    let (first, why) = send(Some(sync::Error::Unsure("It dropped.".into())));
    assert_eq!(why.unwrap_err(), "It dropped. It is safe to try again.");
    // Nobody was asked, or not reached, so what may have arrived is still the first request.
    held(&others.near).0 = vec![Near { link: Link::Offline, ..ben(Live::default()) }];
    assert_eq!(send(None).0, "");
    held(&others.near).0.clear();
    assert_eq!(send(Some(sync::Error::Cut { link: Link::Offline, why: "Ben is offline.".into() })).0, first);
    let (again, _) = send(Some("Ben said no.".into()));
    assert_eq!(again, first);
    assert_ne!(send(None).0, first);
}

#[test]
fn a_follow_up_that_may_have_arrived_says_so_when_this_computer_was_removed() {
    let why = |again| match outcome(Delivery::NotSent(Link::Removed), again) {
        Outcome::Failed(why) => why,
        _ => panic!("it cannot arrive any more"),
    };
    assert!(why(false).ends_with("needs a new invite."));
    assert!(why(true).contains("needs a new invite. This may have arrived"));
}

fn ben(live: Live) -> Near {
    let peer = Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
    Near { peer, link: Link::Online, live }
}

fn here(agents: &Arc<Agents>) -> Here {
    let team = Arc::new(Others::new(sync::internet(), Default::default()));
    Here {
        starts: Starts { folders: Folders::default(), agents: agents.clone(), team },
        choices: Default::default(),
        wishes: Default::default(),
        marks: Default::default(),
        folders: Folders::default(),
        store: Arc::new(Mutex::new(Store::open(Path::new(":memory:")).unwrap())),
        agents: agents.clone(),
        offer: Mutex::default(),
        works: Works::default(),
        background: Mutex::default(),
        answering: Semaphore::new(ANSWERING),
    }
}

/// Issue 125: it was known there only by its sessions.
#[test]
fn an_installed_agent_starts_on_another_device_before_its_first_session_there() {
    let agents = Arc::new(Agents::default());
    let here = here(&agents);
    let starts = || sync::Handler::live(&here).starts;
    assert!(starts().is_empty());
    agents.set_goes_on(Agent::Codex, Ok(true));
    agents.set_goes_on(Agent::Claude, Ok(false));
    agents.note_start(Agent::Cursor, true);
    assert_eq!(starts(), ["codex", "cursor"]);
    let source = "INSERT INTO source(path, offset, session, cwd, title, custom_title)
                  VALUES ('/made/up/rollout-1.jsonl', 0, 'c-1', '/work/shop', '', 0)";
    held(&here.store).conn.execute(source, []).unwrap();
    *held(&here.offer) = None;
    let live = sync::Handler::live(&here);
    assert_eq!((live.agents, live.starts), (vec!["codex".to_string()], vec!["cursor".to_string()]), "named once");
}

#[test]
fn an_agent_that_does_not_answer_here_is_named_to_the_team() {
    let agents = Arc::new(Agents::default());
    let here = here(&agents);
    let looks = || sync::Handler::live(&here).looks;
    for agent in messaging::ASKED {
        agents.set_goes_on(agent, Ok(true));
    }
    assert!(looks().contains(&"claude".to_string()), "whether it goes on does not say what is open");
    agents.set_open("session:a", Default::default());
    assert!(!looks().contains(&"claude".to_string()) && looks().contains(&"codex".to_string()));
}

#[test]
fn what_was_open_there_stays_noted_until_all_agents_there_have_answered() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let mut noted = HashMap::new();
    let mut open = |sessions: &[&str], looks: &[&str]| {
        let session = |id: &&str| sync::LiveSession { session: id.to_string(), can_send: true, ..Default::default() };
        let live = Live {
            sessions: sessions.iter().map(session).collect(),
            looks: looks.iter().map(|name| name.to_string()).collect(),
            ..Live::default()
        };
        note_open(&store, &ben(live), &mut noted);
        last_open_on(&store, "ben").map(|open| open.into_keys().collect::<Vec<_>>().join(" "))
    };
    assert_eq!(open(&[], &["codex"]), None, "nothing is known");
    assert_eq!(open(&["a"], &[]).unwrap(), "a");
    assert_eq!(open(&["b"], &["codex"]).unwrap(), "a b");
    assert_eq!(open(&["b"], &[]).unwrap(), "b");
}

#[test]
fn who_began_a_session_there_is_known_here_also_when_that_computer_is_offline() {
    let by = |by: &str, on: Option<&str>| sync::Began { by: by.into(), on: on.map(String::from) };
    let began =
        [("a", by("lead", None)), ("b", by("lead", Some("cy"))), ("c", by("lead", Some("me"))), ("d", by("-x", None))];
    let live =
        Live { began: began.map(|(own, by)| (own.to_string(), by)).into(), version: "0.9.1".into(), ..Live::default() };
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    note_open(&store, &ben(live), &mut HashMap::new());
    note_open(&store, &ben(Live::default()), &mut HashMap::new());
    assert_eq!(began_on(&store, "ben").len(), 3, "a Live that has not come yet keeps what was said");
    let computers = HashMap::from([(1, ("ben".to_string(), "Ben".to_string())), (2, ("cy".into(), "Cy".into()))]);
    let kept = began_on(&store, "ben");
    let here = |own: &str| began_here(&kept, 1, own, &computers);
    assert_eq!(here("a").as_deref(), Some("session:@1/lead"), "on the same device");
    assert_eq!(here("b").as_deref(), Some("session:@2/lead"), "on a third one");
    assert_eq!([here("c"), here("d"), here("e")], [None, None, None], "this one, a wrong id, and an unknown session");
}

#[test]
fn a_device_tells_who_began_its_own_sessions_and_nothing_of_the_others() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    messaging::starters(&store).unwrap();
    store.admit("ben").unwrap();
    let ben = store.theirs("ben", "lead").unwrap();
    let rows = [("kid", "session:lead"), ("other", ben.as_str()), (&ben["session:".len()..], "session:lead")];
    for (session, told) in rows {
        let sql = "INSERT INTO follow_up(session, text, told, began, status) VALUES (?1, '', ?2, 1, 'sent')";
        store.conn.execute(sql, [session, told]).unwrap();
    }
    let by = |on: Option<&str>| sync::Began { by: "lead".into(), on: on.map(String::from) };
    assert_eq!(began(&store), [("kid".to_string(), by(None)), ("other".to_string(), by(Some("ben")))].into());
}

/// Issue 125: a finished session of the terminal got the reason of VS Code.
#[test]
fn a_device_without_the_copilot_command_says_so_of_the_sessions_of_the_terminal() {
    let root = std::env::temp_dir().join(format!("agentmind-copilot-{}", std::process::id()));
    let agents = Arc::new(Agents::default());
    let here = here(&agents);
    copilots(&root, &here);
    assert!(sync::Handler::live(&here).stuck.is_empty(), "nobody has looked for the command yet");
    agents.set_goes_on(Agent::Copilot, Ok(false));
    let stuck = [(messaging::facts::NO_COPILOT.to_string(), vec!["terminal".to_string()])];
    assert_eq!(sync::Handler::live(&here).stuck, stuck.into());
    agents.set_goes_on(Agent::Copilot, Ok(true));
    assert!(sync::Handler::live(&here).stuck.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// Issue 125: only the list of the finished ones went there.
#[test]
fn an_open_copilot_session_of_vs_code_can_be_forked_from_another_device() {
    let root = std::env::temp_dir().join(format!("agentmind-fork-there-{}", std::process::id()));
    let agents = Arc::new(Agents::default());
    let here = here(&agents);
    copilots(&root, &here);
    let copies = || sync::Handler::live(&here).copies;
    assert!(copies().is_empty(), "VS Code makes the copy, and only of one that is open");
    let open =
        |session: &str| sync::LiveSession { agent: "copilot".into(), session: session.into(), ..Default::default() };
    agents.set_open("session:editor", open("editor"));
    assert_eq!(copies(), ["editor"]);
    agents.set_open("session:terminal", open("terminal"));
    assert!(copies().is_empty(), "the terminal has no way to copy one");
    std::fs::remove_dir_all(root).unwrap();
}

/// Two finished ones, of which VS Code wrote the second.
fn copilots(root: &Path, here: &Here) {
    for (session, about) in [("terminal", ""), ("editor", "client_name: vscode-agent-host\n")] {
        let folder = root.join("session-state").join(session);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("workspace.yaml"), about).unwrap();
        let source = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/work/shop', '', 0)";
        held(&here.store).conn.execute(source, [folder.join("events.jsonl").to_str().unwrap(), session]).unwrap();
    }
}

/// The giver of work on one device, with a made-up session `a`, and the session `b` of Ben's device as `@1/b`. Returns
/// the number of the work, which arrived in `b` a minute ago.
fn gave_work() -> (Store, i64) {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["ben".into()], &[]).unwrap();
    for id in ["a", "@1/b"] {
        let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Work', '', '2026-01-01T00:00:00Z')";
        store.conn.execute(sql, [id]).unwrap();
    }
    let (number, _) =
        messaging::tell(&store, &Default::default(), Some("a"), "/work", "session:@1/b", "Fix it", true).unwrap();
    let text = messaging::queued(&store, "@1/b").unwrap().remove(0).text;
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE id = ?1", [number]).unwrap();
    says(&store, "@1/b", "user", &text, 60);
    (store, number)
}

/// Seconds ago.
fn says(store: &Store, session: &str, who: &str, text: &str, ago: i64) {
    let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('message:' || ?1 || ?3 || ?4, 'message', ?3, ?2,
               strftime('%Y-%m-%dT%H:%M:%fZ', unixepoch() - ?4, 'unixepoch'))";
    store.conn.execute(sql, rusqlite::params![session, text, who, ago]).unwrap();
    let sql = "INSERT INTO edge(src, rel, dst, at) SELECT id, 'said_in', 'session:' || ?1, at FROM node WHERE id = 'message:' || ?1 || ?2 || ?3";
    store.conn.execute(sql, rusqlite::params![session, who, ago]).unwrap();
}

/// What Ben's device says of its session `b`, and what the device of the giver makes of it.
fn heard_from_ben(there: &Here, store: &Store, number: i64) -> String {
    let near = [ben(sync::Handler::live(there))];
    crate::states::note_states(store, &Agents::default(), &near, &mut None).unwrap();
    store.read(&format!("tell:{number}"), None, "a", "agentmind").unwrap()
}

/// Issue 132: it was "it seems done".
#[test]
fn work_that_failed_on_another_device_says_why_in_the_words_of_its_agent() {
    let agents = Arc::new(Agents::default());
    let there = here(&agents);
    agents.set_open("session:b", sync::LiveSession { session: "b".into(), busy: Some(false), ..Default::default() });
    agentmind::turns::fails(&held(&there.store).conn, "b", "The made-up tool broke, password=zebrafish1").unwrap();
    let (store, number) = gave_work();
    let says = heard_from_ben(&there, &store, number);
    assert!(says.contains("Failed: The made-up tool broke, password=[secret removed"), "{says}");
}

/// Issue 132: the end was only guessed from the quiet.
#[test]
fn work_on_another_device_ends_where_its_agent_wrote_the_end() {
    let agents = Arc::new(Agents::default());
    let there = here(&agents);
    agents.set_open("session:b", sync::LiveSession { session: "b".into(), busy: Some(false), ..Default::default() });
    let (store, number) = gave_work();
    says(&store, "@1/b", "assistant", "Both work", 40);
    let sql = "INSERT INTO turn_time(owner, ended, ms, exact) SELECT dst, at, 1000, 1 FROM edge WHERE src = 'message:@1/bassistant40'";
    let ended = |store: &Store| store.conn.execute(sql.replace("@1/b", "b").as_str(), []).unwrap();
    says(&held(&there.store), "b", "assistant", "Both work", 40);
    ended(&held(&there.store));
    let says = heard_from_ben(&there, &store, number);
    assert!(says.contains("> state: Answered\n") && says.contains("Both work"), "{says}");
}

/// Issue 132, left from 127.1: the words before the cut-off were its answer.
#[test]
fn work_on_another_device_goes_on_after_a_cut_off() {
    let agents = Arc::new(Agents::default());
    let there = here(&agents);
    let working = sync::LiveSession { session: "b".into(), busy: Some(true), ..Default::default() };
    agents.set_open("session:b", working);
    let (store, number) = gave_work();
    says(&store, "@1/b", "assistant", "First the tests", 40);
    let goes_on = agentmind::team::signed("Follow-up", "Work (session:a), tell:1", "Continue").unwrap();
    says(&store, "@1/b", "user", &format!("{goes_on}{}more)", agentmind::team::FOR_AGENT), 20);
    let says = heard_from_ben(&there, &store, number);
    assert!(says.contains("> state: Working\n"), "{says}");
}

/// Issue 132, as 119 on one device: it kept its session there.
#[test]
fn finished_work_from_another_device_is_known_there_as_handed() {
    // The giver's device knows that its session had the end.
    let (giver, number) = gave_work();
    let sql = "UPDATE follow_up SET back = 0, ended = 'Answered' || char(10) || strftime('%Y-%m-%dT%H:%M:%fZ') || char(10) WHERE id = ?1";
    giver.conn.execute(sql, [number]).unwrap();
    let handed = giver.handed_to("ben").unwrap();
    assert_eq!(handed.keys().collect::<Vec<_>>(), [&format!("tell:{number}")]);

    // Ben's device has the session that did the work, and calls the giver's device `ann`.
    let agents = Arc::new(Agents::default());
    let there = here(&agents);
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["ann".into()], &[]).unwrap();
    let _ = messaging::queued(&store, "b");
    let sql = "INSERT INTO follow_up(session, text, sender, told, status, thread, mark, at)
               VALUES ('b', '', 'ann', 'session:@1/a', 'sent', ?1 || '@ann', ?1, unixepoch() - 60)";
    store.conn.execute(sql, [format!("tell:{number}")]).unwrap();
    says(&store, "b", "user", &format!("from \"Work (session:a), tell:{number}\". Fix it"), 60);
    says(&store, "b", "assistant", "Both work", 40);
    let sql = "INSERT INTO turn_time(owner, ended, ms, exact) SELECT dst, at, 1000, 1 FROM edge WHERE src = 'message:bassistant40'";
    store.conn.execute(sql, []).unwrap();
    agents.set_open("session:b", sync::LiveSession { session: "b".into(), busy: Some(false), ..Default::default() });
    let ann = Near {
        peer: Peer { id: "ann".into(), name: "Ann".into(), synced_at: String::new() },
        link: Link::Online,
        live: Live { handed, ..Live::default() },
    };
    crate::states::note_states(&store, &there.agents, &[ann], &mut None).unwrap();
    let given = store.work_given("b").unwrap();
    assert!(given.len() == 1 && given[0].state == "Answered" && given[0].handed.is_some(), "{given:?}");
}

/// Issue 132: the words went as they were, and nobody said that the skill was missing there. Only a name that this device
/// knows as a skill counts: other words that begin with `/` or `$` went before, and go still.
#[test]
fn a_task_with_a_skill_that_another_device_lacks_says_so() {
    let known: HashSet<String> = ["tidy".to_string(), "both".to_string()].into();
    let theirs = agentmind::team::signed("Follow-up", "Work (session:a), tell:1", "$tidy the cart").unwrap();
    let noted = "/sweep it\n\nSkills named above, as AgentMind found them:\n- `sweep` is one of your skills. Use it. Its file: /made/up/SKILL.md";
    let texts = [
        theirs.as_str(),
        "  /tidy now",
        noted,
        "$HOME is wrong",
        "$5 discount is missing",
        "/etc is empty",
        "/compact",
        "Use /tidy",
    ];
    let named = texts.map(|text| named_skill(text, &known));
    assert_eq!(named, [Some("tidy"), Some("tidy"), Some("sweep"), None, None, None, None, None]);
    let listed = |names: &[&str]| names.iter().map(|name| (name.to_string(), String::new())).collect::<Vec<_>>();
    assert_eq!(missing("tidy", &listed(&["compact"]), "Ben").unwrap(), "The skill tidy is not on Ben.");
    assert_eq!(missing("both", &listed(&["compact", "both"]), "Ben"), None, "known on both");
    assert_eq!(missing("tidy", &[], "Ben"), None, "an older AgentMind lists nothing");
}
