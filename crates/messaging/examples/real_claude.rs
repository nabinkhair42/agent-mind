//! Does with the real Claude Code what a person does, through AgentMind's own code, and records what both sides say. It costs a
//! little credit of whoever is signed in, so nobody but a person starts it:
//! `cargo run -p agentmind-messaging --example real_claude -- <new folder> [start|stop|question|quit|offline]...`
//!
//! A copy of this program stands in for `claude`. It starts the real one with the smallest model, without the person's settings,
//! plugins and MCP servers, and names no session but its own. Claude Code keeps the test sessions where it keeps all.

#![expect(clippy::unwrap_used, reason = "a check ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did, Said};
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind_messaging::{
    Agent, Homes, LiveSession, SILENCE, deliver, end_ours, enqueue, events, facts, listen, live_sessions, permit,
    queued, start_in, stop,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use std::{env, fs};

/// Its name and what it does.
type Check = (&'static str, fn(&mut Lab));

const LONGEST: Duration = Duration::from_secs(90);
/// With `PATIENT` set it waits until Claude Code itself gives up.
fn patience() -> Duration {
    if env::var_os("PATIENT").is_some() { LONGEST * 8 } else { LONGEST }
}

const COUNT: &str = "Write the numbers from 1 to 600 as words, one in each line, and nothing else.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if env::current_exe().unwrap().file_stem().unwrap() == "claude" {
        exit(stands_in(&args));
    }
    // The add-on calls the program that started the session.
    if args.first().is_none_or(|first| first.starts_with("claude-") || first == "help") {
        return;
    }
    let mut lab = Lab::new(Path::new(&args[0]));
    let wanted = |name: &str| args.len() == 1 || args[1..].iter().any(|arg| arg == name);
    let all: [Check; 6] = [
        ("start", starts),
        ("stop", stops),
        ("question", asks),
        ("quit", quits),
        ("offline", offline),
        ("behind", behind),
    ];
    for (name, check) in all.into_iter().filter(|(name, _)| wanted(name)) {
        println!("== {name}");
        check(&mut lab);
    }
    end_ours();
}

/// Starts the real program, and writes down what goes in and out.
fn stands_in(args: &[String]) -> i32 {
    let root = PathBuf::from(env::var("REAL_ROOT").unwrap());
    let mut real = Command::new(env::var("REAL_CLAUDE").unwrap());
    // Without the made-up folder it finds the login of the person.
    real.args(args).env_remove("CLAUDE_CONFIG_DIR").env("PATH", env::var("REAL_PATH").unwrap());
    match args.first().map(String::as_str) {
        Some("agents") => {
            let said = real.output().unwrap();
            let rows: Vec<Value> = serde_json::from_slice(&said.stdout).unwrap_or_default();
            let ours = |row: &&Value| row["cwd"].as_str().is_some_and(|cwd| Path::new(cwd).starts_with(&root));
            println!("{}", json!(rows.iter().filter(ours).collect::<Vec<_>>()));
            return said.status.code().unwrap_or(1);
        }
        Some("-p") => {}
        _ => return real.status().unwrap().code().unwrap_or(1),
    }
    real.args(["--setting-sources", "project", "--strict-mcp-config", "--max-budget-usd", "1"]);
    if root.join("offline").exists() {
        real.env("HTTPS_PROXY", "http://127.0.0.1:9");
    }
    let mut child = real.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let began = Instant::now();
    let number = fs::read_dir(root.join("rows")).unwrap().count();
    let file = move |side: &str| fs::File::create(root.join("rows").join(format!("{number:02}-{side}.jsonl"))).unwrap();
    let note = move |to: &mut fs::File, line: &str| {
        writeln!(to, "{}\t{line}", began.elapsed().as_millis()).unwrap();
    };
    let (mut to, mut log) = (child.stdin.take().unwrap(), file("in"));
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            note(&mut log, &line);
            if writeln!(to, "{line}").and_then(|()| to.flush()).is_err() {
                return;
            }
        }
    });
    let mut log = file("out");
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        note(&mut log, &line);
        println!("{line}");
    }
    child.wait().unwrap().code().unwrap_or(1)
}

struct Lab {
    root: PathBuf,
    shop: PathBuf,
    homes: Homes,
    store: Store,
}

impl Lab {
    fn new(root: &Path) -> Self {
        fs::create_dir(root).expect("a new folder");
        let root = root.canonicalize().unwrap();
        let (bin, shop) = (root.join("bin"), root.join("shop"));
        for dir in [&bin, &shop, &root.join("rows"), &root.join("data")] {
            fs::create_dir(dir).unwrap();
        }
        fs::copy(env::current_exe().unwrap(), bin.join(format!("claude{}", env::consts::EXE_SUFFIX))).unwrap();
        let path = env::var_os("PATH").unwrap();
        let real = env::split_paths(&path).map(|dir| dir.join("claude")).find(|file| file.is_file()).expect("claude");
        // The folder is new and empty, so there is nothing to trust. Claude Code itself does not ask here.
        let known = json!({ "projects": { shop.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
        fs::write(root.join(".claude.json"), known.to_string()).unwrap();
        // SAFETY: no thread is running yet.
        #[expect(unsafe_code, reason = "no other way to say where the agents are")]
        unsafe {
            env::set_var("REAL_CLAUDE", real);
            env::set_var("REAL_PATH", &path);
            env::set_var("REAL_ROOT", &root);
            env::set_var("CLAUDE_CONFIG_DIR", &root);
            env::set_var("AGENTMIND_HOME", root.join("data"));
            env::set_var("PATH", env::join_paths([bin, "/usr/bin".into(), "/bin".into()]).unwrap());
        }
        let folder = |name: &str| root.join(name);
        let homes = Homes {
            data: folder("data"),
            codex: folder("codex"),
            opencode: folder("opencode"),
            vscode: folder("vscode"),
        };
        let store = Store::open(&homes.data.join("graph.db")).unwrap();
        Self { root, shop, homes, store }
    }

    /// Reads the transcript of one of our own sessions.
    fn look(&mut self, id: &str) -> String {
        let projects = env::home_dir().unwrap().join(".claude/projects");
        let name = self.shop.to_str().unwrap().replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let file = projects.join(name).join(format!("{id}.jsonl"));
        if !file.exists() {
            return String::new();
        }
        Ingester::new().file(&mut self.store, Agent::Claude, &file).unwrap();
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND n.label = 'assistant' ORDER BY e.at DESC LIMIT 1";
        self.store.conn.query_row(sql, [id], |r| r.get(0)).unwrap_or_default()
    }

    fn begins(&mut self, text: &str) -> String {
        let choice = Choice { model: Some("haiku".into()), effort: None, mode: Some("default".into()) };
        let id = start_in(&self.store, &self.homes, Agent::Claude, &self.shop, None, text, &choice).unwrap();
        println!("   session {}", &id[..8]);
        id
    }

    fn live(&self, id: &str) -> Option<LiveSession> {
        let all = live_sessions(&self.store, &self.homes, Agent::Claude).unwrap();
        all.into_iter().find(|live| live.session == id)
    }

    /// Waits until the session is as `wanted` says, and prints how long that took.
    fn until(&self, id: &str, what: &str, wanted: impl Fn(Option<&LiveSession>) -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < patience() {
            if wanted(self.live(id).as_ref()) {
                println!("   ok    {what} ({:.1} s)", began.elapsed().as_secs_f32());
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("   FAILS {what}: it stays {:?}", self.live(id));
        false
    }

    fn rests(&self, id: &str) {
        self.until(id, "the turn is over", |live| live.is_none_or(|live| live.busy == Some(false)));
    }

    fn sends(&mut self, id: &str, text: &str) {
        self.look(id);
        enqueue(&self.store, id, text).unwrap();
        let took = deliver(&self.store, &self.homes, Agent::Claude).unwrap();
        self.says(took == 1, &format!("Claude took it: {}", self.last(id)));
    }

    fn last(&self, id: &str) -> String {
        queued(&self.store, id).unwrap().pop().map(|last| last.status).unwrap_or_default()
    }

    fn says(&self, ok: bool, what: &str) {
        println!("   {} {what}", if ok { "ok   " } else { "FAILS" });
    }

    fn answered(&mut self, id: &str, word: &str) {
        let said = self.look(id);
        self.says(said.to_lowercase().contains(word), &format!("the answer has “{word}”: {:.60?}", said));
    }

    fn hears(&self, id: &str, enough: impl Fn(&Did) -> bool) -> Vec<Did> {
        let (mut all, began) = (Vec::new(), Instant::now());
        let mut tell = |did: Option<(Did, i64)>| {
            let over = did.as_ref().is_some_and(|(did, _)| enough(did));
            all.extend(did.map(|(did, _)| did));
            !over && began.elapsed() < LONGEST
        };
        listen(&self.homes, Agent::Claude, id, &mut tell).unwrap();
        all
    }

    /// Stops the turn that runs, and prints how long that took.
    fn stops(&self, id: &str) {
        let heard = self.hears(id, |did| matches!(did, Did::Turn(_)));
        let turn = heard.into_iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None });
        let began = Instant::now();
        let done = stop(&self.store, &self.homes, id, &turn.unwrap_or_default());
        self.says(done.is_ok(), &format!("it stopped ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done.err()));
        self.until(id, "it does nothing any more", |live| live.is_none_or(|live| live.busy == Some(false)));
    }

    /// What the log of AgentMind has about a session.
    fn log(&self, id: &str) {
        let all = events(&self.store, Some(id), 0).unwrap();
        let lines: Vec<_> = all.iter().rev().map(|event| format!("{:?}", event.what)).collect();
        println!("   log   {}", lines.join(", "));
    }
}

fn starts(lab: &mut Lab) {
    let id = lab.begins("Reply with the one word: ready");
    lab.rests(&id);
    lab.answered(&id, "ready");
    lab.sends(&id, "Reply with the one word: second");
    lab.rests(&id);
    lab.answered(&id, "second");
    lab.says(lab.last(&id) == "sent", "the follow-up counts as sent");
    lab.log(&id);
}

fn stops(lab: &mut Lab) {
    let id = lab.begins(COUNT);
    std::thread::sleep(Duration::from_secs(4));
    lab.stops(&id);
    // A stop in the middle of a command, after a yes.
    let id = lab.begins("Run exactly this with the Bash tool, and nothing else: touch made.txt && sleep 50");
    if let Some(asked) = wants(lab, &id) {
        permit(&lab.store, &lab.homes, &id, &asked, &Answer::Allow).unwrap();
        std::thread::sleep(Duration::from_secs(4));
    }
    lab.stops(&id);
    lab.sends(&id, "Reply with the one word: after");
    lab.rests(&id);
    lab.answered(&id, "after");
    lab.log(&id);
}

fn wants(lab: &Lab, id: &str) -> Option<String> {
    let heard = lab.hears(id, |did| matches!(did, Did::Wants(_) | Did::Over));
    let asked = heard.into_iter().find_map(|did| if let Did::Wants(asked) = did { Some(asked) } else { None });
    lab.says(asked.is_some(), &format!("it asks: {:?}", asked.as_ref().map(|asked| (&asked.kind, asked.asks.len()))));
    asked.map(|asked| asked.id)
}

fn asks(lab: &mut Lab) {
    let id = lab.begins(
        "Ask me with the AskUserQuestion tool which color I want, with the options Red and Blue. Then reply with only the color.",
    );
    if let Some(asked) = wants(lab, &id) {
        let blue = Answer::Says(vec![Said { picks: vec![1], words: String::new() }]);
        let done = permit(&lab.store, &lab.homes, &id, &asked, &blue);
        lab.says(done.is_ok(), &format!("it took the answer {:?}", done.err()));
    }
    lab.rests(&id);
    lab.answered(&id, "blue");
    lab.log(&id);
}

/// A command goes on after the answer, and Claude begins another turn when it ends.
fn behind(lab: &mut Lab) {
    let id = lab.begins(
        "Run the command `sleep 12` with your Bash tool, with run_in_background set to true and the description Sleep a while. Do not wait for it: reply with the one word started.",
    );
    lab.rests(&id);
    let goes_on = || facts::own_facts().into_iter().find(|fact| fact.live.session == id).map(|fact| fact.behind);
    lab.says(goes_on().is_some_and(|all| all.len() == 1), &format!("a command goes on: {:?}", goes_on()));
    let began = Instant::now();
    while goes_on().is_some_and(|all| !all.is_empty()) && began.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(200));
    }
    lab.says(goes_on().is_some_and(|all| all.is_empty()), "nothing goes on after it ended");
    lab.log(&id);
}

fn quits(lab: &mut Lab) {
    let id = lab.begins(COUNT);
    std::thread::sleep(Duration::from_secs(4));
    end_ours();
    lab.look(&id);
    lab.says(lab.live(&id).is_none(), "after quitting nothing runs");
    // What the engine does after its next start.
    let mut went = false;
    for _ in 0..60 {
        went |= deliver(&lab.store, &lab.homes, Agent::Claude).unwrap() > 0;
        if went {
            break;
        }
        lab.look(&id);
        std::thread::sleep(Duration::from_millis(500));
    }
    lab.says(went, "the turn goes on by itself");
    if went {
        std::thread::sleep(Duration::from_secs(3));
        lab.stops(&id);
    }
    lab.log(&id);
}

fn offline(lab: &mut Lab) {
    let id = lab.begins("Reply with the one word: ready");
    lab.rests(&id);
    end_ours();
    fs::write(lab.root.join("offline"), "").unwrap();
    if env::var_os("PATIENT").is_none() {
        SILENCE.store(30, Ordering::Relaxed); // Ten minutes are too long for a check.
    }
    lab.sends(&id, "Reply with the one word: online");
    lab.until(&id, "without a network it does not work for ever", |live| {
        live.is_none_or(|live| live.busy == Some(false))
    });
    println!("   says  {}", lab.last(&id));
    fs::remove_file(lab.root.join("offline")).unwrap();
    lab.log(&id);
}
