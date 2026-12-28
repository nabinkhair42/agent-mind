//! Does with a real Claude Code that is open in a terminal what a person does from AgentMind, through the add-on:
//! `cargo run -p agentmind-messaging --example real_terminal -- <new folder> [send|stop|command|answer|there|close|own|limit|limit-closed]...`
//!
//! It costs nothing and needs no login: the home folder is made up, and this program plays Anthropic's server on this computer.
//! It also plays `agentmind` for the add-on. `script` gives the terminal, so it runs on macOS and Linux only.

#![expect(clippy::unwrap_used, reason = "a check ends where something fails")]

mod server;

use agentmind::background::{State, Task, Tasks};
use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did, Permission, Said};
use agentmind::store::Store;
use agentmind_messaging::{
    self as messaging, Agent, Homes, LiveSession, What, deliver, enqueue, events, listen, live_sessions, permit,
    queued, send_now, stop,
};
use serde_json::json;
use server::COMMAND;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio, exit};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use std::{env, fs};

const LONGEST: Duration = Duration::from_secs(40);

/// Its name and what it does.
type Check = (&'static str, fn(&mut Lab));
const ALL: [Check; 9] = [
    ("send", sends),
    ("stop", stops),
    ("command", stops_a_command),
    ("answer", answers),
    ("there", answers_there),
    ("close", closes),
    ("own", ends_our_own),
    ("limit", |lab| runs_out(lab, true)),
    ("limit-closed", |lab| runs_out(lab, false)),
];

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Only the first run has no folder in the environment. It hands the folder on that way and not in the arguments again, so
    // a folder of any name cannot be taken for one of the add-on's own words.
    let Some(root) = env::var_os("REAL_ROOT") else {
        exit(alone(Path::new(args.first().expect("a new folder")), &args))
    };
    let claude = PathBuf::from(env::var_os("CLAUDE_CONFIG_DIR").expect("a made-up folder for Claude Code"));
    assert!(
        claude.starts_with(&root),
        "REAL_ROOT was set by hand: run it without, so nothing of the person's is touched"
    );
    let first = args.first().map(String::as_str).unwrap_or_default();
    if first.starts_with("claude-") || first == "help" {
        return plays_agentmind(&args);
    }
    for (name, check) in ALL.into_iter().filter(|(name, _)| args.is_empty() || args.iter().any(|arg| arg == name)) {
        println!("== {name}");
        check(&mut Lab::open(name));
    }
}

/// Starts itself again with nothing of the person's: no login, no settings and no other server.
fn alone(root: &Path, args: &[String]) -> i32 {
    fs::create_dir(root).expect("a new folder");
    let root = root.canonicalize().unwrap();
    for dir in ["home", "tmp", "claude", "data/claude", "shop", "mod/hooks", "mod/.claude-plugin"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    for file in ["hooks/hooks.json", "hooks/register.js", ".claude-plugin/plugin.json"] {
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("claude-mod").join(file), root.join("mod").join(file))
            .unwrap();
    }
    let shop = root.join("shop");
    let known = json!({
        "hasCompletedOnboarding": true, "customApiKeyResponses": { "approved": ["made-up"], "rejected": [] },
        "projects": { shop.to_str().unwrap(): { "hasTrustDialogAccepted": true } }
    });
    fs::write(root.join("claude/.claude.json"), known.to_string()).unwrap();
    let mut me = Command::new(env::current_exe().unwrap());
    me.args(&args[1..]).env_clear().env("PATH", env::var_os("PATH").unwrap()).env("REAL_ROOT", &root);
    let folders =
        "HOME=home USERPROFILE=home TMPDIR=tmp CLAUDE_CODE_TMPDIR=tmp CLAUDE_CONFIG_DIR=claude AGENTMIND_HOME=data";
    me.envs(folders.split(' ').filter_map(|one| one.split_once('=')).map(|(name, folder)| (name, root.join(folder))));
    let rest = "TERM=xterm-256color CLAUDE_CODE_OAUTH_TOKEN=made-up HTTPS_PROXY=http://127.0.0.1:9 NO_PROXY=127.0.0.1 \
                CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1";
    me.envs(rest.split_whitespace().filter_map(|one| one.split_once('=')));
    me.env("ANTHROPIC_BASE_URL", server::start());
    me.status().unwrap().code().unwrap_or(1)
}

/// What the add-on calls, as in the command line.
fn plays_agentmind(args: &[String]) {
    let data = PathBuf::from(env::var_os("AGENTMIND_HOME").unwrap());
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
    let store = || Store::open(&data.join("graph.db")).unwrap();
    match arg(0) {
        "claude-follow" => messaging::claude_follow(&data, arg(1), std::io::stdout().lock()).unwrap(),
        "claude-answer" => messaging::wait_for_answer(&data, arg(1), arg(2), arg(3).is_empty()).unwrap(),
        "claude-next" => {
            print!("{}", messaging::claude_next(&store(), arg(1), arg(2) == "busy").unwrap().unwrap_or_default())
        }
        "claude-done" => {
            let waits = messaging::claude_done(&store(), arg(1).parse().unwrap(), arg(2), arg(3)).unwrap();
            print!("{}", if waits { "wait" } else { "" })
        }
        "claude-ended" => messaging::claude_ended(&store(), arg(1), arg(2)).unwrap(),
        _ => {}
    }
}

/// One session in a terminal of its own, and AgentMind beside it.
struct Lab {
    terminal: Child,
    homes: Homes,
    store: Store,
    id: String,
    /// What a page hears of it.
    hears: Receiver<Did>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let all = events(&self.store, Some(&self.id), 0).unwrap_or_default();
        let all: Vec<_> = all.iter().rev().map(|event| format!("{:?}", event.what)).collect();
        println!("   log   {}", all.join(", "));
        let pid = fs::read_to_string(self.homes.data.with_file_name("pid")).unwrap_or_default();
        let _ = Command::new("kill").arg(pid.trim()).status();
        let _ = self.terminal.wait();
    }
}

impl Lab {
    fn open(name: &str) -> Self {
        let root = PathBuf::from(env::var_os("REAL_ROOT").unwrap());
        let me = env::current_exe().unwrap();
        let settings = json!({ "pluginConfigs": { "agentmind@inline": { "options": { "program": me } } } }).to_string();
        // Its number, because it goes on for a while without its terminal when a command runs in the background.
        let line = format!(
            "stty rows 40 cols 120; echo $$ > '{0}/pid'; exec claude --plugin-dir '{0}/mod' --permission-mode default --settings '{settings}'",
            root.display()
        );
        let mut terminal = Command::new("script");
        if cfg!(target_os = "macos") {
            terminal.args(["-q", "/dev/null", "sh", "-c", &line]);
        } else {
            terminal.args(["-qec", &line, "/dev/null"]);
        }
        let screen = fs::File::create(root.join(format!("{name}.screen"))).unwrap();
        terminal.current_dir(root.join("shop")).stdin(Stdio::piped()).stdout(screen).stderr(Stdio::null());
        let homes = Homes { data: root.join("data"), ..Homes::default() };
        let store = Store::open(&homes.data.join("graph.db")).unwrap();
        let (tell, hears) = channel();
        let mut lab = Self { terminal: terminal.spawn().unwrap(), homes, store, id: String::new(), hears };
        let began = Instant::now();
        while lab.id.is_empty() {
            assert!(began.elapsed() < LONGEST, "Claude Code did not open, see {name}.screen");
            std::thread::sleep(Duration::from_millis(200));
            let all = live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
            lab.id = all.into_iter().find(|live| live.can_send).map(|live| live.session).unwrap_or_default();
        }
        println!("   it is open, and the add-on is there ({:.1} s)", began.elapsed().as_secs_f32());
        let (homes, id) = (lab.homes.clone(), lab.id.clone());
        std::thread::spawn(move || {
            let mut there = true;
            while there {
                let _ = listen(&homes, Agent::Claude, &id, &mut |did| {
                    there = did.is_none_or(|(did, _)| tell.send(did).is_ok());
                    there
                });
            }
        });
        lab
    }

    /// Reads the transcript, as the engine does all the time.
    fn look(&mut self) {
        let projects = PathBuf::from(env::var_os("CLAUDE_CONFIG_DIR").unwrap()).join("projects");
        for folder in fs::read_dir(projects).into_iter().flatten().flatten() {
            let file = folder.path().join(format!("{}.jsonl", self.id));
            if !file.is_file() {
                continue;
            }
            Ingester::new().file(&mut self.store, Agent::Claude, &file).unwrap();
        }
    }

    fn sends(&mut self, text: &str) -> i64 {
        self.look();
        enqueue(&self.store, &self.id, text).unwrap()
    }

    fn live(&self) -> Option<LiveSession> {
        live_sessions(&self.store, &self.homes, Agent::Claude).unwrap().into_iter().find(|live| live.session == self.id)
    }

    fn status(&self) -> String {
        queued(&self.store, &self.id).unwrap().pop().map(|last| last.status).unwrap_or_default()
    }

    fn says(&self, ok: bool, what: &str) {
        println!("   {} {what}", if ok { "ok   " } else { "FAILS" });
    }

    /// Waits until something is so, and says how long that took.
    fn until(&mut self, what: &str, so: impl Fn(&mut Self) -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < LONGEST {
            self.look();
            let _ = deliver(&self.store, &self.homes, Agent::Claude);
            if so(self) {
                self.says(true, &format!("{what} ({:.1} s)", began.elapsed().as_secs_f32()));
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.says(false, &format!("{what}: {:?}, {}", self.live(), self.status()));
        false
    }

    fn busy(&mut self, busy: bool) -> bool {
        let what = if busy { "the list says that it works" } else { "the list says that it is free" };
        self.until(what, |lab| lab.live().and_then(|live| live.busy) == Some(busy))
    }

    /// Waits until the page hears it.
    fn hears<T>(&mut self, what: &str, wanted: impl Fn(&Did) -> Option<T>) -> Option<T> {
        let began = Instant::now();
        while let Ok(did) = self.hears.recv_timeout(LONGEST.saturating_sub(began.elapsed())) {
            let found = wanted(&did);
            if found.is_some() {
                self.says(true, &format!("the page hears {what} ({:.1} s)", began.elapsed().as_secs_f32()));
                return found;
            }
        }
        self.says(false, &format!("the page never hears {what}"));
        None
    }

    /// Sends something, and gives the name of the turn that it begins.
    fn begins(&mut self, text: &str) -> String {
        while self.hears.try_recv().is_ok() {}
        self.sends(text);
        self.hears("the name of the turn", |did| if let Did::Turn(turn) = did { Some(turn.clone()) } else { None })
            .expect("a turn")
    }

    fn asked(&mut self) -> Permission {
        self.hears("the question", |did| if let Did::Wants(asked) = did { Some(asked.clone()) } else { None })
            .expect("a question")
    }

    fn stops(&mut self, turn: &str) {
        self.look();
        let began = Instant::now();
        let done = stop(&self.store, &self.homes, &self.id, turn);
        self.says(done.is_ok(), &format!("it stopped ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done.err()));
    }

    fn answers(&mut self, asked: &str, answer: &Answer) {
        self.look();
        let began = Instant::now();
        let done = permit(&self.store, &self.homes, &self.id, asked, answer);
        self.says(done.is_ok(), &format!("it took that ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done.err()));
    }
}

fn sends(lab: &mut Lab) {
    lab.sends("made up one");
    lab.until("a follow-up while it rests is sent", |lab| lab.status() == "sent");
    lab.busy(false);
    lab.begins("SLOW made up");
    lab.sends("made up two");
    std::thread::sleep(Duration::from_secs(3));
    lab.says(lab.status() == "waiting", "one while it works waits");
    lab.until("and goes when it is free", |lab| lab.status() == "sent");
    lab.busy(false);
    lab.begins("ASKS made up");
    let asked = lab.asked();
    let id = lab.sends("made up now");
    send_now(&lab.store, &lab.id, id).unwrap();
    lab.answers(&asked.id, &Answer::Allow);
    lab.until("one that is sent now arrives", |lab| lab.status() == "sent");
}

fn stops(lab: &mut Lab) {
    let turn = lab.begins("SLOW made up");
    std::thread::sleep(Duration::from_secs(1));
    lab.stops(&turn);
    lab.busy(false);
    lab.begins("SLOW after the stop");
    lab.stops(&turn);
    lab.busy(true);
    lab.says(true, "a stop with an old name leaves the next turn alone");
}

fn stops_a_command(lab: &mut Lab) {
    let turn = lab.begins("COMMAND made up");
    let asked = lab.asked();
    lab.answers(&asked.id, &Answer::Allow);
    std::thread::sleep(Duration::from_secs(3));
    lab.stops(&turn);
    lab.busy(false);
    let all = Command::new("ps").args(["-axo", "command"]).output().unwrap().stdout;
    lab.says(!String::from_utf8_lossy(&all).lines().any(|line| line == COMMAND), "the command has ended too");
    let turn = lab.begins("ASKS made up");
    lab.asked();
    lab.stops(&turn);
    lab.busy(false);
    lab.begins("BEHIND made up");
    lab.busy(false);
    let heard = messaging::facts::facts(&lab.store, &lab.homes, Agent::Claude).facts;
    let behind: Vec<_> = heard.into_iter().flat_map(|fact| fact.behind).collect();
    lab.says(behind.len() == 1, &format!("a command goes on in the background: {behind:?}"));
    ends_one(lab);
}

/// The latest command in the background, as the transcript tells it.
fn latest(lab: &Lab) -> Option<Task> {
    let (path, _) = agentmind::steps::transcript(&lab.store.conn, &format!("session:{}", lab.id)).unwrap();
    Tasks::default().read(Agent::Claude, Path::new(&path?), Some(0)).unwrap().into_iter().next()
}

/// The same for a session that AgentMind itself runs.
fn ends_our_own(lab: &mut Lab) {
    lab.begins("made up");
    lab.busy(false);
    lab.look();
    lab.terminal.kill().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    lab.sends("BEHIND made up");
    lab.until("a command goes on in the background", |lab| latest(lab).is_some());
    ends_one(lab);
    messaging::end_ours();
}

fn ends_one(lab: &mut Lab) {
    let task = latest(lab).expect("a command in the background");
    lab.says(task.state == State::Runs, &format!("the transcript has it too: {}", task.name));
    let done = messaging::end_task(&lab.homes.data, &lab.id, &task.id);
    lab.says(done.is_ok(), &format!("it is ended {:?}", done.err()));
    let all = Command::new("ps").args(["-axo", "command"]).output().unwrap().stdout;
    lab.says(!String::from_utf8_lossy(&all).lines().any(|line| line == COMMAND), "and does not run any more");
    // Claude Code writes down only what it ended for a program of ours.
    lab.until("and AgentMind knows that later too", |lab| {
        let ours = messaging::tasks_ended(&lab.homes.data, &lab.id).contains(&task.id);
        ours || latest(lab).is_some_and(|task| task.state == State::Stopped)
    });
}

fn answers(lab: &mut Lab) {
    let made = lab.homes.data.with_file_name("shop/one");
    let _ = fs::remove_file(&made); // From another check.
    for answer in [Answer::Deny, Answer::Allow] {
        lab.begins("ASKS made up");
        let asked = lab.asked();
        lab.answers(&asked.id, &answer);
        lab.busy(false);
        lab.says(made.exists() == (answer == Answer::Allow), &format!("Claude did what the answer says: {answer:?}"));
    }
    lab.begins("COLOR made up");
    let asked = lab.asked();
    lab.answers(&asked.id, &Answer::Says(vec![Said { picks: vec![1], words: String::new() }]));
    lab.busy(false);
}

fn answers_there(lab: &mut Lab) {
    lab.begins("ASKS made up");
    let asked = lab.asked();
    lab.until("the list says that it asks", |lab| lab.live().is_some_and(|live| live.needs_you.is_some()));
    // The first answer there is a yes.
    lab.terminal.stdin.as_mut().unwrap().write_all(b"\r").unwrap();
    lab.hears("that it was answered there", |did| (*did == Did::Ends(asked.id.clone())).then_some(()));
    let late = permit(&lab.store, &lab.homes, &lab.id, &asked.id, &Answer::Deny);
    lab.says(late.is_err(), &format!("an answer after that is refused: {late:?}"));
    lab.busy(false);
}

/// The limit is used up, and the session goes on by itself once it is over, open in its terminal or not.
fn runs_out(lab: &mut Lab, open: bool) {
    // Until the session answers again. The time is None when Claude Code did not say it.
    let out = |lab: &Lab| {
        let sql = "SELECT until FROM turn WHERE session = ?1 AND why = 'credit'";
        lab.store.conn.query_row(sql, [&lab.id], |row| row.get::<_, Option<i64>>(0)).ok()
    };
    lab.sends("LIMIT made up");
    lab.until("AgentMind reads that the credit is used up", |lab| out(lab).is_some());
    lab.says(out(lab).flatten().is_some(), "and when there is some again");
    if !open {
        lab.terminal.kill().unwrap();
        std::thread::sleep(Duration::from_secs(2));
        lab.says(lab.live().is_none(), "it is no longer open");
    }
    let began = Instant::now();
    // The reset comes after ten seconds, and AgentMind waits for a minute more.
    while out(lab).is_some() && began.elapsed() < Duration::from_secs(100) {
        let works = lab.live().is_some_and(|live| live.busy == Some(true));
        messaging::go_on_after_reset(&lab.store, 0, |_| works).unwrap();
        let _ = deliver(&lab.store, &lab.homes, Agent::Claude);
        std::thread::sleep(Duration::from_millis(200));
        lab.look();
    }
    let took = began.elapsed().as_secs();
    // Claude Code does it in a terminal, and AgentMind where that was closed. Never both.
    let by_us = events(&lab.store, Some(&lab.id), 0).unwrap().iter().any(|event| event.what == What::Reset);
    lab.says(by_us != open && out(lab).is_none(), &format!("it went on by itself and answered ({took} s)"));
    messaging::end_ours();
}

fn closes(lab: &mut Lab) {
    let turn = lab.begins("SLOW made up");
    lab.sends("made up, for later");
    lab.look();
    lab.terminal.kill().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    lab.says(lab.live().is_none(), "it is no longer open");
    lab.stops(&turn);
    lab.until("what waited goes on without the terminal", |lab| lab.status() == "sent");
    messaging::end_ours();
}
