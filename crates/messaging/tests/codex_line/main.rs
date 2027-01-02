//! What a program of Codex that AgentMind runs does when all goes well, and when it does not, against a stand-in: a
//! copy of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

mod stand_in;

use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did};
use agentmind::models::Choice;
use agentmind::store::{States, Store};
use agentmind::team::{Peer, sent_by, teller};
use agentmind::turns;
use agentmind_messaging::{
    Agent, Homes, LiveSession, Set, What, agent_of, coming, commands, continue_here, deliver, end_ours, enqueue,
    enqueue_command, enqueue_from, enqueue_with, events, facts, let_go, listen, live_sessions, permit, programs,
    queued, remove, send_now, session_models, session_modes, set_at_provider, start_from, start_in, start_typed, stop,
    tell, tend,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        "codex" => codex(&args),
        _ if args.iter().any(|a| a == "--list") => println!("codex_runs_on_a_line_of_ours: test"),
        _ => codex_runs_on_a_line_of_ours(),
    }
}

fn codex(args: &[String]) {
    match args[0].as_str() {
        "--version" => {
            let asks = Path::new(&env::var("FAKE").unwrap()).join("version-asks");
            fs::write(&asks, fs::read_to_string(&asks).unwrap_or_default() + "x\n").unwrap();
            println!("codex-cli 0.180.0")
        }
        "login" => {}
        "queue" => fs::write(Path::new(&env::var("FAKE").unwrap()).join("queue"), args.join("|")).unwrap(),
        "app-server" => stand_in::app_server(args, env::var("CODEX_HOME").unwrap().into()),
        other => panic!("{other}"),
    }
}

struct Lab {
    root: PathBuf,
    shop: PathBuf,
    homes: Homes,
    store: Store,
    count: u32,
}

impl Lab {
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_default()
    }

    fn got(&self, method: &str) -> Value {
        let rows = self.read("codex-got");
        let mut rows = rows.lines().rev().map(|line| serde_json::from_str::<Value>(line).unwrap());
        rows.find(|row| row["method"] == method).map_or(Value::Null, |row| row["params"].clone())
    }

    fn said(&self) -> Vec<String> {
        self.read("codex-said").lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn finished(&mut self, sandbox: &str) -> String {
        self.count += 1;
        let id = format!("99999999-0000-7000-8000-{:012}", self.count);
        let rows = stand_in::begins(&self.shop, sandbox).map(|row| format!("{row}\n")).concat();
        fs::write(stand_in::transcript(&self.homes.codex, &id), rows).unwrap();
        self.look(&id);
        id
    }

    fn look(&mut self, id: &str) {
        let file = stand_in::transcript(&self.homes.codex, id);
        Ingester::new().file(&mut self.store, Agent::Codex, &file).unwrap();
    }

    fn deliver(&self) -> usize {
        deliver(&self.store, &self.homes, Agent::Codex).unwrap()
    }

    fn live(&self, id: &str) -> Option<LiveSession> {
        live_sessions(&self.store, &self.homes, Agent::Codex).unwrap().into_iter().find(|live| live.session == id)
    }

    fn until(&self, id: &str, wanted: impl Fn(Option<&LiveSession>) -> bool) {
        let began = Instant::now();
        loop {
            let live = self.live(id);
            if wanted(live.as_ref()) {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "it stays {live:?}, {}", self.last(id));
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn rests(&self, id: &str) {
        self.until(id, |live| live.is_none_or(|live| live.busy == Some(false)));
    }

    fn says(&self, id: &str, text: &str) {
        enqueue(&self.store, id, text).unwrap();
        assert_eq!(self.deliver(), 1, "{text}: {}", self.last(id));
        self.rests(id);
    }

    fn last(&self, id: &str) -> String {
        queued(&self.store, id).unwrap().pop().map(|last| last.status).unwrap_or_default()
    }

    fn starts(&self) -> usize {
        self.read("codex-starts").lines().count()
    }

    fn hears(&self, id: &str, enough: impl Fn(&Did) -> bool) -> Vec<Did> {
        let (mut all, began) = (Vec::new(), Instant::now());
        let mut tell = |did: Option<(Did, i64)>| {
            let over = did.as_ref().is_some_and(|(did, _)| enough(did));
            all.extend(did.map(|(did, _)| did));
            !over && began.elapsed() < Duration::from_secs(20)
        };
        listen(&self.homes, Agent::Codex, id, &mut tell).unwrap();
        all
    }

    fn turn(&self, id: &str) -> String {
        let all = self.hears(id, |did| matches!(did, Did::Turn(_)));
        all.into_iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None }).unwrap()
    }

    fn stops(&self, id: &str) {
        stop(&self.store, &self.homes, id, &self.turn(id)).unwrap();
        assert!(self.live(id).is_none(), "nobody needs the program any more");
    }
}

// One test in a program of its own, because it changes this process's environment.
fn codex_runs_on_a_line_of_ours() {
    let root = env::temp_dir().join(format!("agentmind-codex-line-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, shop) = (root.join("bin"), root.join("shop"));
    for dir in [&bin, &shop, &root.join("codex/sessions/2026/01/02"), &root.join("data")] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::copy(env::current_exe().unwrap(), bin.join(format!("codex{}", env::consts::EXE_SUFFIX))).unwrap();
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var("CODEX_HOME", root.join("codex"));
        env::set_var("PATH", &bin); // So a real agent can never be found.
        // Installers put agents below it too, outside the PATH (issue 143).
        for var in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            env::set_var(var, bin.with_file_name("home"));
        }
        env::remove_var("CODEX_INSTALL_DIR");
        env::set_var("SHELL", bin.join("none"));
    }
    let homes = Homes {
        data: root.join("data"),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        vscode: root.join("vscode"),
    };
    let store = Store::open(&homes.data.join("graph.db")).unwrap();
    let mut lab = Lab { root: root.clone(), shop, homes, store, count: 0 };

    a_task_and_what_follows_it(&mut lab);
    a_question_comes_to_the_person(&mut lab);
    a_stop_is_checked(&mut lab);
    what_was_cut_off_goes_on(&mut lab);
    the_work_of_another_session_goes_on_as_theirs(&mut lab);
    an_error_has_a_reason(&mut lab);
    nobody_gets_more_rights(&mut lab);
    the_rights_from_before_an_edit_are_over(&mut lab);
    nobody_else_writes_in_it(&mut lab);
    a_session_comes_here_once_its_lock_is_free(&mut lab);
    a_name_and_the_archive_stand_at_the_provider(&mut lab);
    a_turn_in_an_archived_thread_unarchives_it_first(&mut lab);
    every_copy_is_named(&bin);

    end_ours();
    drop(lab); // Windows does not delete an open file.
    fs::remove_dir_all(&root).unwrap();
}

/// What the person sets in AgentMind goes to Codex by its own requests, and never into a thread that another program holds.
fn a_name_and_the_archive_stand_at_the_provider(lab: &mut Lab) {
    end_ours();
    let id = lab.finished("read-only");
    let set = |lab: &Lab, what: &Set| set_at_provider(agent_of(&lab.store, &id).unwrap(), &lab.homes, &id, what);
    set(lab, &Set::Name("Tidy up".into())).unwrap();
    assert_eq!(lab.got("thread/name/set"), json!({ "threadId": id, "name": "Tidy up" }));
    set(lab, &Set::Archive(true)).unwrap();
    assert_eq!(lab.got("thread/archive"), json!({ "threadId": id }));
    set(lab, &Set::Archive(false)).unwrap();
    assert_eq!(lab.got("thread/unarchive"), json!({ "threadId": id }));
    set(lab, &Set::Name("  ".into())).unwrap();
    assert_eq!(lab.got("thread/name/set")["name"], "Tidy up", "an empty name is not sent");

    let file = fs::File::create(lab.homes.codex.join(format!("thread-writer-locks/{id}.lock"))).unwrap();
    file.try_lock().unwrap();
    let before = lab.read("codex-got");
    assert!(set(lab, &Set::Archive(true)).is_err(), "another program holds it");
    assert_eq!(lab.read("codex-got"), before, "and nothing was asked of Codex");
}

/// Codex refuses a turn in an archived thread. The reader has followed its file into `archived_sessions`.
fn a_turn_in_an_archived_thread_unarchives_it_first(lab: &mut Lab) {
    end_ours();
    let id = lab.finished("read-only");
    let file = stand_in::transcript(&lab.homes.codex, &id);
    let aside = lab.homes.codex.join("archived_sessions");
    fs::create_dir_all(&aside).unwrap();
    let moved = aside.join(file.file_name().unwrap());
    fs::rename(&file, &moved).unwrap();
    let sql = "UPDATE source SET path = ?1 WHERE session = ?2";
    lab.store.conn.execute(sql, [moved.to_str().unwrap(), &id]).unwrap();
    assert_ne!(lab.got("thread/unarchive")["threadId"], json!(id), "not before the turn");
    lab.says(&id, "go on after the archive");
    assert_eq!(lab.got("thread/unarchive"), json!({ "threadId": id }));
    assert!(file.exists() && !moved.exists(), "it lies where it lay");
}

/// One more where Codex's installer puts it, outside the PATH. Both say the same version, so the first on the PATH runs.
fn every_copy_is_named(bin: &Path) {
    let name = format!("codex{}", env::consts::EXE_SUFFIX);
    let home = bin.with_file_name("home");
    let installed = match cfg!(windows) {
        true => home.join("Programs").join("OpenAI").join("Codex").join("bin"),
        false => home.join(".local").join("bin"),
    };
    fs::create_dir_all(&installed).unwrap();
    fs::copy(bin.join(&name), installed.join(&name)).unwrap();
    let found = programs(Agent::Codex);
    let runs = found.runs.unwrap();
    assert_eq!((runs.file, runs.version.as_deref()), (bin.join(&name), Some("0.180.0")));
    assert_eq!(found.others.iter().map(|other| other.file.clone()).collect::<Vec<_>>(), [installed.join(&name)]);
}

fn a_session_comes_here_once_its_lock_is_free(lab: &mut Lab) {
    end_ours();
    let id = lab.finished("read-only");
    let file = fs::File::create(lab.homes.codex.join(format!("thread-writer-locks/{id}.lock"))).unwrap();
    file.try_lock().unwrap();
    let _ = fs::remove_file(lab.root.join("queue"));
    let moves = |lab: &Lab| {
        let heard = facts::facts(&lab.store, &lab.homes, Agent::Codex).facts;
        heard.into_iter().any(|fact| fact.live.session == id && fact.moves)
    };
    assert!(moves(lab), "it is open in a program that shares it with nobody");
    // Each look for open sessions asks whether this Codex queues, and that starts nothing while its file stays.
    let asks = lab.read("version-asks").lines().count();
    assert!(moves(lab) && moves(lab) && lab.read("version-asks").lines().count() == asks);
    let starts = lab.starts();
    continue_here(&lab.store, &id, None).unwrap();
    assert!(session_modes(&lab.store, &lab.homes, &id).unwrap().all.len() > 1);
    enqueue(&lab.store, &id, "once it is here").unwrap();
    assert_eq!((lab.deliver(), lab.starts(), lab.read("queue").as_str()), (0, starts, ""));
    file.unlock().unwrap();
    file.try_lock().unwrap(); // Opened again meanwhile.
    assert_eq!((lab.deliver(), lab.starts()), (0, starts));
    file.unlock().unwrap();
    assert_eq!((lab.deliver(), lab.starts()), (1, starts + 1), "{}", lab.last(&id));
    lab.rests(&id);
    assert!(lab.said().ends_with(&["once it is here".into()]) && coming(&lab.store).unwrap().is_empty());
    assert!(file.try_lock().is_err() && !moves(lab), "ours has it now");
    let_go(&lab.store, &lab.homes, &id, false).unwrap();
    assert!(file.try_lock().is_ok());
}

fn a_task_and_what_follows_it(lab: &mut Lab) {
    let choice = Choice { mode: Some("workspace".into()), ..Choice::new(Some("gpt-made-up"), Some("low")) };
    let id = start_in(&lab.store, &lab.homes, Agent::Codex, &lab.shop, None, "Begin", &choice).unwrap();
    let settings = json!({ "threadId": id, "model": "gpt-made-up", "effort": "low", "permissions": ":workspace", "approvalPolicy": "on-request", "approvalsReviewer": "user" });
    assert_eq!(lab.got("thread/settings/update"), settings);
    assert_eq!(lab.got("thread/start"), json!({}), "with a folder Codex would note that it is trusted");
    lab.rests(&id);
    let live = lab.live(&id).unwrap();
    assert!(live.can_send && live.joins && live.started_at.is_some());
    let names: Vec<_> = commands(&lab.homes, Agent::Codex, &id).into_iter().map(|command| command.name).collect();
    assert_eq!(names, ["compact", "review", "ship"]);
    let begun = events(&lab.store, Some(&id), 0).unwrap();
    assert!(begun.iter().any(|event| event.what == What::ProgramStarted && event.way == "a program of AgentMind"));
    lab.look(&id);
    lab.says(&id, "More");
    assert_eq!((lab.last(&id).as_str(), lab.starts()), ("sent", 1), "the same program takes it");
    enqueue(&lab.store, &id, "waits").unwrap();
    assert_eq!(lab.deliver(), 1);
    assert_eq!(lab.live(&id).unwrap().busy, Some(true));
    // A mode that the turn has already changes nothing, so the words go into it all the same.
    let now = session_modes(&lab.store, &lab.homes, &id).unwrap().now.unwrap().id;
    let other = if now == "read-only" { "workspace" } else { "read-only" };
    let in_mode = |text: &str, mode: &str| {
        enqueue_with(&lab.store, &id, text, &Choice { mode: Some(mode.into()), ..Choice::default() }).unwrap()
    };
    let refused = in_mode("another mode", other);
    assert!(send_now(&lab.store, &lab.homes, &id, refused).is_err());
    remove(&lab.store, &id, refused).unwrap();
    in_mode("into it", &now);
    enqueue(&lab.store, &id, "after it").unwrap();
    assert_eq!(lab.deliver(), 0);
    send_now(&lab.store, &lab.homes, &id, queued(&lab.store, &id).unwrap()[2].id).unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.until(&id, |_| queued(&lab.store, &id).unwrap()[2].status == "sent");
    assert_eq!(
        (lab.got("turn/steer")["input"][0]["text"].as_str(), lab.last(&id).as_str()),
        (Some("into it"), "waiting")
    );
    let other = lab.finished("read-only");
    // A session has a name only once somebody wrote to it.
    let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Totals', '', '2026-01-01T00:00:00Z')";
    lab.store.conn.execute(sql, [&other]).unwrap();
    another_agent_writes_into_the_turn(lab, &id, &other);
    let steered = lab.read("codex-got").lines().filter(|row| row.contains("turn/steer")).collect::<String>();
    assert!(steered.contains("Round up") && steered.matches(" is over: Failed").count() == 1, "{steered}");
    lab.stops(&id);
    a_notice_starts_nothing(lab, &id, &other);
    for command in ["/review the cart", "/ship it"] {
        enqueue_command(&lab.store, &id, command, &Choice::default(), None).unwrap();
        assert_eq!(lab.deliver(), 1, "{}", lab.last(&id));
        lab.rests(&id);
    }
    assert_eq!(lab.got("review/start")["target"]["instructions"], "the cart");
    assert_eq!(lab.said().last().unwrap(), "$ship it");
    let begin = |text| start_typed(&lab.store, &lab.homes, Agent::Codex, &lab.shop, None, text, &Choice::default());
    let id = begin("/ship the cart").unwrap();
    assert_eq!(lab.said().last().unwrap(), "$ship the cart");
    assert!(begin("/compact").is_err() && begin("/made-up").is_err());
    lab.rests(&id);
}

fn a_question_comes_to_the_person(lab: &mut Lab) {
    let id = lab.finished("read-only");
    enqueue(&lab.store, &id, "ask").unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.until(&id, |live| live.is_some_and(|live| live.needs_you.is_some()));
    let heard = lab.hears(&id, |did| matches!(did, Did::Wants(_)));
    let Some(Did::Wants(asked)) = heard.last() else { panic!("{heard:?}") };
    assert!(asked.open && asked.lasting.is_none() && asked.text == "ls");
    enqueue(&lab.store, &id, "waits for the answer").unwrap();
    assert_eq!(lab.deliver(), 0);
    permit(&lab.store, &lab.homes, &id, &asked.id, &Answer::Allow).unwrap();
    assert!(permit(&lab.store, &lab.homes, &id, &asked.id, &Answer::Deny).is_err(), "it counts once");
    lab.rests(&id);
    assert!(lab.read("codex-got").contains(r#"{"id":0,"result":{"decision":"accept"}}"#));
    assert_eq!(lab.deliver(), 1);
    lab.rests(&id);
}

fn a_stop_is_checked(lab: &mut Lab) {
    let id = lab.finished("read-only");
    for (words, stubborn) in [("waits", false), ("silent", false), ("waits", true)] {
        if stubborn {
            fs::write(lab.root.join("stubborn"), "").unwrap();
        }
        enqueue(&lab.store, &id, words).unwrap();
        assert_eq!(lab.deliver(), 1);
        enqueue(&lab.store, &id, "behind it").unwrap();
        stop(&lab.store, &lab.homes, &id, "turn-0").unwrap();
        assert!(lab.live(&id).unwrap().busy == Some(true), "that was another turn");
        let began = Instant::now();
        lab.stops(&id);
        assert!(began.elapsed() < Duration::from_secs(40));
        let forced = events(&lab.store, Some(&id), 0).unwrap().iter().any(|event| event.what == What::Forced);
        assert_eq!(forced, stubborn);
        assert_eq!((lab.deliver(), lab.last(&id).as_str()), (0, "waiting"), "what waits is for the person to let go");
        assert_eq!(fs::read_dir(lab.homes.data.join("codex-line")).unwrap().count(), 0, "it never goes on by itself");
        let waits: Vec<_> =
            queued(&lab.store, &id).unwrap().into_iter().filter(|one| one.status == "waiting").collect();
        let texts: Vec<_> = waits.iter().map(|one| one.text.as_str()).collect();
        assert_eq!(texts, if words == "silent" { vec!["silent", "behind it"] } else { vec!["behind it"] });
        waits.iter().for_each(|one| remove(&lab.store, &id, one.id).unwrap());
    }
    fs::remove_file(lab.root.join("stubborn")).unwrap();
    lab.says(&id, "It goes on");
}

fn what_was_cut_off_goes_on(lab: &mut Lab) {
    let id = lab.finished("read-only");
    let aborted = || json!({ "type": "event_msg", "timestamp": "2099-01-01T00:00:00.000Z", "payload": { "type": "turn_aborted", "reason": "interrupted" } });
    enqueue(&lab.store, &id, "waits").unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.hears(&id, |did| matches!(did, Did::Turn(_)));
    let file = stand_in::transcript(&lab.homes.codex, &id);
    let began = Instant::now();
    while !fs::read_to_string(&file).unwrap().contains("\"waits\"") {
        assert!(began.elapsed() < Duration::from_secs(20));
    }
    end_ours();
    let rows = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{rows}{}\n", aborted())).unwrap();
    assert!(lab.live(&id).is_none());
    assert_eq!(lab.deliver(), 1);
    lab.rests(&id);
    assert_eq!(lab.said().last().unwrap(), "Continue");
    assert_eq!(lab.deliver(), 0, "once, and it had an answer");
    assert_eq!(queued(&lab.store, &id).unwrap()[0].status, "sent", "Codex had written it down");

    enqueue(&lab.store, &id, "waits").unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.hears(&id, |did| matches!(did, Did::Turn(_)));
    end_ours();
    let ended =
        json!({ "type": "event_msg", "timestamp": "2099-01-02T00:00:00.000Z", "payload": { "type": "task_complete" } });
    let rows = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{rows}{ended}\n")).unwrap();
    assert_eq!(lab.deliver(), 0);
    assert!(!lab.homes.data.join("codex-line").join(&id).exists());

    let id = lab.finished("read-only");
    enqueue(&lab.store, &id, "die").unwrap();
    let (before, began) = (lab.starts(), Instant::now());
    while !lab.last(&id).starts_with("failed") {
        lab.deliver();
        assert!(began.elapsed() < Duration::from_secs(20), "{}", lab.last(&id));
    }
    assert_eq!(lab.starts() - before, 4, "once, and three times more");
    assert!(lab.last(&id).contains("cut off three times"));
    assert_eq!(queued(&lab.store, &id).unwrap().pop().unwrap().text, "die", "it can be sent once more");
}

/// Issue 130.
fn the_work_of_another_session_goes_on_as_theirs(lab: &mut Lab) {
    let (other, id) = (lab.finished("read-only"), lab.finished("read-only"));
    for one in [&other, &id] {
        lab.says(one, "Begin");
        lab.look(one);
    }
    tell(&lab.store, &lab.homes, Some(&other), "shop", &id, "waits", false).unwrap();
    assert_eq!(lab.deliver(), 1, "{}", lab.last(&id));
    lab.turn(&id);
    let (file, began) = (stand_in::transcript(&lab.homes.codex, &id), Instant::now());
    while !fs::read_to_string(&file).unwrap().contains("waits") {
        assert!(began.elapsed() < Duration::from_secs(20));
    }
    end_ours();
    lab.look(&id);
    assert_eq!(lab.deliver(), 1);
    lab.rests(&id);
    let said = lab.said().pop().unwrap();
    let (name, words) = sent_by("Follow-up", &said).unwrap();
    assert_eq!((teller(name).unwrap().1, words), (Some(other.as_str()), "Continue"));
}

fn an_error_has_a_reason(lab: &mut Lab) {
    let id = lab.finished("read-only");
    enqueue(&lab.store, &id, "fails").unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.until(&id, |_| lab.last(&id).starts_with("failed"));
    let failed = queued(&lab.store, &id).unwrap().pop().unwrap();
    assert_eq!(
        (failed.text.as_str(), failed.status.as_str()),
        ("Continue", "failed: Codex stopped with an error. Made-up reason")
    );
    assert_eq!(lab.deliver(), 0, "only the person sends it again");
    remove(&lab.store, &id, failed.id).unwrap();

    enqueue(&lab.store, &id, "offline").unwrap();
    assert_eq!(lab.deliver(), 1);
    let heard = lab.hears(&id, |did| matches!(did, Did::Word(_)));
    assert_eq!(heard.last(), Some(&Did::Word("Reconnecting… waiting for network".into())));
    assert_eq!(lab.live(&id).unwrap().busy, Some(true));
    lab.stops(&id);

    fs::write(lab.root.join("broken"), "").unwrap();
    enqueue(&lab.store, &id, "never").unwrap();
    assert_eq!(lab.deliver(), 0);
    assert!(lab.last(&id).contains("Codex could not start: Error loading config.toml: made up"), "{}", lab.last(&id));
    fs::remove_file(lab.root.join("broken")).unwrap();
}

fn nobody_gets_more_rights(lab: &mut Lab) {
    // Codex forgets a sandbox without a name, so it is said again.
    let id = lab.finished("workspace-write");
    lab.says(&id, "one");
    assert_eq!(lab.got("thread/settings/update")["sandboxPolicy"]["type"], "workspaceWrite");
    // What the person allowed in it is not for a stranger, whose words get a program of their own.
    lab.look(&id);
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    let before = lab.starts();
    from_stranger(&lab.store, &id, &sam, "from Sam");
    assert_eq!((lab.deliver(), lab.starts() - before), (1, 1));
    lab.rests(&id);
    let id = lab.finished("danger-full-access");
    lab.says(&id, "one");
    lab.look(&id);
    from_stranger(&lab.store, &id, &sam, "from Sam");
    assert_eq!(lab.deliver(), 0);
    assert!(lab.last(&id).contains("Only the person at that computer"), "{}", lab.last(&id));
    let shop = lab.shop.to_str().unwrap();
    start_from(&lab.store, &lab.homes, (Agent::Codex, None), shop, &sam, "Begin", &Choice::default()).unwrap();
    assert_eq!(lab.got("thread/start"), json!({ "approvalPolicy": "never" }));
}

fn the_rights_from_before_an_edit_are_over(lab: &mut Lab) {
    let id = lab.finished("danger-full-access");
    // After an edit in Codex the session goes on in a file of its own, and the first one stays.
    let edited = format!("{id}_99999999-0000-7000-8000-000000009999");
    let rows = stand_in::begins(&lab.shop, "read-only").map(|row| format!("{row}\n")).concat();
    fs::write(stand_in::transcript(&lab.homes.codex, &edited), rows).unwrap();
    lab.look(&edited);
    assert_eq!(session_modes(&lab.store, &lab.homes, &id).unwrap().now.unwrap().id, "read-only");
    lab.says(&id, "one");
    assert_ne!(
        lab.got("thread/settings/update")["threadId"],
        id.as_str(),
        "it has the rights of its last turn already"
    );
}

fn nobody_else_writes_in_it(lab: &mut Lab) {
    end_ours();
    let id = lab.finished("read-only");
    let lock = fs::File::create(lab.homes.codex.join(format!("thread-writer-locks/{id}.lock"))).unwrap();
    lock.lock().unwrap();
    let before = lab.starts();
    enqueue(&lab.store, &id, "for the terminal").unwrap();
    // Nobody knows yet whether it works, so it counts as free.
    assert_eq!((lab.deliver(), lab.starts()), (1, before));
    assert!(lab.read("queue").ends_with(&format!("--thread|{id}|--message=for the terminal")));
    assert!(events(&lab.store, Some(&id), 0).unwrap().iter().all(|event| event.way == "Codex's own server"));
    drop(lock);
    lab.store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE status = 'given'", []).unwrap();
    lab.says(&id, "here again");
    assert_eq!(lab.starts(), before + 1);
    // One of ours holds a lock too, and can still choose.
    assert!(!turns::stopped(&lab.store.conn, &id).unwrap());
    let why = session_models(&lab.store, &lab.homes, &id).map_or_else(|why| why.to_string(), |_| String::new());
    assert!(!why.contains("Change them there"), "{why}");
    enqueue_with(&lab.store, &id, "never", &Choice::new(Some("refused"), None)).unwrap();
    assert_eq!(lab.deliver(), 0);
    assert!(lab.last(&id).ends_with("could not change that: made up Nothing was sent."), "{}", lab.last(&id));
}

/// The turn of the session `id` runs, and something of its person waits for the end.
fn another_agent_writes_into_the_turn(lab: &Lab, id: &str, other: &str) {
    let (work, _) = tell(&lab.store, &lab.homes, Some(other), "shop", id, "Round up", false).unwrap();
    assert_eq!(lab.deliver(), 1);
    lab.until(id, |live| {
        assert_eq!(live.unwrap().busy, Some(true), "the turn goes on");
        queued(&lab.store, id).unwrap().iter().any(|one| one.id == work && one.status == "sent")
    });
    let before = queued(&lab.store, id).unwrap().len();
    work_is_over(lab, id, other);
    work_is_over_once(lab, id, before + 1);
    assert_eq!(lab.deliver(), 1);
    lab.until(id, |live| {
        assert_eq!(live.unwrap().busy, Some(true), "the turn goes on");
        queued(&lab.store, id).unwrap().iter().filter(|one| one.status == "waiting").count() == 1
    });
    assert_eq!((lab.deliver(), lab.last(id).as_str(), lab.starts()), (0, "waiting", 1), "what the person wrote waits");
}

/// The session `id` gave work to the `other` one, and hears by itself what came of it.
fn work_is_over(lab: &Lab, id: &str, other: &str) {
    let (number, _) = tell(&lab.store, &lab.homes, Some(id), "shop", other, "Round down", true).unwrap();
    lab.store.conn.execute("UPDATE follow_up SET status = 'failed: made up' WHERE id = ?1", [number]).unwrap();
    let open = [(format!("session:{id}"), "Working".to_string())].into();
    lab.store.note_states(&States { open, ..States::default() }).unwrap();
}

fn work_is_over_once(lab: &Lab, id: &str, count: usize) {
    for _ in 0..2 {
        tend(&lab.store).unwrap();
        assert_eq!(queued(&lab.store, id).unwrap().len(), count);
    }
}

fn a_notice_starts_nothing(lab: &Lab, id: &str, other: &str) {
    let waits = queued(&lab.store, id).unwrap().pop().unwrap();
    assert_eq!(waits.status, "waiting");
    agentmind_messaging::remove(&lab.store, id, waits.id).unwrap();
    work_is_over(lab, id, other);
    work_is_over_once(lab, id, queued(&lab.store, id).unwrap().len() + 1);
    agentmind_messaging::go_on(&lab.store, id).unwrap();
    let starts = lab.starts();
    assert_eq!((lab.deliver(), lab.starts()), (0, starts), "its person closed it");
    let notice = queued(&lab.store, id).unwrap().into_iter().find(|one| one.status == "waiting").unwrap();
    agentmind_messaging::remove(&lab.store, id, notice.id).unwrap();
    lab.store.note_states(&States::default()).unwrap();
}

/// Of a device that is not connected any more: what comes from there has the narrower rights of ADR 0003. One that is connected
/// has those of the session (ADR 0045).
fn from_stranger(store: &Store, session: &str, sender: &Peer, text: &str) {
    let member = "INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING";
    store.conn.execute(member, [&sender.id]).unwrap();
    enqueue_from(store, session, sender, text, &Choice::default()).unwrap();
    store.conn.execute("DELETE FROM computer WHERE id = ?1", [&sender.id]).unwrap();
}
