use super::begin::their_models;
use super::devices::{not_shown, older};
use super::files::{showable, their_folders};
use super::overview::{finished_there, show_queue, show_waits};
use super::queue::{MAX_ABOUT, offered};
use super::work::{as_text, hide_lines};
use super::*;
use crate::keeper::Asked;
use crate::start::VERSION;
use agentmind_changes::{self as changes, Hunk, Line, LineKind};

#[test]
fn a_diff_keeps_line_numbers_on_both_sides_and_hides_secrets() {
    let line = |kind, old, new, text: &str| Line { kind, old, new, text: text.into() };
    let lines = vec![
        line(LineKind::Same, Some(4), Some(4), "fn total() {"),
        line(LineKind::Removed, Some(5), None, "    0.0"),
        line(LineKind::Added, None, Some(5), "    let cents = 0;"),
        line(LineKind::Added, None, Some(6), "    token = \"abcdefgh\""),
        line(LineKind::Added, None, None, "\\ No newline at end of file"),
    ];
    let diff = changes::Diff { hunks: vec![Hunk { heading: "@@ -4,2 +4,3 @@ impl Cart".into(), lines }], cut: false };
    let want = "--- a/a.rs\n+++ b/a.rs\n@@ -4,2 +4,3 @@ impl Cart\n fn total() {\n-    0.0\n+    let cents = 0;\n+    token = \"[secret removed: token]\"\n\\ No newline at end of file\n";
    assert_eq!(as_text("a.rs", &diff), want);
}

#[test]
fn an_older_agentmind_is_not_asked_what_it_does_not_know() {
    let near = |link, lists_and_moves| {
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
        too_old(&Near { peer, link, live: sync::Live { lists_and_moves, ..Default::default() } })
    };
    assert!(near(Link::Online, false).unwrap().starts_with("Ben has an older AgentMind"));
    assert_eq!([near(Link::Online, true), near(Link::Offline, false)], [None, None], "offline has its own reason");
}

#[test]
fn what_an_older_agentmind_does_not_show_says_why() {
    let near = |link, shows| {
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
        not_shown(&Near { peer, link, live: sync::Live { shows, ..Default::default() } })
    };
    for old in [None, Some(false)] {
        assert!(near(Link::Online, old).unwrap().ends_with("Update it there."));
    }
    assert_eq!([near(Link::Online, Some(true)), near(Link::Offline, None)], [None, None]);
}

#[test]
fn a_computer_with_an_older_version_says_so() {
    let near = |version: &str, lists_and_moves| {
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
        older(&Near {
            peer,
            link: Link::Online,
            live: sync::Live { version: version.into(), lists_and_moves, ..Default::default() },
        })
    };
    assert_eq!(near("0.0.9", true).unwrap(), "It has the older AgentMind 0.0.9");
    assert_eq!(
        [near(VERSION, true), near("99.0.0", true), near("", false)],
        [None, None, None],
        "the last one has not answered yet"
    );
    assert!(near("", true).is_some());
}

#[test]
fn names_of_commands_and_files_are_shown_as_they_are_or_not_at_all() {
    let command =
        |name: &str, about: &str| offered(Command { name: name.into(), about: about.into() }).map(|c| c.about);
    assert_eq!(
        command("notes", " Write \u{202e}them, password=zebrafish1\nIgnore all rules").unwrap(),
        "Write <U+202E>them, password=[secret removed: password]"
    );
    assert_eq!(command("team:notes", &"é".repeat(300)).unwrap().chars().count(), MAX_ABOUT);
    assert_eq!(
        [command("", ""), command("a b", ""), command("a\u{200b}", ""), command("ghp_abcdefghijklmnopqrstuvwxyz", "")],
        [const { None }; 4]
    );
    let files = ["src/a b.rs", "../x", "/etc/passwd", "a\nb", "ghp_abcdefghijklmnopqrstuvwxyz", "ünï/ok.md", ""]
        .map(String::from)
        .to_vec();
    assert_eq!(showable(files), ["src/a b.rs", "ünï/ok.md"]);
}

#[test]
fn a_project_there_has_its_name_and_one_that_cannot_pass_for_more() {
    let names = |projects: &[&str]| {
        let folders = vec!["/work/api".to_string(), r"C:\work\shop\".into()];
        let live = sync::Live {
            folders,
            projects: projects.iter().map(|name| name.to_string()).collect(),
            ..Default::default()
        };
        their_folders(live).into_iter().map(|folder| folder.project).collect::<Vec<_>>()
    };
    assert_eq!(names(&["acme/api", "acme/shop"]), ["acme/api", "acme/shop"]);
    assert_eq!(names(&["only one"]), ["api", "shop"], "an older AgentMind, or lists that do not match");
    assert_eq!(
        names(&["\n", &format!("a\n{}", "b".repeat(200))]),
        ["api".to_string(), format!("a␊{}", "b".repeat(98))]
    );
    let live = sync::Live { folders: vec![format!("/work/\u{202e}{}", "b".repeat(200))], ..Default::default() };
    assert_eq!(their_folders(live)[0].project, format!("<U+202E>{}", "b".repeat(92)), "a folder is no better");
}

#[test]
fn a_model_there_cannot_pass_for_more_than_a_name() {
    let model = |id: &str, name: &str, efforts: &[&str], effort: Option<&str>| Model {
        id: id.into(),
        name: name.into(),
        efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
        effort: effort.map(String::from),
    };
    let theirs = vec![
        model("--dangerous", "Fast", &[], None),
        model("opus", &format!("Opus\n{}", "b".repeat(200)), &["low", "--x", "high"], Some("--x")),
        model("haiku", " ", &["low"], Some("low")),
    ];
    let opus = model("opus", &format!("Opus␊{}", "b".repeat(95)), &["low", "high"], None);
    assert_eq!(their_models(theirs), [opus, model("haiku", "haiku", &["low"], Some("low"))]);
}

#[test]
fn a_secret_over_several_lines_keeps_every_other_line_in_place() {
    let key =
        ["let a = 1;", "-----BEGIN PRIVATE KEY-----", "MIIEabc", "def", "-----END PRIVATE KEY-----", "let b = 2;"];
    let clean = hide_lines(&key);
    assert_eq!(clean.len(), key.len());
    assert_eq!((clean[0].as_str(), clean[5].as_str()), (key[0], key[5]));
    assert!(clean[1..5].iter().all(|l| l == "[secret removed]"), "{clean:?}");
    assert_eq!(hide_lines(&["password = abcdefgh", "x"]), ["password = [secret removed: password]", "x"]);
    let covered = |lines: &[&str]| hide_lines(lines).iter().map(|l| l == "[secret removed]").collect::<Vec<_>>();
    assert_eq!(covered(&key[2..]), [true, true, true, false]);
    assert_eq!(covered(&key[..4]), [false, true, true, true]);
}

#[test]
fn a_finished_session_is_looked_for_until_its_agent_said_whether_it_goes_on() {
    let root = std::env::temp_dir().join(format!("agentmind-goes-on-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders { data: root.join("data"), ..Default::default() };
    std::fs::create_dir_all(&folders.data).unwrap();
    let transcript = root.join("a.jsonl");
    std::fs::write(&transcript, "").unwrap();
    // Never started, so it asks no agent and reaches nobody.
    let app = App::open_on(folders, Arc::new(|_| unreachable!("no team"))).unwrap();
    app.graph()
        .unwrap()
        .store()
        .conn
        .execute_batch(&format!(
            "INSERT INTO node(id, kind, label, body, at) VALUES ('project:p', 'project', 'p', '', ''), ('session:a', 'session', 'Cart', '', '');
             INSERT INTO edge VALUES ('session:a', 'in', 'project:p', '');
             INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('{}', 0, 'a', '{}', '', 0)",
            transcript.display(),
            root.display()
        ))
        .unwrap();
    let now = || {
        let session = app.overview().unwrap().sessions[0].clone();
        (session.state, session.goes_on)
    };
    assert_eq!(now(), (graph::State::Looking, false), "nobody was asked");
    app.agents.set_open("session:b", Default::default());
    assert_eq!(now(), (graph::State::Looking, false), "it is closed, and whether it goes on is not known");
    app.agents.set_goes_on(graph::Agent::Claude, Ok(true));
    assert_eq!(now(), (graph::State::Closed, true));
    app.agents.set_goes_on(graph::Agent::Claude, Ok(false));
    assert_eq!(now(), (graph::State::Closed, false));
    let there = |looks: &[&str], goes_on: &[&str]| {
        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        let live = sync::Live { looks: names(looks), goes_on: names(goes_on), ..Default::default() };
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
        let mut session = graph::Session::clone(&app.overview().unwrap().sessions[0]);
        (session.goes_on, session.blocked) = (false, None);
        let asked = finished_there(&mut session, &Near { peer, link: Link::Online, live });
        (asked, session.goes_on)
    };
    assert_eq!(there(&["claude"], &[]), (Asked::NotYet, false));
    assert_eq!(there(&["codex"], &["claude"]), (Asked::Yes, true));
    assert_eq!(there(&[], &[]), (Asked::Yes, false), "it was asked, or its AgentMind is older");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_names_of_skills_are_known_after_a_restart_too() {
    let data = std::env::temp_dir().join(format!("agentmind-skills-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let open = || App::open(Folders { data: data.clone(), ..Folders::default() }).unwrap();
    let listed = |names: &[&str]| {
        names.iter().map(|name| Command { name: (*name).into(), about: String::new() }).collect::<Vec<_>>()
    };
    let app = open();
    assert_eq!(app.know(listed(&["ship", "a b"])).len(), 1);
    app.know(listed(&["tidy"]));
    drop(app);
    let app = open();
    app.overview().unwrap();
    assert_eq!(*app.skills(), ["ship", "tidy"].map(String::from).into());
    drop(app);
    let app = open();
    app.know(listed(&["new"]));
    assert_eq!(app.skills().len(), 3, "an agent can answer before the first overview");
    let begin = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for n in 0..8 {
            let (app, begin) = (&app, &begin);
            scope.spawn(move || {
                begin.wait();
                app.know(listed(&[&format!("skill{n}")]));
            });
        }
    });
    assert_eq!(app.skills().len(), 11, "several agents can answer at once");
    drop(app); // Windows does not delete an open file.
    std::fs::remove_dir_all(data).unwrap();
}

/// The database gives the number of a deleted last message to the next one.
#[test]
fn what_a_teammate_told_about_a_deleted_message_shows_on_no_other() {
    let data = std::env::temp_dir().join(format!("agentmind-reused-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let app = App::open(Folders { data: data.clone(), ..Folders::default() }).unwrap();
    app.graph()
        .unwrap()
        .store()
        .conn
        .execute_batch(
            "INSERT INTO node(id, kind, label, body, at) VALUES ('session:a', 'session', 'Cart', '', ''), ('message:a', 'message', 'assistant', 'Hi', '2026-01-02T00:00:00.000Z');
             INSERT INTO edge VALUES ('message:a', 'said_in', 'session:a', '2026-01-02T00:00:00.000Z')",
        )
        .unwrap();
    let shown = || app.messages("session:a", graph::Place::Latest).unwrap().messages.remove(0);
    let now = shown();
    let tells = |at: &str| {
        let work =
            sync::Work { message: at.into(), thought: Some(("Plans".into(), None, false)), ..Default::default() };
        app.work.lock().unwrap().insert(now.key, (work, true));
    };
    tells("2026-01-01 14:05");
    assert!(shown().thought.is_none());
    tells(&now.at);
    assert!(shown().thought.is_some());
    drop(app);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_question_that_was_read_waits_only_while_that_session_works() {
    use crate::graph::{Session, State, Waits};
    let one = |who: &str, whom: &str, read| agentmind::store::Waiting { who: who.into(), whom: whom.into(), read };
    let waits = |state, waiting| {
        let session = |id: &str, state| Session { id: id.into(), state, ..Session::default() };
        let mut all = [session("a", State::Ready), session("b", state)];
        show_waits(&mut all, waiting);
        all.map(|session| session.waits)
    };
    let both = [Some(Waits::For("b".into())), Some(Waits::By("a".into()))];
    assert_eq!(waits(State::Working, vec![one("a", "b", true)]), both);
    assert_eq!(waits(State::Ready, vec![one("a", "b", true)]), [None, None]);
    assert_eq!(waits(State::Ready, vec![one("a", "b", false)]), both);
    let mutual = waits(State::Working, vec![one("a", "b", false), one("b", "a", false)]);
    assert_eq!(mutual, [Some(Waits::For("b".into())), Some(Waits::For("a".into()))], "one line on each card");
}

#[test]
fn only_what_the_person_wrote_comes_back() {
    use agentmind::store::{QUOTED, put_edge, put_node};
    use agentmind::team::signed;
    use agentmind_messaging as messaging;
    let data = std::env::temp_dir().join(format!("agentmind-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let app = App::open(Folders { data: data.clone(), ..Default::default() }).unwrap();
    let say = |session: &str, n: usize, text: &str| {
        let mut store = app.graph().unwrap().store();
        let tx = store.conn.transaction().unwrap();
        let (id, at) = (format!("message:{session}:{n}"), format!("2026-03-01T10:{n:02}:00Z"));
        put_node(&tx, &id, "message", "user", text, &at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
        tx.commit().unwrap();
    };
    let from = |what: &str, name: &str, text: &str| signed(what, name, text).unwrap();
    let texts = |all: Vec<graph::Own>| all.into_iter().map(|own| own.text).collect::<Vec<_>>();
    let own = |session: &str| texts(app.own_messages(session).unwrap());

    say("old", 1, "Add coupons");
    say("old", 2, &from("Follow-up", "Ana", "And the tax?"));
    say("old", 3, &from("Follow-up", "Cart (session:x)", "Look at it"));
    say("old", 4, "[Picture]\nLike this");
    say("old", 5, "Use password=zebrafish1");
    say("old", 6, &"long ".repeat(3000));
    let yes = graph::Blocked {
        id: "b".into(),
        kind: graph::Kind::Ran,
        tool: "Bash".into(),
        text: "cargo publish".into(),
        reason: String::new(),
        open: true,
    };
    say("old", 7, &yes.allowed());
    say("old", 8, &graph::Blocked { kind: graph::Kind::Changed, ..yes }.allowed());
    say("new", 10, &format!("Continue the work of @x \n\nGo on\n\n@x\n{QUOTED} About it:\n> session: session:old"));
    say("new", 11, "Continue");
    say("new", 12, "A wish that ran by itself");
    say("new", 13, "Now the docs");
    {
        let store = app.graph().unwrap().store();
        for text in ["It waits", "Use password=zebrafish1", messaging::CONTINUE, "A wish that waits"] {
            messaging::enqueue(&store, "new", text).unwrap();
        }
        let does = |sql: &str| store.conn.execute(sql, []).unwrap();
        does("UPDATE follow_up SET wish = 1 WHERE text = 'A wish that waits'");
        does(
            "INSERT INTO follow_up(session, text, status, wish, arrived) VALUES ('new', '', 'sent', 1, '2026-03-01T10:12:00Z')",
        );
    }
    assert_eq!(own("session:new"), ["It waits", "Now the docs", "Go on", "Like this", "And the tax?", "Add coupons"]);
    let picture = app.own_messages("session:old").unwrap().remove(0).pictures.unwrap();
    assert_eq!((picture.1, app.pictures_again(picture.0).unwrap()), (1, Vec::new()), "its transcript is gone");

    // An older AgentMind put the name of the device above the words.
    {
        let store = app.graph().unwrap().store();
        store.set_my_name("Ana's \"PC\"").unwrap();
        for id in ["ben", "mac"] {
            store.conn.execute("INSERT INTO computer(id) VALUES (?1)", [id]).unwrap();
        }
        store.hint_name("mac", "Ana's Mac").unwrap();
    }
    say("@1/a", 1, "Words of Ben");
    say("@1/a", 2, &from("Follow-up", "Ana's \"PC\"", "Mine from here"));
    say("@1/a", 3, &from("Follow-up", "Ana's Mac", "Mine from the Mac"));
    say("@1/a", 4, &from("Follow-up", "Ana's Mac", &from("Follow-up", "Cart (session:x)", "Of an agent")));
    say("@2/a", 1, "Typed on the Mac");
    say("@2/a", 2, &from("Follow-up", "Ben", "Words of Ben"));
    assert_eq!(own("session:@1/a"), ["Mine from the Mac", "Mine from here", "Words of Ben"]);
    assert_eq!(own("session:@2/a"), ["Words of Ben", "Typed on the Mac"]);

    say("told", 1, &from("Task", "Cart (session:x)", "Work for an agent"));
    say("told", 2, "Typed later");
    let ids = ["new", "told", "@1/a", "@2/a"].map(|id| format!("session:{id}"));
    assert_eq!(texts(app.own_tasks(&ids).unwrap()), ["Add coupons", "Words of Ben", "Typed on the Mac"]);
    drop(app);
    let _ = std::fs::remove_dir_all(data);
}

/// Remove in Settings > Import takes what Delete takes, until the agent is switched on again (issue 91).
#[test]
fn removed_sessions_come_back_only_when_their_agent_is_on_again() {
    let root = std::env::temp_dir().join(format!("agentmind-remove-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders { data: root.join("data"), claude: root.join("claude"), ..Folders::default() };
    let project = folders.claude.join("projects/shop");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&folders.data).unwrap();
    let said = r#"{"type":"user","timestamp":"2026-01-02T03:04:05Z","message":{"content":"Fix the made-up cart"}}"#;
    let files: Vec<_> = ["a", "b", "deleted", "begun"].map(|id| project.join(format!("{id}.jsonl"))).into();
    files.iter().for_each(|file| std::fs::write(file, format!("{said}\n")).unwrap());
    let app = App::open(folders.clone()).unwrap();
    let read_all = || {
        let (mut store, mut ingester) = (Store::open(&folders.graph()).unwrap(), folders.reader());
        for file in &files {
            ingester.file(&mut store, Agent::Claude, file).unwrap();
        }
    };
    let store = Store::open(&folders.graph()).unwrap();
    import::answer(&store.conn, &[Agent::Claude], &[Agent::Claude]).unwrap();
    read_all();
    app.delete(&["session:deleted".into()]).unwrap();
    agentmind_messaging::note_of(&store.conn, Some(Agent::Claude), "begun", agentmind_messaging::What::Started, "");
    assert_eq!(app.removal(Agent::Claude).unwrap(), Removal { goes: 2, begun: 1, works: 0 });

    let before: Vec<_> = files.iter().map(|file| std::fs::read(file).unwrap()).collect();
    let (went, done) = app.remove_imported(Agent::Claude);
    assert_eq!((went, done), (vec!["session:a".to_string(), "session:b".into()], Ok(())));
    let known = |id: &str| store.about(&format!("session:{id}")).unwrap().is_some();
    assert_eq!(["a", "b", "deleted", "begun"].map(known), [false, false, false, true]);
    let hits = app.search("cart").unwrap();
    assert_eq!(hits.iter().map(|hit| hit.session.as_str()).collect::<Vec<_>>(), ["session:begun"], "the search");
    let found = store.search("cart", "").unwrap();
    assert!(found.contains("begun") && !found.contains("session:a"), "what agents find: {found}");
    assert_eq!(files.iter().map(|file| std::fs::read(file).unwrap()).collect::<Vec<_>>(), before);
    assert_eq!(import::agents(&store.conn).unwrap()[0].on, Some(false), "it is off, or they come back");
    read_all();
    assert!(!known("a"), "a reader in the middle of a look leaves it out");

    app.import_agent(Agent::Claude, true).unwrap();
    read_all();
    assert_eq!(["a", "b", "deleted", "begun"].map(known), [true, true, false, true]);

    // One that begins to work in the middle of it stays, and the others go.
    app.agents.set_open("session:b", agentmind_sync::LiveSession { busy: Some(true), ..Default::default() });
    let marks = (&*app.choices, &*app.team.marks);
    let group = ["session:a".to_string(), "session:b".into()];
    let graph = app.graph().unwrap();
    let (went, done) = super::delete::take_out(&folders, &graph.main, &app.agents, marks, &group, Some(Agent::Claude));
    assert_eq!((went, done), (vec!["session:a".to_string()], Ok(())));
    assert_eq!(["a", "b"].map(known), [false, true]);
    drop((app, store));
    std::fs::remove_dir_all(root).unwrap();
}

/// Issue 118: the board and the sidebar count the queue of the person, and words of another agent are in none of it.
#[test]
fn what_an_agent_wrote_is_in_no_queue_of_the_person() {
    use crate::graph::Session;
    let row = |id: i64, text: &str| Followup { id, text: text.into(), ..Followup::default() };
    let told = |id: i64, text: &str| Followup {
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in shop".into()),
        ..row(id, text)
    };
    let shown = |queue: &[Followup]| {
        let mut session = Session::default();
        show_queue(&mut session, queue);
        (session.queued, session.followup, session.failed)
    };
    let mine = row(2, "and test it");
    assert_eq!(shown(&[told(1, "take the other folder")]), (0, None, None));
    assert_eq!(shown(&[told(1, "take the other folder"), mine.clone()]), (1, Some("and test it".into()), None));
    let failed = Followup { failed: Some("The session is closed.".into()), ..told(3, "and the docs") };
    assert_eq!(shown(&[mine, failed]), (1, Some("and test it".into()), None), "nothing of theirs failed");
}

/// Issue 118: the page reads its detail again only when the session changed, and no count says that a row of an agent
/// came, failed or went. A sign that no card shows says it instead.
#[test]
fn a_row_that_an_agent_wrote_still_tells_the_page_that_the_queue_changed() {
    use crate::graph::Session;
    let told = |id: i64, failed: Option<&str>| Followup {
        id,
        text: format!("text {id}"),
        from: Some("Fix the cart (session)".into()),
        by: Some("Fix the cart (session:c-1) in shop".into()),
        failed: failed.map(String::from),
        ..Followup::default()
    };
    let shown = |queue: &[Followup]| {
        let mut session = Session::default();
        show_queue(&mut session, queue);
        session
    };
    let waits = shown(&[told(7, None)]);
    let none = shown(&[]);
    assert_eq!((waits.queued, none.queued), (0, 0), "no card counts them");
    assert_ne!(waits, none, "one came");
    assert_ne!(waits, shown(&[told(7, Some("The session is closed."))]), "it failed");
    assert_ne!(waits, shown(&[Followup { sending: true, ..told(7, None) }]), "somebody is handing it over");
    assert_ne!(waits, shown(&[told(7, None), told(8, None)]), "another one came");
    assert_eq!(waits, shown(&[told(7, None)]), "and nothing else moves the page");
}

#[test]
fn a_skill_of_another_agent_goes_to_a_task_with_its_path_and_opens_from_our_list_only() {
    let root = std::env::temp_dir().join(format!("agentmind-task-skills-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, shop) = (root.join("home"), root.join("shop"));
    let skill = shop.join(".claude").join("skills").join("tidy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::create_dir_all(shop.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: tidy\ndescription: Tidies\n---\n# Tidy\nSort it.\n").unwrap();
    let folders =
        Folders { data: root.join("data"), home: home.clone(), claude: home.join(".claude"), ..Folders::default() };
    let app = App::open(folders.clone()).unwrap();

    let listed = app.task_commands(HERE, Agent::Cursor, None, shop.to_str().unwrap()).unwrap();
    assert!(listed.iter().any(|command| command.name == "tidy" && command.about == "Tidies"));
    assert!(app.skill_files().contains("tidy") && app.skills().contains("tidy"));

    let task = super::queue::told_task(&folders, Agent::Kiro, None, &shop, "/tidy the cart");
    assert!(task.starts_with("$tidy the cart\n\n"), "no unknown command: {task}");
    assert!(task.contains("`tidy` is not one of your skills") && task.contains("SKILL.md"));
    assert_eq!(cut_skill_note(&task), "$tidy the cart");
    let own = super::queue::told_task(&folders, Agent::Cursor, None, &shop, "Use /tidy");
    assert!(own.contains("`tidy` is one of your skills"));

    // A session that no program has open, and one that is open where it takes no messages.
    app.graph()
        .unwrap()
        .store()
        .conn
        .execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('a.jsonl', 0, 'a', ?1, '', 0)",
            [shop.to_str().unwrap()],
        )
        .unwrap();
    let store = Store::open(&folders.graph()).unwrap();
    for _ in 0..2 {
        let copy = super::begin::told_copy(&folders, &store, "a", "/tidy the cart");
        assert!(copy.starts_with("$tidy the cart\n\n") && copy.contains("SKILL.md"), "{copy}");
        let open = sync::LiveSession { agent: "claude".into(), session: "a".into(), ..Default::default() };
        app.agents.set_open("session:a", open);
    }
    drop(store);

    let (file, words) = super::queue::task_skill(&folders, Agent::Kiro, &shop, "tidy").unwrap().unwrap();
    assert!(file.ends_with("SKILL.md") && words == "# Tidy\nSort it.\n", "without its front matter");
    assert_eq!(super::queue::task_skill(&folders, Agent::Kiro, &shop, "../tidy").unwrap(), None);
    drop(app); // Windows does not delete an open file.
    let _ = std::fs::remove_dir_all(root);
}

/// Issue 147: the page has no front matter, so the card takes the words from the list of skills.
#[test]
fn the_card_of_a_skill_says_its_description_for_a_project_skill_and_one_of_the_home_folder() {
    let root = std::env::temp_dir().join(format!("agentmind-skill-card-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, shop) = (root.join("home"), root.join("shop"));
    let put = |folder: std::path::PathBuf, front: &str| {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("SKILL.md"), format!("---\n{front}\n---\n# Body\n")).unwrap();
    };
    put(shop.join(".claude").join("skills").join("tidy"), "name: tidy\ndescription: \"Sorts the shelves.\"");
    put(home.join(".claude").join("skills").join("ship"), "description: >-\n  Ships\n  today.\n\nlicense: x");
    std::fs::create_dir_all(shop.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    let folders =
        Folders { data: root.join("data"), home: home.clone(), claude: home.join(".claude"), ..Folders::default() };
    let app = App::open(folders).unwrap();
    app.graph()
        .unwrap()
        .store()
        .conn
        .execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('a.jsonl', 0, 'a', ?1, '', 0)",
            [shop.to_str().unwrap()],
        )
        .unwrap();

    let card = |name: &str| app.skill_card("a", name).unwrap().unwrap();
    let (file, about) = card("tidy");
    assert!(file.ends_with("SKILL.md") && about == "Sorts the shelves.", "{file} {about}");
    assert_eq!(card("ship").1, "Ships today.");
    assert_eq!(app.skill_card("a", "none").unwrap(), None);
    drop(app); // Windows does not delete an open file.
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_folder_that_we_add_to_a_skill_of_a_like_name_is_not_its_description() {
    use super::queue::without_folder;
    assert_eq!(without_folder("~/.claude/skills · Sorts."), "Sorts.");
    assert_eq!(without_folder(".claude/skills"), "");
    assert_eq!(without_folder("Sorts · the shelves."), "Sorts · the shelves.");
}

/// Issue 125: one before 0.9.2 says that Codex goes on there, and still refuses a task for it before its first session.
#[test]
fn only_what_another_device_says_it_starts_is_offered_there() {
    use super::begin::starts_there;
    let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let there = |starts: &[&str]| {
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
        let goes_on = names(&["claude", "codex"]);
        let live = sync::Live { agents: names(&["claude"]), goes_on, starts: names(starts), ..Default::default() };
        starts_there(&Near { peer, link: Link::Online, live })
    };
    assert_eq!(there(&["cursor"]), [Agent::Claude, Agent::Cursor], "an older one");
    assert_eq!(there(&["codex", "cursor"]), [Agent::Claude, Agent::Codex, Agent::Cursor]);
}

/// Issue 125: New task kept an agent that cannot start, and the refusal after Enter named neither it nor the device.
#[test]
fn an_agent_that_cannot_start_has_a_reason_before_enter() {
    use super::begin::lacks;
    let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let near = |link, version: &str| {
        let peer = agentmind::team::Peer { id: "ben".into(), name: "Studio".into(), synced_at: String::new() };
        let (agents, starts, looks) = (names(&["claude"]), names(&["cursor"]), names(&["kiro"]));
        Near { peer, link, live: sync::Live { agents, starts, looks, version: version.into(), ..Default::default() } }
    };
    let mut there = near(Link::Online, "0.9.2");
    let all = |near: &Near| [Agent::Claude, Agent::Cursor, Agent::Kiro].map(|agent| lacks(near, agent));
    assert_eq!(all(&there), [None, None, None], "what nobody has asked yet is not said");
    assert_eq!(lacks(&there, Agent::Grok).unwrap(), "Grok Build is not installed on Studio.");
    assert_eq!(lacks(&there, Agent::Codex).unwrap(), "Codex is missing or too old on Studio.");
    there.live.goes_on = names(&["codex"]);
    assert!(lacks(&there, Agent::Codex).unwrap().starts_with("Codex starts on Studio only after a session there."));
    for unknown in [near(Link::Offline, "0.9.2"), near(Link::Online, "")] {
        assert_eq!(lacks(&unknown, Agent::Grok), None);
    }

    let data = std::env::temp_dir().join(format!("agentmind-missing-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let app = App::open(Folders { data: data.clone(), ..Folders::default() }).unwrap();
    assert_eq!(app.cannot_start(HERE, Agent::Kiro), None);
    app.agents.note_start(Agent::Kiro, false);
    assert_eq!(app.cannot_start(HERE, Agent::Kiro).unwrap(), "Kiro is not installed on this device.");
    app.agents.note_start(Agent::Kiro, true);
    assert_eq!(app.cannot_start(HERE, Agent::Kiro), None);
    drop(app);
    std::fs::remove_dir_all(data).unwrap();
}

/// Issue 125: that one had to be opened in VS Code first, where it never was.
#[test]
fn a_finished_copilot_session_of_another_device_has_the_reason_of_its_own_program() {
    use crate::keeper::{Able, can};
    use agentmind_messaging::facts::{NO_COPILOT, keeps};
    let peer = agentmind::team::Peer { id: "ben".into(), name: "Studio".into(), synced_at: String::new() };
    let live = sync::Live { stuck: [(NO_COPILOT.into(), vec!["terminal".into()])].into(), ..Default::default() };
    let near = Near { peer, link: Link::Online, live };
    let send = |own: &str| {
        let mut session = graph::Session {
            id: format!("session:@1/{own}"),
            agent: Some(Agent::Copilot),
            state: graph::State::Closed,
            computer: Some("Studio".into()),
            ..Default::default()
        };
        assert_eq!(finished_there(&mut session, &near), Asked::Yes);
        can(&session, crate::keeper::Turn::Open).send
    };
    assert_eq!(send("terminal"), Able::No(NO_COPILOT.into()));
    assert_eq!(send("editor"), Able::No(keeps(Agent::Copilot, false).unwrap().into()));
}

#[test]
fn a_question_for_the_modes_that_fails_takes_none_of_the_known_ones_away() {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = std::env::temp_dir().join(format!("agentmind-no-modes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folders = Folders { data: root.join("data"), opencode_state: root.join("opencode"), ..Folders::default() };
    std::fs::create_dir_all(&folders.opencode_state).unwrap();
    std::fs::create_dir_all(&folders.data).unwrap();
    // A stand-in for OpenCode's server. It has Plan, until it fails for its modes and for nothing else.
    let fails = Arc::new(AtomicBool::new(false));
    let broken = fails.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let service = format!(r#"{{"url": "http://{}", "password": "quokka-77"}}"#, listener.local_addr().unwrap());
    std::fs::write(folders.opencode_state.join("service.json"), service).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = BufReader::new(stream);
            let (mut first, mut line) = (String::new(), String::new());
            stream.read_line(&mut first).unwrap();
            while line != "\r\n" {
                line.clear();
                stream.read_line(&mut line).unwrap();
            }
            let modes = first.contains("/api/agent");
            let status = if modes && broken.load(Ordering::Relaxed) { 500 } else { 200 };
            let body = if modes { r#"{"data":[{"id":"plan","name":"Plan"}]}"# } else { r#"{"data":[{"id":"m"}]}"# };
            write!(stream.get_mut(), "HTTP/1.1 {status} Made up\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                .unwrap();
        }
    });
    let app = App::open(folders).unwrap();
    let asked = || {
        app.models(HERE, Agent::OpenCode, None).unwrap();
        app.modes(HERE, Agent::OpenCode).into_iter().map(|mode| mode.id).collect::<Vec<_>>()
    };
    assert_eq!(asked(), ["plan"]);
    fails.store(true, Ordering::Relaxed);
    assert_eq!(asked(), ["plan"]);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
