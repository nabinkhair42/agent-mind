//! What the engine does on one computer.

use super::{ASKS, Here, OPEN, TASK, agents, credit, is_open, listed, said, until_true, words};
use agentmind::store::{Store, put_edge, put_node};
use agentmind::turns;
use agentmind_engine::app::{
    AgentState, App, Blocked, Choice, Command as Run, Compare, FollowUps, GONE, HERE, Past, THIS_COMPUTER,
};
use agentmind_engine::graph::{Agent, Paused, Place, Removed, Rights, Session, State, SubAgentState};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// What the agents wrote down before AgentMind began.
pub fn what_the_agents_left_is_shown(here: &Here) {
    let Here { app, asks, open, .. } = here;
    here.until(10, &|find| {
        find(ASKS).is_some_and(|s| s.needs_you.as_deref() == Some("It asked you a question.") && s.agents_working == 1)
            && find(OPEN).is_some_and(|s| is_open(&s) && s.blocked.is_none())
            && find("ses_made_up").is_some_and(|s| s.is_closed() && s.goes_on && s.latest.line == "Add expiry dates")
    });
    let claude = AgentState::Found { version: "2.1.352".into(), follow_ups: FollowUps::RestartNeeded };
    assert_eq!(app.agent(Agent::Claude), claude, "its open session has not loaded the mod");
    let messages = app.messages(asks, Place::Latest).unwrap().messages;
    assert_eq!(messages[0].body, "Add coupons with password=[secret removed: password]");
    // Each sub-agent is a file of its own, and the second can be read a moment later.
    assert!(until_true(10, &|| agents(app, asks).len() == 2));
    assert_eq!(agents(app, asks), listed("", SubAgentState::Working));
    assert_eq!(
        words(app, &listed("", SubAgentState::Working)[0].0),
        ["Round once, password=[secret removed: password]"]
    );
    let files = app.changed_files(asks, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    assert!(app.diffs(asks, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+let cents = 0;"));
    assert_eq!(app.size(asks).unwrap().added, 1);
    // The same folder for a page that has no session yet.
    let files = App::uncommitted(&here.shop).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    let diffs = App::uncommitted_diffs(&here.shop, &files).unwrap();
    assert!(diffs[0].as_ref().unwrap().text.contains("+let cents = 0;"));
    assert!(App::uncommitted(&here.root.join("not there")).is_err());
    let usage = app.detail(asks).unwrap().usage.unwrap();
    assert_eq!((usage.total.total(), usage.window.unwrap().used, app.detail(open).unwrap().usage), (90, 90, None));
    let (used, computers) = app.usage(Past::Days(100_000)).unwrap();
    let shares: Vec<_> = used
        .sums(None, None)
        .agents
        .into_iter()
        .map(|(agent, spent, sessions)| (agent, spent.tokens, sessions))
        .collect();
    assert_eq!((shares, computers), (vec![("claude".into(), usage.total, 1)], vec![(0, THIS_COMPUTER.into())]));
    assert_eq!(app.usage(Past::Hours(24)).unwrap().0.sums(None, None).total.tokens.total(), 0, "that was not today");
    assert!(app.changed_files("session:unknown", &Compare::Session).is_err());
}

/// It is committed and pushed, so the default branch has all of it.
pub fn pushed_work_is_no_change_of_the_branch(here: &Here) {
    let Here { folders, app, asks, .. } = here;
    here.git("add cart.rs");
    here.git("-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q -m cents");
    here.git("update-ref refs/remotes/origin/main HEAD");
    let mut store = Store::open(&folders.data.join("graph.db")).unwrap();
    let tx = store.conn.transaction().unwrap();
    put_node(
        &tx,
        "commit:local/shop:1",
        "commit",
        &format!("{} cents", here.git("rev-parse --short=7 HEAD")),
        "",
        "2026-01-02T03:05:06Z",
    )
    .unwrap();
    put_edge(&tx, asks, "committed", "commit:local/shop:1", "2026-01-02T03:05:06Z").unwrap();
    tx.commit().unwrap();
    drop(store);
    assert!(app.changed_files(asks, &Compare::Branch).unwrap().is_empty());
    let files = app.changed_files(asks, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    assert!(app.diffs(asks, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+let cents = 0;"));
}

/// An agent that does not answer holds up neither the other one nor the reader.
pub fn a_silent_agent_holds_up_no_other(here: &Here) {
    let Here { root, rollout, app, open, .. } = here;
    fs::write(root.join("hang"), "").unwrap();
    fs::write(rollout, fs::read_to_string(rollout).unwrap() + &said("03:06:05", "And the logout")).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.latest.line == "And the logout"));
    app.send(open, "use password=zebrafish1", &Choice::default()).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0));
    assert_eq!(
        fs::read_to_string(root.join("codex-got")).unwrap(),
        format!("queue|--thread|{OPEN}|--message=use password=zebrafish1|")
    );

    fs::write(root.join("refuse"), "").unwrap();
    app.send(open, "one more", &Choice::default()).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.failed.is_some()));
    let queue = app.detail(open).unwrap().queue;
    assert_eq!(queue[0].failed.as_deref(), Some("codex refused: made-up reason"));

    fs::remove_file(root.join("refuse")).unwrap();
    app.send_again(open, queue[0].id).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.failed.is_none() && s.queued == 0));
}

/// The one that asks takes nothing yet, so what waits there can be changed and removed.
pub fn what_waits_can_be_changed_and_removed(here: &Here) {
    let Here { app, asks, .. } = here;
    app.send(asks, "first", &Choice::default()).unwrap();
    app.send(asks, "use password=zebrafish1", &Choice::default()).unwrap();
    let queue = app.detail(asks).unwrap().queue;
    assert_eq!(queue.iter().map(|f| f.editable).collect::<Vec<_>>(), [true, false]);
    app.reword(asks, queue[0].id, &queue[0].text, "second thoughts").unwrap();
    assert!(app.reword(asks, queue[1].id, &queue[1].text, "no secret").is_err(), "the window never saw the whole text");
    app.remove_followup(asks, queue[1].id).unwrap();
    let queue = app.detail(asks).unwrap().queue;
    assert_eq!(queue.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["second thoughts"]);
    app.remove_followup(asks, queue[0].id).unwrap();
    assert!(app.detail(asks).unwrap().queue.is_empty() && app.remove_followup(asks, queue[0].id).is_err());
}

/// Asked twice without an answer, nobody can say that its session is finished.
pub fn nobody_knows_about_a_silent_agent(here: &Here) {
    let Here { root, folders, shop, app, .. } = here;
    let cwd = shop.to_str().unwrap();
    here.until(40, &|find| {
        find(ASKS).is_some_and(|s| s.state == State::Unknown && s.was == Some(State::NeedsYou))
            && find(OPEN).is_some_and(|s| is_open(&s))
    });
    fs::remove_file(root.join("hang")).unwrap();
    assert!(!folders.data.join("machine.key").exists(), "without a team there is no network");
    assert_eq!(app.files(HERE, cwd).unwrap(), ["cart.rs"]);
    assert!(app.files(HERE, "/made/up").is_err());
}

/// A stop holds up what waits. The person lets it go on, but not where the agent would take nothing.
pub fn a_stop_holds_up_the_queue(here: &Here) {
    let Here { app, graph, open, .. } = here;
    let paused = |app: &App, id: &str| {
        app.overview().unwrap().sessions.iter().find(|s| s.id.ends_with(id)).unwrap().paused.clone()
    };
    for session in [OPEN, "ses_made_up"] {
        turns::stops(&graph.conn, session, turns::Why::Stopped).unwrap();
        assert_eq!(paused(app, session), Some(Paused::Stopped));
    }
    assert!(
        app.go_on("session:ses_made_up").is_ok()
            && app.go_on(open).unwrap_err().contains("write in the session itself")
    );
    assert_eq!((paused(app, "ses_made_up"), paused(app, OPEN)), (None, Some(Paused::Stopped)));
    here.no_credit();
    assert_eq!(paused(app, OPEN), Some(credit()));
    app.go_on(open).unwrap();
    assert_eq!(paused(app, OPEN), None);
}

/// The person can start one in any folder, also where no agent has worked.
pub fn a_task_begins_in_any_folder(here: &Here) {
    let Here { root, app, .. } = here;
    let new = root.join("new");
    let task = || app.start_task(HERE, Agent::Codex, None, new.to_str().unwrap(), "Begin a shop", &Default::default());
    assert!(task().is_err_and(|e| e.contains("no longer there")));
    fs::create_dir(&new).unwrap();
    task().unwrap();
    assert_eq!(
        fs::canonicalize(fs::read_to_string(root.join("codex-in")).unwrap().trim()).unwrap(),
        new.canonicalize().unwrap()
    );
}

/// A task without a project gets a new folder when it starts, and leaves none behind when it does not.
pub fn a_task_without_a_project_has_a_folder_of_its_own(here: &Here) {
    let Here { root, folders, app, .. } = here;
    let home = folders.documents.join("AgentMind");
    let task = || app.start_alone(Agent::Codex, None, "Draw a cat", &Default::default());
    let made = || {
        let mut names: Vec<_> = fs::read_dir(&home).unwrap().map(|entry| entry.unwrap().path()).collect();
        names.sort();
        names
    };
    fs::write(root.join("refuse"), "").unwrap();
    assert!(task().is_err() && made().is_empty(), "nothing stays of it");
    fs::remove_file(root.join("refuse")).unwrap();
    task().unwrap();
    task().unwrap();
    let made = made();
    assert!(made.len() == 2 && made[0].to_str().unwrap().ends_with("-1") && made[1].to_str().unwrap().ends_with("-2"));
    let ran = fs::read_to_string(root.join("codex-in")).unwrap();
    assert_eq!(Path::new(ran.trim()).canonicalize().unwrap(), made[1].canonicalize().unwrap());
}

/// A task in a worktree of its own, which the team never hears of. Returns the transcript of that task.
pub fn a_task_has_a_worktree_of_its_own(here: &Here) -> PathBuf {
    let Here { root, folders, shop, day, app, asks, .. } = here;
    let cwd = shop.to_str().unwrap();
    fs::write(shop.join("draft.rs"), "draft\n").unwrap();
    let starts = app.starts(cwd).unwrap();
    assert!(starts[0].starts_with("refs/heads/"), "{starts:?}");
    let task = |text: &str| app.start_in_worktree(Agent::Codex, None, cwd, &starts[0], text, &Default::default());
    fs::write(root.join("refuse"), "").unwrap();
    assert!(task("Will not start").is_err());
    fs::remove_file(root.join("refuse")).unwrap();
    assert_eq!(
        (fs::read_dir(folders.data.join("worktrees")).unwrap().count(), here.git("branch --list agentmind/*")),
        (0, String::new()),
        "nothing stays of it"
    );
    assert_eq!(task("Add a cart page").unwrap(), "session:44444444-4444-4444-4444-444444444444");
    let made = fs::read_dir(folders.data.join("worktrees")).unwrap().next().unwrap().unwrap().path().join("shop");
    let real = |path: &std::path::Path| path.canonicalize().unwrap();
    assert_eq!(real(fs::read_to_string(root.join("codex-in")).unwrap().trim().as_ref()), real(&made));
    let began = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{}","source":"exec"}}}}"#, made.display());
    let written = day.join(format!("rollout-2026-01-02T03-04-06-{TASK}.jsonl"));
    fs::write(&written, format!("{began}\n{}", said("03:08:05", "Add a cart page"))).unwrap();
    here.until(10, &|find| {
        find(TASK).is_some_and(|s| {
            s.project == "local/shop"
                && s.worktree
                    .clone()
                    .is_some_and(|w| w.ours && w.branch.unwrap().starts_with("agentmind/add-a-cart-page-"))
        })
    });
    assert_eq!(
        app.folders(HERE).unwrap().iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        [cwd],
        "a new task still begins in the project"
    );
    let (worker, theirs) = (format!("session:{TASK}"), shop.join("page.rs"));
    fs::write(made.join("page.rs"), "page\n").unwrap();
    assert_eq!(app.branches(&worker).unwrap().unwrap().1, starts[0].trim_start_matches("refs/heads/"));
    assert_eq!((app.bring_back(&worker).unwrap(), fs::read_to_string(&theirs).unwrap().as_str()), (1, "page\n"));
    assert!(app.bring_back(asks).is_err() && app.left(asks).is_err(), "not in a worktree");
    // With a commit of its own the branch stays, and brings the worktree back.
    let in_made = |args: &str| {
        let who = ["-c", "user.name=a", "-c", "user.email=a", "-c", "commit.gpgsign=false"];
        let git = Command::new("git").args(who).args(args.split(' ')).current_dir(&made).output().unwrap();
        assert!(git.status.success(), "{args}: {}", String::from_utf8_lossy(&git.stderr));
    };
    let removed = || app.overview().unwrap().sessions.iter().find(|s| s.id == worker).unwrap().removed;
    in_made("add --all");
    in_made("commit -q -m page");
    app.remove_worktree(&worker, &app.left(&worker).unwrap()).unwrap();
    assert!(!made.exists() && removed() == Some(Removed::Branch));
    app.restore_worktree(&worker).unwrap();
    assert!(made.join("page.rs").exists() && removed().is_none());
    assert!(app.restore_worktree(&worker).unwrap_err().contains("in its place"));
    in_made("reset -q HEAD~1");
    let left = app.left(&worker).unwrap();
    assert_eq!((left.files, left.commits), (2, 0));
    fs::write(made.join("more.rs"), "more\n").unwrap();
    assert!(
        app.remove_worktree(&worker, &left).unwrap_err().contains("Something changed") && made.join("more.rs").exists()
    );
    app.remove_worktree(&worker, &app.left(&worker).unwrap()).unwrap();
    assert_eq!(
        (fs::read_dir(folders.data.join("worktrees")).unwrap().count(), here.git("branch --list agentmind/*")),
        (0, String::new())
    );
    let gone = app.overview().unwrap().sessions.iter().find(|s| s.id == worker).unwrap().clone();
    assert!(gone.project == "local/shop" && gone.worktree.is_none(), "it stays with its project");
    assert_eq!(gone.removed, Some(Removed::Nothing));
    assert_eq!(app.restore_worktree(&worker).unwrap_err(), "Its branch is gone too.");
    fs::remove_file(&theirs).unwrap();
    fs::remove_file(shop.join("draft.rs")).unwrap();
    written
}

/// An agent's own worktree is not removed from here. `written` is the transcript of the task that worked in it.
pub fn an_agents_own_worktree_stays(here: &Here, written: &Path) {
    let Here { root, shop, app, graph, .. } = here;
    let cwd = shop.to_str().unwrap();
    let worker = format!("session:{TASK}");
    here.git("worktree add -q -b own ../own");
    graph
        .conn
        .execute("UPDATE source SET cwd = ?1 WHERE session = ?2", [root.join("own").to_str().unwrap(), TASK])
        .unwrap();
    assert!(app.remove_worktree(&worker, &app.left(&worker).unwrap()).unwrap_err().contains("did not make"));
    // Its commits outlast the worktree. What lies in the project now is not its own.
    fs::write(root.join("own/page.rs"), "page\n").unwrap();
    let in_own = |args: &str| {
        String::from_utf8(
            Command::new("git").args(args.split(' ')).current_dir(root.join("own")).output().unwrap().stdout,
        )
        .unwrap()
    };
    in_own("add page.rs");
    in_own("-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q -m page");
    let hash = in_own("rev-parse --short HEAD").trim().to_string();
    here.git("worktree remove ../own");
    let of_worker = |compare: &Compare| {
        app.changed_files(&worker, compare).map(|files| files.into_iter().map(|file| file.path).collect::<Vec<_>>())
    };
    let commit = Compare::Commit(hash.clone());
    assert_eq!(of_worker(&commit).unwrap_err(), GONE, "nobody knows where it was");
    let own = root.join("own").to_string_lossy().replace('\\', "/");
    graph.conn.execute("INSERT INTO meta VALUES ('worktree:' || ?1, ?2)", [own.as_str(), cwd]).unwrap();
    assert_eq!(
        (of_worker(&commit).unwrap(), of_worker(&Compare::Session).unwrap_err().as_str()),
        (vec!["page.rs".to_string()], GONE)
    );
    let tx = graph.conn.unchecked_transaction().unwrap();
    for (rel, id, label) in
        [("committed", "commit:page", format!("{hash} page")), ("edited", "file:page", "page.rs".into())]
    {
        put_node(&tx, id, id.split(':').next().unwrap(), &label, "", "2026-01-02T03:08:06Z").unwrap();
        put_edge(&tx, &worker, rel, id, "2026-01-02T03:08:06Z").unwrap();
    }
    tx.commit().unwrap();
    let files = app.changed_files(&worker, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["page.rs"]);
    assert!(app.diffs(&worker, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+page"));
    assert_eq!([Compare::Uncommitted, Compare::Branch].map(|compare| of_worker(&compare).unwrap_err()), [GONE, GONE]);
    fs::remove_file(written).unwrap();
    fs::remove_file(root.join("codex-task")).unwrap();
}

/// Commands go only to an agent that says it runs them.
pub fn commands_go_only_where_they_run(here: &Here) {
    let Here { folders, app, asks, open, .. } = here;
    assert_eq!(app.commands(open).unwrap(), [], "this Codex lists none");
    assert!(
        app.send(open, "/compact", &Choice::default()).is_err()
            && app.send(asks, "/compact", &Choice::default()).is_err()
    );
    let mod_file = |name: &str| folders.data.join("claude").join(format!("{ASKS}.{name}"));
    fs::create_dir_all(folders.data.join("claude")).unwrap();
    fs::write(mod_file("commands"), r#"[{"name":"compact","description":"Shorten it","source":"builtin"}]"#).unwrap();
    here.until(60, &|find| {
        fs::write(mod_file("alive"), "").unwrap();
        find(ASKS).is_some_and(|s| s.blocked.is_none() && s.needs_you.is_some())
    });
    assert_eq!(app.commands(asks).unwrap(), [Run { name: "compact".into(), about: "Shorten it".into() }]);
    app.send(asks, "/compact now", &Choice::default()).unwrap();
    assert!(app.send(asks, "/login", &Choice::default()).is_err());
    let queue = app.detail(asks).unwrap().queue;
    assert_eq!((queue.len(), queue[0].text.as_str(), queue[0].editable), (1, "/compact now", true));
    app.remove_followup(asks, queue[0].id).unwrap();
    for name in ["alive", "commands"] {
        fs::remove_file(mod_file(name)).unwrap();
    }
}

/// A finished session says that it goes on, and what it may do then. What its rows say of its last turn shows while it is
/// open.
pub fn a_finished_session_says_whether_it_goes_on(here: &Here) {
    let Here { root, folders, shop, project, rollout, lock, app, open, .. } = here;
    let turn = r#"{"type":"turn_context","payload":{"sandbox_policy":{"type":"workspace-write"}}}
{"type":"event_msg","timestamp":"2026-01-02T03:08:05Z","payload":{"type":"task_started"}}
{"type":"event_msg","timestamp":"2026-01-02T03:08:06Z","payload":{"type":"task_complete"}}
"#;
    fs::write(rollout, fs::read_to_string(rollout).unwrap() + turn).unwrap();
    here.until(20, &|find| find(OPEN).is_some_and(|s| s.rests() && !s.goes_on && s.rights.is_none()));
    lock.unlock().unwrap();
    here.until(20, &|find| find(OPEN).is_some_and(|s| s.is_closed() && s.goes_on && s.rights == Some(Rights::Write)));
    let away = root.join("away");
    fs::rename(shop, &away).unwrap();
    let gone = |s: &Session| !s.goes_on && s.blocked.as_deref().and_then(Blocked::named) == Some(Blocked::FolderGone);
    assert!(app.overview().unwrap().sessions.iter().any(|s| s.id == *open && gone(s)));
    // What an agent gets to read about it, a second later at most.
    let look = || {
        let read = || Store::open(&folders.graph()).unwrap().read(open, None, "", "agentmind").unwrap();
        let begun = Instant::now();
        while !read().contains("> state: Finished\n") {
            assert!(begun.elapsed() < Duration::from_secs(10), "{}", read());
            std::thread::sleep(Duration::from_millis(200));
        }
        read()
    };
    assert!(look().contains("> takes no work now: The folder of this session is gone"));
    fs::rename(&away, shop).unwrap();
    // Claude Code deletes old transcripts. The graph keeps what it read, but nothing can go on from there.
    let asks = || {
        app.overview()
            .unwrap()
            .sessions
            .iter()
            .find(|s| s.id == format!("session:{ASKS}"))
            .map(|s| (s.goes_on, s.blocked.clone()))
            .unwrap()
    };
    assert_eq!(asks(), (true, None));
    assert!(!look().contains("takes no work"));
    fs::remove_file(project.join(format!("{ASKS}.jsonl"))).unwrap();
    assert_eq!(asks(), (false, Some(Blocked::TranscriptGone.to_string())));
}

/// Nothing goes out after the end, and the next AgentMind can begin.
pub fn the_engine_ends(here: Here) {
    let Here { root, folders, app, open, .. } = here;
    fs::write(root.join("hang"), "").unwrap();
    std::thread::sleep(Duration::from_secs(4)); // Until it is asked again.
    let begun = Instant::now();
    app.stop();
    assert!(begun.elapsed() < Duration::from_secs(5), "an agent that does not answer does not hold up the end");
    let got = fs::read_to_string(root.join("codex-got")).unwrap();
    app.send(&open, "after the end", &Choice::default()).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(fs::read_to_string(root.join("codex-got")).unwrap(), got, "a stopped engine sends nothing");
    drop(app);
    // What a program that is just being started does with the lock of an AgentMind that ended.
    let copy = fs::File::open(folders.data.join("engine.lock")).unwrap();
    copy.lock().unwrap();
    let copied = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(copy);
    });
    let app = App::open(folders).unwrap();
    copied.join().unwrap();
    let sessions = app.overview().unwrap().sessions;
    assert!(
        sessions.iter().filter(|s| s.computer.is_none()).all(|s| s.state == State::Looking && s.was.is_none()),
        "nobody was asked yet: {sessions:#?}"
    );
    drop(app);
    fs::remove_dir_all(root).unwrap();
}
