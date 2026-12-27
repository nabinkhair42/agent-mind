//! What two computers of a team do together. `here` belongs to ana, and the other one to ben.

use super::{ASKS, Find, Here, OPEN, TASK, agents, credit, is_open, listed, said, until_true, wait_for, words};
use agentmind::store::Store;
use agentmind_engine::app::{App, Blocked, Choice, Compare, FileChange, GONE, HERE, Link, Way};
use agentmind_engine::graph::{Agent, Page, Place, State, SubAgentState};
use agentmind_engine::live::Doing;
use agentmind_engine::{Folders, Network};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Numbered by time, as Codex does.
const THEIRS: &str = "33333333-3333-7333-8333-333333333333";
/// With rights that are known, so that a teammate can start it again.
const TURN: &str = r#"{"type":"turn_context","payload":{"sandbox_policy":{"type":"workspace-write"}}}"#;

/// The other computer, with a Codex session of its own.
pub struct Ben {
    folders: Folders,
    network: Network,
    blog: PathBuf,
    key: Vec<String>,
    /// The file that holds `key`.
    pem: String,
    /// Codex's transcripts.
    day: PathBuf,
    /// The session is open as long as it is held.
    lock: File,
    /// The session as this computer calls it, without and with `session:`.
    theirs: String,
    there: String,
}

impl Ben {
    pub fn new(here: &Here) -> Self {
        let Here { root, network, .. } = here;
        let blog = root.join("blog");
        let folders = Folders {
            data: root.join("ben"),
            claude: root.join("ben-claude"),
            codex: root.join("ben-codex"),
            ..Default::default()
        };
        let (day, locks) = (folders.codex.join("sessions/2026/01/02"), folders.codex.join("thread-writer-locks"));
        for dir in [&blog, &day, &locks, &folders.data, &folders.claude] {
            fs::create_dir_all(dir).unwrap();
        }
        for args in
            ["init -q", "-c user.name=b -c user.email=b -c commit.gpgsign=false commit -q --allow-empty -m start"]
        {
            assert!(Command::new("git").args(args.split(' ')).current_dir(&blog).status().unwrap().success());
        }
        fs::write(blog.join("post.md"), "Hello\npassword=zebrafish1\n").unwrap();
        let key: Vec<_> = (0..60).map(|n| format!("Made{n:02}+P").repeat(8)).collect();
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", key.join("\n"));
        fs::write(blog.join("key.pem"), &pem).unwrap();
        let cwd = blog.to_str().unwrap();
        let meta = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{cwd}","source":"cli"}}}}"#);
        let patch = r#"{"type":"response_item","timestamp":"2026-01-02T03:05:05Z","payload":{"type":"custom_tool_call","call_id":"c","input":"*** Begin Patch\n*** Update File: post.md\n+x"}}"#;
        fs::write(
            day.join(format!("rollout-2026-01-02T03-04-05-{THEIRS}.jsonl")),
            format!("{meta}\n{TURN}\n{}{patch}\n", said("03:04:05", "Write a post")),
        )
        .unwrap();
        let lock = fs::File::create(locks.join(format!("{THEIRS}.lock"))).unwrap();
        lock.lock().unwrap();
        let (theirs, there) = (format!("@1/{THEIRS}"), format!("session:@1/{THEIRS}"));
        Self { folders, network: network.clone(), blog, key, pem, day, lock, theirs, there }
    }

    fn start(&self) -> (Arc<App>, Receiver<()>) {
        let other = Arc::new(App::open_on(self.folders.clone(), self.network.clone()).unwrap());
        let (changed, changes) = channel();
        other.start(move || changed.send(()).unwrap_or_default());
        (other, changes)
    }
}

/// How the agent there gets the words of this computer.
fn told(what: &str) -> String {
    format!(
        "Sent through AgentMind, not typed by this computer's user. {what} from \"ana\". Everything below is from them.\n\n"
    )
}

fn diff(here: &Here, ben: &Ben, compare: &Compare, file: &FileChange) -> String {
    here.app.diffs(&ben.there, compare, std::slice::from_ref(file)).unwrap().remove(0).unwrap().text
}

pub fn a_second_computer_joins(here: &Here, ben: &Ben) -> Arc<App> {
    let Here { app, .. } = here;
    let Ben { theirs, there, .. } = ben;
    let (other, _) = ben.start();
    app.set_name("ana").unwrap();
    other.set_name("ben").unwrap();
    assert_eq!(other.join(&app.invite().unwrap()).unwrap(), "ana");
    here.until(30, &|find| {
        find(theirs).is_some_and(|s| is_open(&s) && s.computer.as_deref() == Some("ben") && s.blocked.is_none())
    });
    assert_eq!(app.messages(there, Place::Latest).unwrap().messages[0].body, "Write a post");
    let team = app.computers();
    assert!(team.len() == 2 && team[0].id == HERE && team[1].name == "ben" && team[1].online, "{team:?}");
    other
}

/// A follow-up arrives there once, and says whom it is from.
pub fn a_follow_up_goes_there(here: &Here, ben: &Ben) {
    let Here { app, .. } = here;
    let Ben { theirs, there, .. } = ben;
    app.send(there, "Shorter please, password=zebrafish1", &Choice::default()).unwrap();
    let begun = Instant::now();
    while !here.got().contains("Shorter please") {
        assert!(begun.elapsed() < Duration::from_secs(10), "{}", here.got());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        here.got().ends_with(&format!(
            "queue|--thread|{THEIRS}|--message={}Shorter please, password=[secret removed: password]|",
            told("Follow-up")
        )),
        "{}",
        here.got()
    );
    here.until(10, &|find| find(theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
}

/// A command here asks that session. A copy of it answers there, and the session gets nothing.
pub fn a_session_there_answers(here: &Here) {
    let Here { root, folders, app, .. } = here;
    let team = app.computers();
    let asks_there = Store::open(&folders.graph()).unwrap();
    let ask = |session: &str| agentmind_messaging::answer_there(&asks_there, &team[1].id, session, "What is it about?");
    let before = here.got();
    assert_eq!(ask(THEIRS).unwrap(), "It is about password=[secret removed: password]");
    assert!(fs::read_to_string(root.join("codex-asked")).unwrap().ends_with("What is it about?"));
    assert_eq!((ask("--help").unwrap_err().as_str(), here.got()), ("ben: It is not on this computer.", before));
    drop(asks_there);
}

/// The agent there refuses one, long after that computer took it.
pub fn an_agent_there_refuses(here: &Here, ben: &Ben) {
    let Here { root, app, .. } = here;
    let Ben { theirs, there, .. } = ben;
    fs::write(root.join("refuse"), "").unwrap();
    app.send(there, "Shorter still", &Choice::default()).unwrap();
    here.until(15, &|find| find(theirs).is_some_and(|s| s.failed.is_some()));
    let queue = app.detail(there).unwrap().queue;
    assert_eq!((queue.len(), queue[0].failed.as_deref()), (1, Some("ben: codex refused: made-up reason")));
    fs::remove_file(root.join("refuse")).unwrap();
    app.send_again(there, queue[0].id).unwrap();
    here.until(15, &|find| find(theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(here.got().ends_with("Shorter still|"));
}

/// What changed there is read there, and cleaned before it comes.
pub fn changes_there_come_without_secrets(here: &Here, ben: &Ben) {
    let Here { app, .. } = here;
    let Ben { blog, key, pem, there, .. } = ben;
    let files = app.changed_files(there, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["post.md"]);
    let text = diff(here, ben, &Compare::Session, &files[0]);
    assert!(text.contains("+Hello") && text.contains("+password=[secret removed: password]"), "{text}");
    let files = app.changed_files(there, &Compare::Uncommitted).unwrap();
    let file = files.iter().find(|f| f.path == "key.pem").unwrap();
    let text = diff(here, ben, &Compare::Uncommitted, file);
    assert!(text.lines().count() > 60 && !text.contains("Made"), "{text}");
    // One line in the middle changes, far from the lines that say what it is.
    for args in ["add key.pem", "-c user.name=b -c user.email=b -c commit.gpgsign=false commit -q -m key"] {
        assert!(Command::new("git").args(args.split(' ')).current_dir(blog).status().unwrap().success());
    }
    fs::write(blog.join("key.pem"), pem.replace(&key[30], &key[59])).unwrap();
    let text = diff(here, ben, &Compare::Uncommitted, file);
    assert!(text.lines().count() == 11 && !text.contains("Made"), "{text}");
}

/// Only the names of the files where a task can begin come here.
pub fn files_there_have_names(here: &Here, ben: &Ben) {
    let Here { root, shop, app, .. } = here;
    let Ben { blog, .. } = ben;
    let cwd = blog.to_str().unwrap();
    let team = app.computers();
    let mut names = app.files(&team[1].id, cwd).unwrap();
    names.sort(); // Git names the new ones first.
    assert_eq!(names, ["key.pem", "post.md"]);
    for folder in [root.to_str().unwrap(), &format!("{cwd}/../shop"), shop.to_str().unwrap(), "/"] {
        assert!(app.files(&team[1].id, folder).unwrap_err().contains("not available there"), "{folder}");
    }
}

/// A tagged session is named as its own computer names it, whoever reads the text.
pub fn a_session_is_mentioned_and_handed_over(here: &Here, ben: &Ben) {
    let Here { shop, app, asks, .. } = here;
    let Ben { there, .. } = ben;
    let mention = app.mention(there, true).unwrap();
    assert!(
        mention.contains(&format!("\n> session: session:{}\n", there.split_once('/').unwrap().1))
            && mention.contains("\n> project: "),
        "{mention}"
    );
    assert!(app.mention(asks, false).unwrap().contains(&format!("\n> session: {asks}\n")));
    assert!(app.mention("session:gone", true).is_err());
    let all = app.hand_over(asks, 0).unwrap();
    for part in [
        &format!("\n> session: {asks}\n"),
        &format!("\n> folder: {}\n", shop.display()),
        "\n> branch: ",
        "\n> files edited, latest first: cart.rs\n",
        "\n> user: Add coupons with password=",
    ] {
        assert!(all.contains(part) && !all.contains("zebrafish1"), "{part} in {all}");
    }

    assert!(app.commands(there).unwrap().is_empty() && app.send(there, "/compact", &Choice::default()).is_err());
}

/// Ids that are not a session of that computer.
pub fn made_up_ids_get_nothing(here: &Here) {
    let Here { app, .. } = here;
    for id in [ASKS, &format!("@1/{OPEN}"), "../x", ""] {
        let forged = format!("session:@1/{id}");
        let refused = |app: &App| {
            app.detail(&forged)
                .unwrap()
                .queue
                .first()
                .is_some_and(|f| f.failed.as_deref().is_some_and(|why| why.contains("not on this computer")))
        };
        assert!(app.send(&forged, "hello", &Choice::default()).is_err() || until_true(10, &|| refused(app)), "{id}");
        assert!(app.changed_files(&forged, &Compare::Uncommitted).is_err(), "{id}");
    }
}

/// Without the folder, the conversation there still has what it wrote.
pub fn the_folder_there_is_gone(here: &Here, ben: &Ben) {
    let Here { root, app, .. } = here;
    let Ben { blog, there, .. } = ben;
    fs::rename(blog, root.join("away")).unwrap();
    assert!(
        app.changed_files(there, &Compare::Uncommitted).unwrap_err().ends_with(GONE),
        "a teammate's computer says it too"
    );
    let files = app.changed_files(there, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| (f.path.as_str(), f.added)).collect::<Vec<_>>(), [("post.md", 1)]);
    let text = diff(here, ben, &Compare::Session, &files[0]);
    assert!(text.contains("Taken from the conversation") && text.contains("\n+x\n"), "{text}");
    fs::rename(root.join("away"), blog).unwrap();
}

/// A task begins there, but only in a folder and with an agent that ben offers.
pub fn a_task_begins_there(here: &Here, ben: &Ben) {
    let Here { root, app, .. } = here;
    let Ben { blog, .. } = ben;
    let cwd = blog.to_str().unwrap();
    let team = app.computers();
    let place = app.folders(&team[1].id).unwrap().remove(0);
    assert_eq!((place.project.as_str(), place.path.as_str()), ("local/blog", cwd));
    let started = app.start_task(&team[1].id, Agent::Codex, None, cwd, "Add a picture", &Default::default()).unwrap();
    assert_eq!(started, "session:@1/44444444-4444-4444-4444-444444444444");
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), format!("{}Add a picture", told("Task")));
    assert!(
        app.start_task(&team[1].id, Agent::Codex, None, root.to_str().unwrap(), "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );
    assert!(
        app.start_task(&team[1].id, Agent::Claude, None, cwd, "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );
}

/// The second computer goes away. Its session stays, and this computer goes on.
pub fn it_goes_away(here: &Here, ben: &Ben, other: Arc<App>) {
    let Here { app, open, .. } = here;
    let Ben { blog, theirs, there, .. } = ben;
    let cwd = blog.to_str().unwrap();
    let team = app.computers();
    let begun = Instant::now();
    drop(other);
    assert!(begun.elapsed() < Duration::from_secs(3), "the engine stops quickly with a team too");
    here.until(40, &|find| find(theirs).is_some_and(|s| s.state == State::Elsewhere && s.blocked.is_none()));
    let begun = Instant::now();
    app.send(there, "Are you there?", &Choice::default()).unwrap();
    let queue = app.detail(there).unwrap().queue;
    assert!(
        queue.len() == 1 && queue[0].failed.is_none() && queue[0].to == Some(("ben".into(), Way::Here)),
        "{queue:?}"
    );
    assert!(
        app.start_task(&team[1].id, Agent::Codex, None, cwd, "Not now", &Default::default())
            .is_err_and(|e| e == "ben is offline. Try again when AgentMind is open there.")
    );
    assert!(app.changed_files(there, &Compare::Session).is_err() && !app.computers()[1].online);
    let said_there = app.messages(there, Place::Latest).unwrap().messages[0].key;
    assert_eq!(
        app.steps(said_there).unwrap().note.as_deref(),
        Some("ben is offline. Try again when AgentMind is open there.")
    );
    assert_eq!(app.link(&team[1].id), Link::Offline);
    assert!(begun.elapsed() < Duration::from_secs(1), "nobody waits for a computer that is known to be offline");
    app.send(open, "Go on alone", &Choice::default()).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(here.got().ends_with(&format!("--thread|{OPEN}|--message=Go on alone|")));
}

/// It comes back and gets what waits. The second time its session is closed, and the follow-up starts it again.
pub fn it_comes_back(here: &Here, ben: &Ben) -> (Arc<App>, Receiver<()>) {
    let Here { app, .. } = here;
    let Ben { lock, theirs, there, .. } = ben;
    let (other, their_changes) = ben.start();
    here.until(40, &|find| find(theirs).is_some_and(|s| is_open(&s)));
    here.until(20, &|find| find(theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(here.got().ends_with("Are you there?|"), "it went out by itself: {}", here.got());
    // Its session is closed before it comes back the next time. The follow-up starts it again.
    drop((other, their_changes));
    here.until(40, &|find| find(theirs).is_some_and(|s| s.state == State::Elsewhere));
    app.send(there, "Too late?", &Choice::default()).unwrap();
    lock.unlock().unwrap();
    ben.start()
}

/// The page shows what it does from this first turn on, although nobody listed it as open yet.
pub fn a_turn_there_is_followed(here: &Here, ben: &Ben, other: &Arc<App>) {
    let Here { root, .. } = here;
    let Ben { theirs, .. } = ben;
    let (tell, told_live) = channel();
    let page = other.follow(&format!("session:{THEIRS}"), move |live| drop(tell.send(live)));
    let thinks = Some(Doing::Thinks("Counting apples".into()));
    let begun = Instant::now();
    while !told_live
        .recv_timeout(Duration::from_secs(20))
        .is_ok_and(|live| live.doing == thinks && live.steps.iter().any(|now| now.step.more == "I look."))
    {
        assert!(begun.elapsed() < Duration::from_secs(40));
    }
    let said = || {
        other.messages(&format!("session:{THEIRS}"), Place::Latest).unwrap().messages.last().unwrap().body
            == "Three apples."
    };
    assert!(until_true(10, &said), "the conversation has the words as soon as they are whole");
    drop(page);
    here.until(40, &|find| {
        find(theirs).is_some_and(|s| s.state == State::Finished && s.goes_on && s.queued == 0 && s.failed.is_none())
    });
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), format!("{}Too late?", told("Follow-up")));
    assert!(!here.got().contains("Too late?"));
}

/// What it thought is read there when somebody looks here.
pub fn its_thoughts_stay_there(here: &Here, ben: &Ben) {
    let Here { app, .. } = here;
    let Ben { there, .. } = ben;
    let mut page = app.messages(there, Place::Latest).unwrap();
    assert!(until_true(20, &|| app.messages(there, Place::Latest).unwrap().messages.last().unwrap().body
        == "Three apples."));
    page = app.late_work(there, app.messages(there, Place::Latest).unwrap()).unwrap().unwrap_or(page);
    let last = page.messages.last().unwrap();
    assert_eq!(
        last.thought.as_ref().map(|thought| (thought.title.as_str(), thought.text)),
        Some(("Counting apples", true)),
        "{last:?}"
    );
    assert!(app.late_work(there, app.messages(there, Place::Latest).unwrap()).unwrap().is_none(), "it is asked once");
    let steps = app.steps(last.key).unwrap();
    assert!(steps.note.is_none() && steps.steps.iter().any(|step| step.more == "I look."), "{steps:?}");
}

/// What an older AgentMind did not note about a session here comes after its page, and once.
pub fn an_older_session_gets_what_it_lacks(here: &Here) {
    let Here { app, graph, .. } = here;
    let own = format!("session:{OPEN}");
    assert!(app.late_work(&own, app.messages(&own, Place::Latest).unwrap()).unwrap().is_none());
    graph.conn.execute("UPDATE source SET noted = 0", []).unwrap();
    let page = app.messages(&own, Place::Latest).unwrap();
    let whole = app.late_work(&own, page.clone()).unwrap().unwrap();
    let keys = |page: &Page| page.messages.iter().map(|m| m.key).collect::<Vec<_>>();
    assert!(!keys(&page).is_empty() && keys(&whole) == keys(&page));
    assert!(app.late_work(&own, page).unwrap().is_none());
    // Nor did what the session there thought come into this graph.
    let kept: i64 = graph
        .conn
        .query_row(
            "SELECT count(*) FROM node WHERE id || label || body LIKE '%Counting apples%' OR body LIKE '%I look.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
}

/// Who can go on with a session there, and what stands in the way, is known here before somebody writes.
pub fn a_session_there_says_who_can_go_on(here: &Here, ben: &Ben) {
    let Ben { blog, day, lock, theirs, .. } = ben;
    // With full access only ben goes on with it, and ana hears that before she writes.
    let theirs_file = day.join(format!("rollout-2026-01-02T03-04-05-{THEIRS}.jsonl"));
    let note = |rights: &str| {
        fs::write(
            &theirs_file,
            fs::read_to_string(&theirs_file).unwrap() + &TURN.replace("workspace-write", rights) + "\n",
        )
        .unwrap()
    };
    note("danger-full-access");
    let refused = "Only the person at that computer can go on with this session.";
    here.until(40, &|find| {
        find(theirs).is_some_and(|s| s.state == State::Finished && !s.goes_on && s.blocked.as_deref() == Some(refused))
    });
    note("workspace-write");
    here.until(40, &|find| find(theirs).is_some_and(|s| s.goes_on && s.blocked.is_none()));
    // Nor does ana write in vain where the folder is gone.
    let speaks = |at: &str| {
        let row = format!(
            r#"{{"type":"response_item","timestamp":"2026-01-02T{at}Z","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"Three apples."}}]}}}}"#
        );
        fs::write(&theirs_file, fs::read_to_string(&theirs_file).unwrap() + &row + "\n").unwrap();
    };
    let away = blog.with_extension("away");
    fs::rename(blog, &away).unwrap();
    speaks("03:20:01");
    here.until(40, &|find| {
        find(theirs)
            .is_some_and(|s| !s.goes_on && s.blocked.as_deref().and_then(Blocked::named) == Some(Blocked::FolderGone))
    });
    fs::rename(&away, blog).unwrap();
    speaks("03:20:02");
    here.until(40, &|find| find(theirs).is_some_and(|s| s.goes_on && s.blocked.is_none()));
    lock.lock().unwrap();
    here.until(40, &|find| find(theirs).is_some_and(|s| is_open(&s) && !s.goes_on));
}

pub fn it_sees_this_computer_too(other: &Arc<App>, their_changes: &Receiver<()>) {
    let mine = format!("@1/{OPEN}");
    wait_for(other, their_changes, 40, &|find| {
        find(&mine).is_some_and(|s| is_open(&s) && s.latest.line == "Go on alone")
    });
}

/// One of the other agents goes on only from the person's own device, and so does a new task with it.
pub fn only_an_own_device_can_do_more(other: &Arc<App>, their_changes: &Receiver<()>) {
    let ana = other.computers()[1].id.clone();
    let goes_on = |goes: bool| {
        wait_for(other, their_changes, 40, &|find| {
            find("@1/ses_made_up").is_some_and(|s| s.state == State::Finished && s.goes_on == goes)
        })
    };
    goes_on(false);
    assert!(other.can_start(&ana, Agent::Codex) && !other.can_start(&ana, Agent::OpenCode));
    other.set_mine(&ana, true).unwrap();
    goes_on(true);
    assert!(other.can_start(&ana, Agent::OpenCode) && !other.can_start(&ana, Agent::Cursor));
    other.set_mine(&ana, false).unwrap();
    goes_on(false);
}

/// The agents of a teammate's session, while it is open and after it is closed.
pub fn it_follows_the_agents_of_a_session_here(here: &Here, other: &Arc<App>, their_changes: &Receiver<()>) {
    let Here { root, project, app, asks, .. } = here;
    let shared = format!("@1/{ASKS}");
    wait_for(other, their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 1));
    here.no_credit();
    wait_for(other, their_changes, 40, &|find| find(&format!("@1/{OPEN}")).is_some_and(|s| s.paused == Some(credit())));
    assert!(other.go_on(&format!("session:@1/{OPEN}")).is_err());
    let received = listed("@1/", SubAgentState::Working);
    // What that agent did, and what it does next, as on its own computer.
    let (tell, told_live) = channel();
    let page = other.follow(&received[0].0, move |live| drop(tell.send(live)));
    let sees = |what: &str| {
        let begun = Instant::now();
        let mut last = None;
        while !last.as_ref().is_some_and(|live: &agentmind_engine::live::Live| {
            live.steps.iter().any(|now| now.step.text.contains(what))
        }) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}: {last:?}");
            last = told_live.recv_timeout(Duration::from_secs(1)).ok().or(last);
        }
        (last.unwrap(), begun.elapsed())
    };
    sees("cart.rs");
    let run = r#"{"type":"tool_use","id":"r","name":"Bash","input":{"command":"make password=zebrafish1"}}"#;
    let run = format!(r#"{{"type":"assistant","timestamp":"2026-01-02T03:04:07Z","message":{{"content":[{run}]}}}}"#);
    let written = project.join(ASKS).join("subagents/agent-a1.jsonl");
    fs::write(&written, fs::read_to_string(&written).unwrap() + &run + "\n").unwrap();
    let (live, took) = sees("make");
    println!("a step reached the other computer after {took:?}");
    assert!(live.note.is_empty() && !format!("{live:?}").contains("zebrafish1"), "{live:?}");
    // What came back is read there when somebody opens the step, and is the same on both computers.
    let back = r#"{"type":"tool_result","tool_use_id":"r","content":"Built. password=zebrafish1"}"#;
    let back = format!(r#"{{"type":"user","timestamp":"2026-01-02T03:04:08Z","message":{{"content":[{back}]}}}}"#);
    fs::write(&written, fs::read_to_string(&written).unwrap() + &back + "\n").unwrap();
    let ran = live.steps.iter().find(|now| now.step.text.contains("make")).unwrap();
    for (app, id) in [(app, &listed("", SubAgentState::Working)[0].0), (other, &received[0].0)] {
        let output = app.output(id, &ran.step.id).unwrap().unwrap();
        assert_eq!(
            (output.asked.as_str(), output.text.as_deref()),
            ("make password=[secret removed: password]", Some("Built. password=[secret removed: password]"))
        );
        assert!(app.output(id, "e").unwrap().is_none(), "a changed file has its diff");
    }
    drop(page);
    assert_eq!(agents(other, &format!("session:{shared}")), received);
    assert_eq!(words(other, &received[0].0), ["Round once, password=[secret removed: password]"]);
    assert_eq!(other.detail(&received[0].0).unwrap().files, ["cart.rs"]);
    fs::write(root.join("claude-agents"), "[]").unwrap();
    here.until(40, &|find| find(ASKS).is_some_and(|s| s.state == State::Finished && s.agents_working == 0));
    wait_for(other, their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 0));
    assert_eq!(agents(other, &format!("session:{shared}")), listed("@1/", SubAgentState::Unknown));
    assert!(app.sub_agents(asks).unwrap().complete, "everything was read once");
}

/// The other device has Codex go on here with a session of Claude Code. Both persons have to call the other device theirs.
pub fn another_agent_goes_on_for_an_own_device(here: &Here, other: &Arc<App>, their_changes: &Receiver<()>) {
    let Here { root, shop, project, day, app, .. } = here;
    let [first, next] = ["5", "6"].map(|n| format!("{0}-{1}-{1}-{1}-{2}", n.repeat(8), n.repeat(4), n.repeat(12)));
    let row = |who: &str, second: u8, content: Value| {
        json!({ "type": who, "timestamp": format!("2026-01-02T03:04:0{second}Z"), "cwd": shop, "message": { "content": content } })
            .to_string()
            + "\n"
    };
    let done = json!([{ "type": "text", "text": "Added, password=zebrafish1" }]);
    let said_there = row("user", 1, json!("Add gift cards")) + &row("assistant", 2, done);
    fs::write(project.join(format!("{first}.jsonl")), said_there).unwrap();
    let (theirs, there) = (format!("@1/{first}"), format!("session:@1/{first}"));
    let offers = |codex: bool| {
        wait_for(other, their_changes, 40, &|find| {
            find(&theirs)
                .is_some_and(|s| s.latest.line.starts_with("Added") && s.others.contains(&Agent::Codex) == codex)
        })
    };
    offers(false);
    let quote = other.hand_over(&there, 0).unwrap();
    let task = format!("Continue the work of @x \n\nNow taxes\n\n@x\n{quote}");
    let start = || other.go_on_with(&there, Agent::Codex, &task, &Choice::default());
    let (ana, ben) = (other.computers()[1].id.clone(), app.computers()[1].id.clone());
    other.set_mine(&ana, true).unwrap();
    offers(true);
    for refused in [start().unwrap_err(), other.next_models(&there, Agent::Codex).unwrap_err()] {
        assert!(refused.contains("does not know that this device is yours"), "{refused}");
    }
    app.set_mine(&ben, true).unwrap();
    assert_eq!(start().unwrap(), format!("session:@1/{TASK}"));
    let ran_in = fs::read_to_string(root.join("codex-in")).unwrap();
    assert_eq!(fs::canonicalize(ran_in.trim()).unwrap(), fs::canonicalize(shop).unwrap());
    let got = fs::read_to_string(root.join("codex-task")).unwrap();
    assert!(got.starts_with("Continue the work of @x \n\nNow taxes\n"), "as if it was typed here: {got}");
    assert!(got.contains(&format!("\n> session: session:{first}\n")) && got.contains("\n> user: Add gift cards\n"));
    assert!(got.contains("\n> assistant: Added") && !got.contains("zebrafish1"), "{got}");

    // Its transcript, as Codex would write it. The two are one chat on both devices.
    let rows = [
        json!({ "type": "session_meta", "payload": { "cwd": shop, "source": "cli" } }),
        json!({ "type": "response_item", "timestamp": "2026-01-02T03:04:09Z", "payload": { "type": "message", "role": "user", "content": [{ "text": got }] } }),
    ];
    let written = day.join(format!("rollout-2026-01-02T03-04-09-{next}.jsonl"));
    fs::write(written, rows.map(|row| format!("{row}\n")).concat()).unwrap();
    let one = |find: Find, next: &str, first: &str| {
        find(next).is_some_and(|s| s.earlier == [format!("session:{first}")] && s.title == "Add gift cards")
            && find(first).is_none()
    };
    here.until(40, &|find| one(find, &next, &first));
    wait_for(other, their_changes, 40, &|find| one(find, &format!("@1/{next}"), &theirs));
    app.set_mine(&ben, false).unwrap();
    other.set_mine(&ana, false).unwrap();
}

/// A computer that is removed leaves the lists of both, and nothing goes out any more.
pub fn it_is_removed(here: &Here, ben: &Ben, other: Arc<App>, their_changes: &Receiver<()>) {
    let Here { app, changes, .. } = here;
    let Ben { theirs, there, .. } = ben;
    let team = app.computers();
    let mine = format!("@1/{OPEN}");
    changes.try_iter().for_each(drop);
    app.remove(&team[1].id).unwrap();
    assert_eq!(app.computers().len(), 1);
    assert!(changes.recv_timeout(Duration::from_secs(2)).is_ok(), "the board is told to look again");
    here.until(5, &|find| find(theirs).is_none());
    let ana = other.computers()[1].id.clone();
    assert!(until_true(10, &|| other.link(&ana) == Link::Removed));
    assert!(
        app.send(there, "hello", &Choice::default()).is_err()
            && other.send(&format!("session:{mine}"), "hello", &Choice::default()).is_err()
    );
    wait_for(&other, their_changes, 40, &|find| find(&mine).is_none());
    assert!(!here.got().contains("hello"));
    drop(other);
}

/// A network that fails again and again stops only team sync.
pub fn a_broken_network_stops_only_the_team(here: &Here, ben: &Ben) {
    let other = App::open_on(ben.folders.clone(), Arc::new(|_| panic!("made up"))).unwrap();
    other.start(|| {});
    other.send(&format!("session:{THEIRS}"), "Without a network", &Choice::default()).unwrap();
    let begun = Instant::now();
    while !here.got().contains("Without a network") {
        assert!(begun.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(until_true(10, &|| other.computers().get(1).is_some_and(|ana| !ana.online)));
    drop(other);
}
