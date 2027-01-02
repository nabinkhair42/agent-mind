//! `here` belongs to ana, and the other computer to ben.

use super::{ASKS, Find, Here, OPEN, TASK, agents, credit, is_open, listed, said, until_true, wait_for, words};
use agentmind::store::Store;
use agentmind_engine::app::{
    Answered, App, Blocked, Choice, Compare, FileChange, GONE, HERE, Link, Shown, Stage, Typed, Way,
};
use agentmind_engine::graph::{Agent, Page, Place, State, SubAgentState, Waits};
use agentmind_engine::live::Doing;
use agentmind_engine::{Folders, Network, Shared};
use agentmind_messaging::{Caller, Wanted};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Numbered by time, as Codex does.
const THEIRS: &str = "33333333-3333-7333-8333-333333333333";
/// With rights that are known, so that a teammate can start it again.
const TURN: &str = r#"{"type":"turn_context","payload":{"turn_id":"t-1","sandbox_policy":{"type":"workspace-write"}}}"#;

pub struct Ben {
    folders: Folders,
    network: Network,
    blog: PathBuf,
    key: Vec<String>,
    pem: String,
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

    /// Its last message begins with `words` and names the file of the skill on the device of Ben.
    fn told_of_the_skill(&self, session: &str, words: &str) -> i64 {
        let sql = "SELECT id, text FROM follow_up WHERE session = ?1 ORDER BY id DESC LIMIT 1";
        let store = Store::open(&self.folders.graph()).unwrap();
        let (id, text): (i64, String) = store.conn.query_row(sql, [session], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        let file = self.folders.claude.join("skills/tidy/SKILL.md").canonicalize().unwrap();
        assert!(text.starts_with(&format!("{words}\n\n")) && text.ends_with(file.to_str().unwrap()), "{text}");
        id
    }

    fn start(&self) -> (Arc<App>, Receiver<()>) {
        crate::say_yes(&self.folders);
        let other = Arc::new(App::open_on(self.folders.clone(), self.network.clone()).unwrap());
        let (changed, changes) = channel();
        other.start(move || changed.send(()).unwrap_or_default());
        (other, changes)
    }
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
    // As a person does for their own computers: each gets everything (ADR 0055).
    for one in [app, &other] {
        let begun = std::time::Instant::now();
        while one.computers().len() < 2 {
            assert!(begun.elapsed().as_secs() < 30, "it knows the other one");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let id = one.computers()[1].id.clone();
        assert_eq!(one.sharing(&id).unwrap(), None, "a new device gets nothing, and its person is asked");
        one.share(&id, &Shared::nothing()).unwrap();
        assert_eq!(one.sharing(&id).unwrap(), Some(Shared::nothing()), "who closes the question is asked no more");
        one.share(&id, &Shared::Everything).unwrap();
        assert_eq!(one.sharing(&id).unwrap(), Some(Shared::Everything));
    }
    here.until(30, &|find| {
        find(theirs).is_some_and(|s| is_open(&s) && s.computer.as_deref() == Some("ben") && s.blocked.is_none())
    });
    assert_eq!(app.messages(there, Place::Latest).unwrap().messages[0].body, "Write a post");
    let team = app.computers();
    assert!(team.len() == 2 && team[0].id == HERE && team[1].name == "ben" && team[1].online, "{team:?}");
    other
}

/// A device with chosen projects gets a terminal that the system keeps in the folder of the session, one with everything
/// a free one (issue 80). Here Ben's computer answers for Ana's.
pub fn a_terminal_there_is_held_for_chosen_projects(here: &Here, ben: &Ben, other: &App) {
    let beside = here.root.join("beside.txt");
    fs::write(&beside, "made-up beside\n").unwrap();
    let read = || {
        let (tell, told) = channel();
        let size = agentmind_engine::shell::Size { columns: 80, lines: 24, cell: (1, 1) };
        let shown = move |shown: Shown| match shown {
            Shown::Printed(bytes) => drop(tell.send(String::from_utf8_lossy(bytes).into_owned())),
            Shown::Refused(why) | Shown::Away(why) => drop(tell.send(why)),
            _ => {}
        };
        let typed = here.app.shell_there(&ben.there, "m", size, shown).unwrap();
        // The quotes keep the typed line itself from ending the wait.
        typed(Typed::Bytes(format!("cat '{}' post.md; echo @do''ne\n", beside.display()).into_bytes()));
        let (mut all, until) = (String::new(), Instant::now() + Duration::from_secs(30));
        while !all.contains("@done") && Instant::now() < until {
            all.push_str(&told.recv_timeout(Duration::from_millis(200)).unwrap_or_default());
        }
        typed(Typed::End);
        all
    };
    let said = read();
    assert!(said.contains("made-up beside") && said.contains("Hello"), "{said}");
    let ana = other.computers().into_iter().find(|one| one.name == "ana").unwrap().id;
    let projects = other.own_projects().unwrap().into_iter().map(|(id, _)| id).collect();
    other.share(&ana, &Shared::Projects(projects)).unwrap();
    let said = read();
    if let Some(why) = agentmind_engine::shell::cannot() {
        assert!(said.contains(why) && !said.contains("made-up beside"), "{said}");
    } else {
        let held = said.contains("sees only the folder") && said.contains("Hello") && !said.contains("made-up beside");
        assert!(held && said.contains("not permitted"), "{said}");
    }
    other.share(&ana, &Shared::Everything).unwrap();
}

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
            "queue|--thread|{THEIRS}|--message=Shorter please, password=[secret removed: password]|"
        )),
        "{}",
        here.got()
    );
    here.until(10, &|find| find(theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
}

pub fn a_session_there_answers(here: &Here, ben: &Ben) {
    let Ben { there, .. } = ben;
    let Here { root, folders, app, .. } = here;
    let team = app.computers();
    let asks_there = Store::open(&folders.graph()).unwrap();
    let ask = |session: &str| {
        agentmind_messaging::answer_there(
            &asks_there,
            &team[1].id,
            session,
            "What is it about?",
            Duration::from_secs(100),
        )
    };
    let before = here.got();
    assert_eq!(ask(THEIRS).unwrap(), "It is about password=[secret removed: password]");
    assert!(fs::read_to_string(root.join("codex-asked")).unwrap().ends_with("What is it about?"));
    assert_eq!((ask("--help").unwrap_err().as_str(), here.got()), ("ben: It is not on this computer.", before.clone()));
    let aside = app.ask_aside(there, "And on the side?", &AtomicBool::new(false)).unwrap();
    assert_eq!((aside.0.as_str(), here.got()), ("It is about password=[secret removed: password]", before));
    let asked = fs::read_to_string(root.join("codex-asked")).unwrap();
    assert!(asked.starts_with("A person who reads this session") && asked.ends_with("And on the side?"), "{asked}");
    drop(asks_there);
}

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

    // Its device looks for the commands of a session there.
    assert!(app.commands(there).unwrap().is_empty());
}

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

pub fn a_task_begins_there(here: &Here, ben: &Ben) {
    let Here { root, app, .. } = here;
    let Ben { blog, .. } = ben;
    let cwd = blog.to_str().unwrap();
    let team = app.computers();
    let place = app.folders(&team[1].id).unwrap().remove(0);
    assert_eq!((place.project.as_str(), place.path.as_str()), ("local/blog", cwd));
    let started = app.start_task(&team[1].id, Agent::Codex, None, cwd, "Add a picture", &Default::default()).unwrap();
    assert_eq!(started, "session:@1/44444444-4444-4444-4444-444444444444");
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), "Add a picture");
    assert!(
        app.start_task(&team[1].id, Agent::Codex, None, root.to_str().unwrap(), "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );
    assert!(
        app.start_task(&team[1].id, Agent::Cursor, None, cwd, "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );
    assert!(app.can_start(&team[1].id, Agent::Claude), "installed there, and no session of it yet");
    assert!(
        app.start_task(&team[1].id, Agent::Claude, None, cwd, "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("does not trust this folder")),
        "only Claude Code itself refuses"
    );
}

pub fn it_goes_away(here: &Here, ben: &Ben, other: Arc<App>) {
    let Here { app, open, .. } = here;
    let Ben { blog, theirs, there, .. } = ben;
    let cwd = blog.to_str().unwrap();
    let team = app.computers();
    let begun = Instant::now();
    drop(other);
    assert!(begun.elapsed() < Duration::from_secs(15), "the engine stops quickly with a team too");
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
    // To connect takes up to 10 seconds, and this asked for it several times.
    assert!(begun.elapsed() < Duration::from_secs(8), "nobody waits for a computer that is known to be offline");
    app.send(open, "Go on alone", &Choice::default()).unwrap();
    here.until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(here.got().ends_with(&format!("--thread|{OPEN}|--message=Go on alone|")));
}

pub fn it_comes_back(here: &Here, ben: &Ben) -> (Arc<App>, Receiver<()>) {
    let Here { app, .. } = here;
    let Ben { lock, theirs, there, .. } = ben;
    let (other, their_changes) = ben.start();
    here.until(40, &|find| find(theirs).is_some_and(|s| is_open(&s)));
    here.until(20, &|find| find(theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(here.got().ends_with("Are you there?|"), "it went out by itself: {}", here.got());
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
        find(theirs).is_some_and(|s| s.is_closed() && s.goes_on && s.queued == 0 && s.failed.is_none())
    });
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), "Too late?");
    assert!(!here.got().contains("Too late?"));
}

pub fn its_thoughts_stay_there(here: &Here, ben: &Ben, other: &App) {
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
    let ids = |app: &App, id: &str| -> Vec<_> {
        let page = app.messages(id, Place::Latest).unwrap();
        page.messages.into_iter().map(|m| (m.who, m.id, m.ended.is_some())).collect()
    };
    let (theirs, own) = (ids(app, there), ids(other, &format!("session:{THEIRS}")));
    assert!(
        theirs == own && theirs.last().unwrap().2 && theirs.iter().all(|(_, id, _)| id.is_some()),
        "{theirs:?} {own:?}"
    );
    let skill = ben.folders.claude.join("skills/tidy");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), "---\nname: tidy\n---\nSort it.\n").unwrap();
    app.fork(Agent::Codex, there, None, "/tidy Write one post").unwrap();
    let got = fs::read_to_string(here.root.join("codex-task")).unwrap();
    assert!(got.starts_with("$tidy Write one post\n\n") && got.ends_with("tidy/SKILL.md"), "{got}");
    let edited = app.edit(there, theirs[0].1.as_deref().unwrap(), "/tidy Write two posts", &Choice::default());
    assert_eq!(edited.unwrap(), format!("session:@1/{TASK}"), "the copy is there too");
    ben.told_of_the_skill(TASK, "$tidy Write two posts");
    let steps = app.steps(last.key).unwrap();
    assert!(steps.note.is_none() && steps.steps.iter().any(|step| step.more == "I look."), "{steps:?}");
}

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

pub fn a_session_there_says_who_can_go_on(here: &Here, ben: &Ben) {
    let Ben { blog, day, lock, theirs, .. } = ben;
    let theirs_file = day.join(format!("rollout-2026-01-02T03-04-05-{THEIRS}.jsonl"));
    let note = |rights: &str| {
        fs::write(
            &theirs_file,
            fs::read_to_string(&theirs_file).unwrap() + &TURN.replace("workspace-write", rights) + "\n",
        )
        .unwrap()
    };
    for rights in ["danger-full-access", "workspace-write"] {
        note(rights);
        here.until(40, &|find| find(theirs).is_some_and(|s| s.is_closed() && s.goes_on && s.blocked.is_none()));
    }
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

pub fn another_device_goes_on_with_all_agents(other: &Arc<App>, their_changes: &Receiver<()>) {
    let ana = other.computers()[1].id.clone();
    wait_for(other, their_changes, 40, &|find| find("@1/ses_made_up").is_some_and(|s| s.is_closed() && s.goes_on));
    assert!([Agent::Codex, Agent::OpenCode].iter().all(|agent| other.can_start(&ana, *agent)));
    assert!(!other.can_start(&ana, Agent::Cursor));
}

pub fn it_follows_the_agents_of_a_session_here(here: &Here, other: &Arc<App>, their_changes: &Receiver<()>) {
    let Here { root, project, app, asks, .. } = here;
    let shared = format!("@1/{ASKS}");
    wait_for(other, their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 1));
    here.no_credit();
    wait_for(other, their_changes, 40, &|find| find(&format!("@1/{OPEN}")).is_some_and(|s| s.paused == Some(credit())));
    let received = listed("@1/", SubAgentState::Working);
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
    // Of a step that began long ago the list says nothing.
    let now = "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";
    let now: String = here.graph.conn.query_row(now, [], |r| r.get(0)).unwrap();
    let run = format!(r#"{{"type":"assistant","timestamp":"{now}","message":{{"content":[{run}]}}}}"#);
    let written = project.join(ASKS).join("subagents/agent-a1.jsonl");
    fs::write(&written, fs::read_to_string(&written).unwrap() + &run + "\n").unwrap();
    let (live, took) = sees("make");
    println!("a step reached the other computer after {took:?}");
    // In the list too.
    let doing = || other.sub_agents(&format!("session:{shared}")).unwrap().agents[0].doing.clone();
    assert!(until_true(40, &|| matches!(doing(), Some(Doing::Uses(_, what)) if what.contains("[secret removed"))));
    assert!(live.note.is_empty() && !format!("{live:?}").contains("zebrafish1"), "{live:?}");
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
    here.until(40, &|find| find(ASKS).is_some_and(|s| s.is_closed() && s.agents_working == 0));
    wait_for(other, their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 0));
    assert_eq!(agents(other, &format!("session:{shared}")), listed("@1/", SubAgentState::Unknown));
    assert!(app.sub_agents(asks).unwrap().complete, "everything was read once");
}

/// Both persons have to call the other device theirs.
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
    wait_for(other, their_changes, 40, &|find| {
        find(&theirs).is_some_and(|s| s.latest.line.starts_with("Added") && s.others.contains(&Agent::Codex))
    });
    let quote = other.hand_over(&there, 0).unwrap();
    let task = format!("Continue the work of @x \n\nNow taxes\n\n@x\n{quote}");
    let start = || other.go_on_with(&there, Agent::Codex, None, &task, &Choice::default());
    assert!(until_true(40, &|| other.branches(&there).unwrap().is_some()));
    assert_eq!(other.branches(&there), app.branches(&format!("session:{first}")));
    assert_eq!(start().unwrap(), format!("session:@1/{TASK}"));
    let ran_in = fs::read_to_string(root.join("codex-in")).unwrap();
    assert_eq!(fs::canonicalize(ran_in.trim()).unwrap(), fs::canonicalize(shop).unwrap());
    let got = fs::read_to_string(root.join("codex-task")).unwrap();
    assert!(got.starts_with("Continue the work of @x \n\nNow taxes\n"), "as if it was typed here: {got}");
    assert!(got.contains(&format!("\n> session: session:{first}\n")) && got.contains("\n> user: Add gift cards\n"));
    assert!(got.contains("\n> assistant: Added") && !got.contains("zebrafish1"), "{got}");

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
}

/// An agent here gives work to one there, and that one asks back. Each device has the whole exchange.
pub fn two_sessions_talk(here: &Here, ben: &Ben, other: &Arc<App>) {
    let Here { folders, app, .. } = here;
    let (mine, its) = (Store::open(&folders.graph()).unwrap(), Store::open(&ben.folders.graph()).unwrap());
    let work = "Push it, password=zebrafish1";
    let (number, _) =
        agentmind_messaging::tell(&mine, &folders.homes(), Some(OPEN), "shop", &ben.there, work, true).unwrap();
    let id = format!("tell:{number}");
    let has = |app: &App, session: &str, count: usize| {
        until_true(20, &|| app.exchanges(session).unwrap().iter().any(|one| one.id == id && one.said.len() == count))
    };
    assert!(has(other, &format!("session:{THEIRS}"), 1));
    agentmind_messaging::reply(&its, &ben.folders.homes(), Some(THEIRS), &id, "Which branch?").unwrap();
    assert!(has(app, &format!("session:{OPEN}"), 2));
    let one = app.all_exchanges().unwrap().remove(0);
    assert_eq!((one.began.session.clone(), one.other.session), (format!("session:{OPEN}"), ben.there.clone()));
    assert_eq!((one.began.computer, one.other.computer.as_deref(), one.open), (None, Some("ben"), true));
    assert!(one.said[1].words == "Which branch?" && !one.said[1].first, "{:?}", one.said);
    let waits = app.overview().unwrap().sessions.iter().find(|s| s.id == one.began.session).unwrap().waits.clone();
    assert_eq!(waits, Some(Waits::For(ben.there.clone())));
    let talk = app.talk(&one.key).unwrap().unwrap();
    assert!(talk.older.is_none() && talk.times.len() == 2 && talk.times[0].starts_with(&talk.today), "{talk:?}");
    app.end_exchange(&one.key).unwrap();
    assert!(app.talk(&one.key).unwrap().unwrap().one.closed);
    assert!(agentmind_messaging::reply(&mine, &folders.homes(), Some(OPEN), &id, "main").is_err());

    // Its person makes it the control room. The device with the other session hears that, looks at it, and forgets it.
    let ana = other.computers()[1].id.clone();
    let leads = || its.lead_of(&its.theirs(&ana, OPEN).unwrap(), &format!("session:{THEIRS}")).unwrap().is_some();
    let stop = || {
        let act = agentmind::store::Act::Mode("No such mode".into());
        let caller = agentmind_messaging::Caller::plain(Some(OPEN), "shop");
        agentmind_messaging::direct(&mine, &caller, &ben.there, &act, Duration::from_secs(30)).unwrap_err().to_string()
    };
    assert!(!leads() && stop() == agentmind_messaging::NO_ROLE);
    app.make_lead(&format!("session:{OPEN}"), true, false).unwrap();
    assert!(until_true(20, &leads));
    // It runs in a program of somebody else, so the person is asked first, and once.
    assert!(stop().contains("asks your person"));
    let approval = app.overview().unwrap().approvals.remove(0);
    assert_eq!(approval.session, OPEN);
    app.answer_approval(&approval, Answered::No).unwrap();
    assert!(stop().contains("not now"));
    assert!(stop().contains("asks your person"));
    app.answer_approval(&app.overview().unwrap().approvals[0], Answered::Yes).unwrap();
    assert!(app.overview().unwrap().approvals.is_empty());
    assert!(stop().contains("It cannot take this mode."), "{}", stop());
    // Now it begins sessions without a question, also on the other device.
    let task = || fs::read_to_string(here.root.join("codex-task")).unwrap();
    let begin = |wanted: &Wanted| {
        let caller =
            agentmind_messaging::Caller { waits: Duration::from_secs(20), ..Caller::plain(Some(OPEN), "shop") };
        agentmind_messaging::start_session(&mine, &caller, wanted).map_err(|e| e.to_string())
    };
    let codex = |task: &str| Wanted { task: task.into(), provider: Some("Codex".into()), ..Wanted::default() };
    let there = Wanted { device: Some("Ben".into()), project: Some("blog".into()), ..codex("Draw it there") };
    let said = begin(&there).unwrap();
    assert!(said.contains(&format!("session:@1/{TASK}")) && said.contains("This is tell:"), "{said}");
    assert!(task().contains("Draw it there") && task().contains("Task from \""), "{}", task());
    assert!(other.all_exchanges().unwrap().iter().any(|one| one.other.session.ends_with(TASK)));
    let refused = begin(&Wanted { mode: Some("No such mode".into()), ..codex("x") }).unwrap_err();
    assert!(refused.contains("no such mode"), "{refused}");

    app.end_lead(&format!("session:{OPEN}")).unwrap();
    assert!(until_true(20, &|| !leads()) && stop() == agentmind_messaging::NO_ROLE);
    // Without the role the person sees all of it first.
    let shop = here.shop.to_str().unwrap();
    let wanted = Wanted { folder: Some(shop.into()), mode: Some("Read only".into()), ..codex("Draw it here") };
    std::thread::scope(|scope| {
        let asks = scope.spawn(|| {
            let mine = Store::open(&folders.graph()).unwrap();
            let caller = Caller { waits: Duration::from_secs(40), ..Caller::plain(Some(OPEN), "shop") };
            agentmind_messaging::start_session(&mine, &caller, &wanted).unwrap()
        });
        assert!(until_true(20, &|| app
            .overview()
            .unwrap()
            .approvals
            .first()
            .is_some_and(|approval| approval.plan.is_some())));
        let approval = app.overview().unwrap().approvals.remove(0);
        let plan = approval.plan.clone().unwrap();
        assert_eq!(
            (plan.agent.as_str(), plan.mode.as_str(), plan.task.as_str()),
            ("codex", "Read only", "Draw it here")
        );
        assert!(!task().contains("Draw it here"), "nothing starts before the click");
        app.answer_approval(&approval, Answered::Yes).unwrap();
        assert!(asks.join().unwrap().contains(&format!("session:{TASK}")));
    });
    assert!(task().contains("Draw it here"));
    let began = app.suggestions(&here.open, &[]).unwrap().tasks.pop().unwrap().one;
    assert_eq!((began.title.as_str(), began.stage), ("Draw it here", Stage::Began(format!("session:{TASK}"))));
    a_suggested_task_starts_once(here, &mine, other);
    // What comes next needs an empty queue.
    for store in [&mine, &its] {
        store.conn.execute("UPDATE follow_up SET status = 'sent', back = 0", []).unwrap();
    }
}

/// On the device with the session that suggests it, wherever the person clicks.
fn a_suggested_task_starts_once(here: &Here, mine: &Store, other: &Arc<App>) {
    let Here { app, open, root, .. } = here;
    let there = format!("session:@1/{OPEN}");
    for (id, how) in [("task_a", "{}"), ("task_b", r#"{"model":"--yolo"}"#), ("task_c", "{}")] {
        let sql = "INSERT INTO suggested(owner, call, at, title, brief, how, task)
                   VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'Draw ' || ?2, 'All of it', ?3, ?2)";
        mine.conn.execute(sql, [open.as_str(), id, how]).unwrap();
    }
    let stage = |app: &App, session: &str, id: &str| {
        let all = app.suggestions(session, &[]).unwrap().tasks;
        all.into_iter().find(|one| one.one.id == id).map(|one| one.one.stage)
    };
    assert!(until_true(20, &|| stage(other, &there, "task_a") == Some(Stage::Open)));
    for (app, session) in [(app, open), (&**other, &there)] {
        let all = app.suggestions(session, &["task_a".into()]).unwrap().tasks;
        let one = all.iter().find(|one| one.one.id == "task_a").unwrap();
        assert!(app.messages(session, Place::Latest).unwrap().messages.iter().any(|message| message.key == one.key));
        let plan = one.one.plan.clone().unwrap();
        assert_eq!((plan.agent.as_str(), plan.mode.as_str()), ("codex", "Read only"), "its mode is not known");
        assert_eq!(fs::canonicalize(&plan.folder).unwrap(), fs::canonicalize(&here.shop).unwrap());
    }
    let link = "INSERT INTO app_session VALUES (?1, 'local_b', 'Fix', '', ?2)";
    mine.conn.execute(link, [open.as_str(), ASKS]).unwrap();
    assert_eq!(app.suggestions(open, &[]).unwrap().links["local_b"], format!("session:{ASKS}"));
    assert_eq!(other.suggestions(&there, &[]).unwrap().links["local_b"], format!("session:@1/{ASKS}"));
    let task = root.join("codex-task");
    other.start_suggestion(&there, "task_a").unwrap();
    let got = fs::read_to_string(&task).unwrap();
    assert!(got.contains("Draw task_a\n\nAll of it") && got.contains("Task from \""), "{got}");
    assert_eq!(stage(app, open, "task_a"), Some(Stage::Began(format!("session:{TASK}"))));
    assert_eq!(stage(other, &there, "task_a"), Some(Stage::Began(format!("session:@1/{TASK}"))));
    let told = "SELECT count(*) FROM follow_up WHERE session = ?1 AND text LIKE '%task_a%dismiss_task%'";
    assert_eq!(mine.conn.query_row(told, [OPEN], |r| r.get::<_, i64>(0)).unwrap(), 1);

    fs::remove_file(&task).unwrap();
    app.start_suggestion(open, "task_a").unwrap();
    assert!(app.start_suggestion(open, "task_b").is_err());
    assert!(matches!(stage(app, open, "task_b"), Some(Stage::Failed(_))));
    other.drop_suggestion(&there, "task_c").unwrap();
    app.start_suggestion(open, "task_c").unwrap();
    assert_eq!(stage(app, open, "task_c"), None);
    assert!(!task.exists(), "nothing more was started");
}

pub fn a_session_there_goes_on_in_agentmind(here: &Here, ben: &Ben) {
    let Here { root, app, .. } = here;
    let Ben { theirs, there, lock, .. } = ben;
    let is = |right: &dyn Fn(&agentmind_engine::graph::Session) -> bool| {
        here.until(40, &|find| find(theirs).is_some_and(|session| right(&session)))
    };
    is(&|session| session.moves && session.coming.is_none());
    app.continue_here(there, Some((None, "/tidy Go on", &Choice::default()))).unwrap();
    let id = ben.told_of_the_skill(THEIRS, "$tidy Go on");
    app.stay_there(there).unwrap();
    agentmind_messaging::remove(&Store::open(&ben.folders.graph()).unwrap(), THEIRS, id).unwrap();
    is(&|session| session.moves && session.coming.is_none());
    assert!(app.let_go(there, false).is_err(), "AgentMind does not run it there");
    app.continue_here(there, None).unwrap();
    is(&|session| session.comes() && !session.is_closed());
    app.send(there, "Here from now on", &Choice::default()).unwrap();
    let queue = || app.detail(there).unwrap().queue;
    assert!(until_true(20, &|| matches!(queue()[0].to, Some((_, Way::There)))));
    std::thread::sleep(Duration::from_secs(4)); // It is looked at every three seconds.
    assert!(!here.got().contains("Here from now on"), "the program that has it open gets nothing");
    lock.unlock().unwrap();
    is(&|session| session.ours && session.coming.is_none());
    is(&|session| session.queued == 0 && session.failed.is_none());
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), "Here from now on");
    is(&|session| session.is_closed()); // Its stand-in ends after one turn.
    lock.lock().unwrap();
}

pub fn it_is_removed(here: &Here, ben: &Ben, other: Arc<App>, their_changes: &Receiver<()>) {
    let Here { app, changes, .. } = here;
    let Ben { theirs, there, .. } = ben;
    let team = app.computers();
    let mine = format!("@1/{OPEN}");
    changes.try_iter().for_each(drop);
    app.remove(&team[1].id).unwrap();
    assert_eq!(app.computers().len(), 1);
    assert!(changes.recv_timeout(Duration::from_secs(20)).is_ok(), "the board is told to look again");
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
