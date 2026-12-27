//! Does with the real Codex what a person does, through AgentMind's own code, and records what both sides say. It costs a
//! little credit of whoever is signed in, so nobody but a person starts it:
//! `cargo run -p agentmind-messaging --example real_codex -- <new folder> [start|stop|permission|quit|offline]...`
//!
//! A copy of this program stands in for `codex`. It starts the real one with the smallest model and without MCP servers,
//! plugins and the person's notifications. Only that one knows where the person's Codex keeps its sessions, and the test
//! sessions stay there. Of all files there this program looks at the names, and it opens only those of its own sessions.

#![expect(clippy::unwrap_used, reason = "a check ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did};
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind_messaging::{
    Agent, Homes, LiveSession, deliver, end_ours, enqueue, events, listen, live_sessions, permit, queued, start_in,
    stop,
};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::time::{Duration, Instant};
use std::{env, fs};

/// Its name and what it does.
type Check = (&'static str, fn(&mut Lab));

const LONGEST: Duration = Duration::from_secs(90);
const COUNT: &str = "Write the numbers from 1 to 600 as words, one in each line, and nothing else.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if env::current_exe().unwrap().file_stem().unwrap() == "codex" {
        exit(stands_in(&args));
    }
    let mut lab = Lab::new(Path::new(args.first().expect("a new folder")));
    let wanted = |name: &str| args.len() == 1 || args[1..].iter().any(|arg| arg == name);
    let all: [Check; 5] =
        [("start", starts), ("stop", stops), ("permission", asks), ("quit", quits), ("offline", offline)];
    for (name, check) in all.into_iter().filter(|(name, _)| wanted(name)) {
        println!("== {name}");
        check(&mut lab);
    }
    end_ours();
}

/// Starts the real program, and writes down what goes in and out.
fn stands_in(args: &[String]) -> i32 {
    let root = PathBuf::from(env::var("REAL_ROOT").unwrap());
    let mut real = Command::new(env::var("REAL_CODEX").unwrap());
    real.args(args).env("CODEX_HOME", env::var("REAL_HOME").unwrap()).env("PATH", env::var("REAL_PATH").unwrap());
    match args.first().map(String::as_str) {
        Some("app-server") => {}
        Some("login" | "--version") => return real.status().unwrap().code().unwrap_or(1),
        // Nothing here may reach a session of the person.
        _ => return 1,
    }
    real.args(["-c", "mcp_servers={}", "-c", "features.plugins=false", "-c", "notify=[]"]);
    if root.join("offline").exists() {
        for name in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY"] {
            real.env(name, "http://127.0.0.1:9");
        }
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

/// The transcript whose name holds this id.
fn find(folder: &Path, id: &str) -> Option<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() { find(&path, id) } else { path.to_str()?.ends_with(&format!("{id}.jsonl")).then_some(path) }
    })
}

struct Lab {
    root: PathBuf,
    shop: PathBuf,
    /// Where the person's Codex keeps its sessions.
    real: PathBuf,
    homes: Homes,
    store: Store,
}

impl Lab {
    fn new(root: &Path) -> Self {
        fs::create_dir(root).expect("a new folder");
        let root = root.canonicalize().unwrap();
        let (bin, shop) = (root.join("bin"), root.join("shop"));
        for dir in [&bin, &shop, &root.join("rows"), &root.join("data"), &root.join("codex/sessions/2026/01/01")] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::copy(env::current_exe().unwrap(), bin.join(format!("codex{}", env::consts::EXE_SUFFIX))).unwrap();
        let path = env::var_os("PATH").unwrap();
        let program = env::split_paths(&path).map(|dir| dir.join("codex")).find(|file| file.is_file()).expect("codex");
        let real = env::var_os("CODEX_HOME").map_or_else(|| env::home_dir().unwrap().join(".codex"), PathBuf::from);
        // SAFETY: no thread is running yet.
        #[expect(unsafe_code, reason = "no other way to say where the agents are")]
        unsafe {
            env::set_var("REAL_CODEX", program);
            env::set_var("REAL_HOME", &real);
            env::set_var("REAL_PATH", &path);
            env::set_var("REAL_ROOT", &root);
            env::set_var("CODEX_HOME", root.join("codex"));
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
        Self { root, shop, real, homes, store }
    }

    /// Reads the transcript of one of our own sessions, which gets a second name in the made-up folder.
    fn look(&mut self, id: &str) -> String {
        let here = self.homes.codex.join("sessions/2026/01/01").join(format!("rollout-2026-01-01T00-00-00-{id}.jsonl"));
        if !here.exists() {
            let Some(there) = find(&self.real.join("sessions"), id) else { return String::new() };
            fs::hard_link(there, &here).unwrap();
        }
        Ingester::new().file(&mut self.store, Agent::Codex, &here).unwrap();
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND n.label = 'assistant' ORDER BY e.at DESC LIMIT 1";
        self.store.conn.query_row(sql, [id], |r| r.get(0)).unwrap_or_default()
    }

    fn begins(&mut self, text: &str) -> String {
        let choice = Choice { mode: Some("read-only".into()), ..Choice::new(Some("gpt-5.6-luna"), Some("low")) };
        let id = start_in(&self.store, &self.homes, Agent::Codex, &self.shop, None, text, &choice).unwrap();
        println!("   session {id}");
        id
    }

    fn live(&self, id: &str) -> Option<LiveSession> {
        let all = live_sessions(&self.store, &self.homes, Agent::Codex).unwrap();
        all.into_iter().find(|live| live.session == id)
    }

    /// Waits until the session is as `wanted` says, and prints how long that took.
    fn until(&self, id: &str, what: &str, wanted: impl Fn(Option<&LiveSession>) -> bool) {
        let began = Instant::now();
        while began.elapsed() < LONGEST {
            if wanted(self.live(id).as_ref()) {
                return println!("   ok    {what} ({:.1} s)", began.elapsed().as_secs_f32());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("   FAILS {what}: it stays {:?}", self.live(id));
    }

    fn rests(&self, id: &str) {
        self.until(id, "the turn is over", |live| live.is_none_or(|live| live.busy == Some(false)));
    }

    fn sends(&mut self, id: &str, text: &str) {
        self.look(id);
        enqueue(&self.store, id, text).unwrap();
        let took = deliver(&self.store, &self.homes, Agent::Codex).unwrap();
        self.says(took == 1, &format!("Codex took it: {}", self.last(id)));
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
        listen(&self.homes, Agent::Codex, id, &mut tell).unwrap();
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
    // With a new program, which keeps the model and the rights.
    end_ours();
    lab.sends(&id, "Reply with the one word: third");
    lab.rests(&id);
    lab.answered(&id, "third");
    lab.log(&id);
}

fn stops(lab: &mut Lab) {
    let id = lab.begins(COUNT);
    std::thread::sleep(Duration::from_secs(4));
    lab.stops(&id);
    // A stop in the middle of a command.
    lab.sends(&id, "Run exactly this command and nothing else: sleep 50");
    let ran = |did: &Did| matches!(did, Did::Uses { .. } | Did::Wants(_) | Did::Over);
    let heard = lab.hears(&id, ran);
    if let Some(Did::Wants(asked)) = heard.last() {
        permit(&lab.store, &lab.homes, &id, &asked.id, &Answer::Allow).unwrap();
    }
    std::thread::sleep(Duration::from_secs(2));
    lab.stops(&id);
    lab.sends(&id, "Reply with the one word: after");
    lab.rests(&id);
    lab.answered(&id, "after");
    lab.log(&id);
}

fn asks(lab: &mut Lab) {
    let mut id = String::new();
    for (answer, file, there) in [(Answer::Allow, "yes.txt", true), (Answer::Deny, "no.txt", false)] {
        let text = format!("Create the file {file} with the text hello. Ask for the permission that you need.");
        id = lab.begins(&text);
        let heard = lab.hears(&id, |did| matches!(did, Did::Wants(_) | Did::Over));
        let Some(Did::Wants(asked)) = heard.last() else {
            lab.says(false, "it asks");
            continue;
        };
        lab.says(asked.open, "it asks, and that can be answered here");
        let done = permit(&lab.store, &lab.homes, &id, &asked.id, &answer);
        lab.says(done.is_ok(), &format!("it took the answer {:?}", done.err()));
        // After a no it can ask for another way, and that is not what this looks at.
        if there {
            lab.rests(&id);
        } else {
            std::thread::sleep(Duration::from_secs(5));
            end_ours();
        }
        lab.says(lab.shop.join(file).exists() == there, &format!("the file is there: {there}"));
    }
    lab.log(&id);
}

fn quits(lab: &mut Lab) {
    let id = lab.begins(COUNT);
    std::thread::sleep(Duration::from_secs(4));
    end_ours();
    lab.look(&id);
    lab.says(lab.live(&id).is_none(), "after quitting nothing runs");
    // What the engine does after its next start.
    let went = deliver(&lab.store, &lab.homes, Agent::Codex).unwrap() > 0;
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
    lab.sends(&id, "Reply with the one word: online");
    let heard = lab.hears(&id, |did| matches!(did, Did::Word(word) if word.contains("waiting for network")));
    lab.says(matches!(heard.last(), Some(Did::Word(_))), &format!("it says why nothing comes: {:?}", heard.last()));
    lab.stops(&id);
    fs::remove_file(lab.root.join("offline")).unwrap();
    lab.sends(&id, "Reply with the one word: back");
    lab.rests(&id);
    lab.answered(&id, "back");
    lab.log(&id);
}
