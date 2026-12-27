//! Does with a real Claude Code that is open in a terminal what a person does from AgentMind, through the add-on:
//! `cargo run -p agentmind-messaging --example real_terminal -- <new folder> [send|now|stop|command|answer|question|there|close]...`
//!
//! It costs nothing and needs no login: the home folder is made up, and this program plays Anthropic's server on this computer.
//! It also plays `agentmind` for the add-on. `script` gives the terminal, so it runs on macOS and Linux only.

#![expect(clippy::unwrap_used, reason = "a check ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did, Permission, Said};
use agentmind::store::Store;
use agentmind_messaging::{
    self as messaging, Agent, Homes, LiveSession, deliver, enqueue, events, listen, live_sessions, permit, queued,
    send_now, stop,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio, exit};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use std::{env, fs};

const LONGEST: Duration = Duration::from_secs(40);

/// Its name and what it does.
type Check = (&'static str, fn(&mut Lab));
const ALL: [Check; 8] = [
    ("send", sends),
    ("now", sends_now),
    ("stop", stops),
    ("command", stops_a_command),
    ("answer", answers),
    ("question", answers_in_words),
    ("there", answers_there),
    ("close", closes),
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
    if let Some(debug) = env::var_os("MOD") {
        fs::copy(debug, root.join("mod/hooks/register.js")).unwrap();
    }
    let known = json!({
        "hasCompletedOnboarding": true, "customApiKeyResponses": { "approved": ["made-up"], "rejected": [] },
        "projects": { shop.to_str().unwrap(): { "hasTrustDialogAccepted": true } }
    });
    fs::write(root.join("claude/.claude.json"), known.to_string()).unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            std::thread::spawn(|| plays_the_server(stream));
        }
    });
    let mut me = Command::new(env::current_exe().unwrap());
    me.args(&args[1..]).env_clear().env("PATH", env::var_os("PATH").unwrap()).env("REAL_ROOT", &root);
    for (name, folder) in [
        ("HOME", "home"),
        ("USERPROFILE", "home"),
        ("TMPDIR", "tmp"),
        ("CLAUDE_CODE_TMPDIR", "tmp"),
        ("CLAUDE_CONFIG_DIR", "claude"),
        ("AGENTMIND_HOME", "data"),
    ] {
        me.env(name, root.join(folder));
    }
    for (name, value) in [
        ("TERM", "xterm-256color"),
        ("ANTHROPIC_API_KEY", "made-up"),
        ("ANTHROPIC_BASE_URL", &address),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("HTTPS_PROXY", "http://127.0.0.1:9"),
        ("NO_PROXY", "127.0.0.1"),
    ] {
        me.env(name, value);
    }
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

/// Answers by the words that the person wrote last.
fn plays_the_server(stream: TcpStream) -> Option<()> {
    let mut stream = BufReader::new(stream);
    let (mut line, mut size) = (String::new(), 0);
    while stream.read_line(&mut line).ok()? > 2 {
        let (name, value) = line.split_once(':').unwrap_or_default();
        size = if name.eq_ignore_ascii_case("content-length") { value.trim().parse().ok()? } else { size };
        line.clear();
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).ok()?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let mut out = stream.into_inner();
    if asked["stream"] != true {
        return write!(out, "HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}").ok();
    }
    let last = asked["messages"].as_array()?.iter().rfind(|one| one["role"] == "user")?["content"].to_string();
    // shortcut: only the main agent is given more than five tools, upgrade when a check needs a sub-agent of its own.
    let main = asked["tools"].as_array().is_some_and(|tools| tools.len() > 5);
    let has = |word: &str| main && !last.contains("tool_result") && last.contains(word);
    let bash = |command: &str| ("Bash", json!({ "command": command, "description": "made up" }));
    let uses = match () {
        _ if has("COMMAND") => vec![bash("touch made && sleep 30")],
        _ if has("TWO") => vec![bash("touch one"), bash("touch two")],
        _ if has("TOUCH") => vec![bash("touch one")],
        _ if has("COLOR") => vec![(
            "AskUserQuestion",
            json!({ "questions": [{ "question": "Which color?", "header": "Color", "multiSelect": false, "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }] }] }),
        )],
        _ => Vec::new(),
    };
    if has("LATE") {
        std::thread::sleep(Duration::from_secs(8));
    }
    write!(out, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").ok()?;
    let mut say = |row: Value| {
        write!(out, "event: {}\ndata: {row}\n\n", row["type"].as_str().unwrap()).and_then(|()| out.flush()).ok()
    };
    let id = agentmind::live::now();
    say(
        json!({ "type": "message_start", "message": { "id": format!("msg_{id}"), "type": "message", "role": "assistant", "model": asked["model"], "content": [], "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 5, "output_tokens": 1 } } }),
    )?;
    say(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }))?;
    for _ in 0..if has("SLOW") { 100 } else { 1 } {
        say(
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "made up " } }),
        )?;
        std::thread::sleep(Duration::from_millis(200));
    }
    say(json!({ "type": "content_block_stop", "index": 0 }))?;
    for (at, (name, input)) in uses.iter().enumerate().map(|(at, one)| (at + 1, one)) {
        say(
            json!({ "type": "content_block_start", "index": at, "content_block": { "type": "tool_use", "id": format!("toolu_{id}{at}"), "name": name, "input": {} } }),
        )?;
        say(
            json!({ "type": "content_block_delta", "index": at, "delta": { "type": "input_json_delta", "partial_json": input.to_string() } }),
        )?;
        say(json!({ "type": "content_block_stop", "index": at }))?;
    }
    let why = if uses.is_empty() { "end_turn" } else { "tool_use" };
    say(
        json!({ "type": "message_delta", "delta": { "stop_reason": why, "stop_sequence": null }, "usage": { "output_tokens": 4 } }),
    )?;
    say(json!({ "type": "message_stop" }))
}

/// One session in a terminal of its own, and AgentMind beside it.
struct Lab {
    terminal: Child,
    homes: Homes,
    store: Store,
    id: String,
    /// What a page hears of it.
    hears: Receiver<(Did, Instant)>,
    heard: Vec<Did>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.log();
        let _ = self.terminal.kill();
        let _ = self.terminal.wait();
    }
}

impl Lab {
    fn open(name: &str) -> Self {
        let root = PathBuf::from(env::var_os("REAL_ROOT").unwrap());
        let me = env::current_exe().unwrap();
        let settings = json!({ "pluginConfigs": { "agentmind@inline": { "options": { "program": me } } } }).to_string();
        let words = ["sh", "-c", "stty rows 40 cols 120; exec claude \"$@\"", "sh", "--plugin-dir"];
        let mut terminal = Command::new("script");
        if cfg!(target_os = "macos") {
            terminal.args(["-q", "/dev/null"]).args(words).arg(root.join("mod")).args([
                "--permission-mode",
                "default",
                "--settings",
                &settings,
            ]);
        } else {
            let line = format!(
                "stty rows 40 cols 120; exec claude --plugin-dir '{}' --permission-mode default --settings '{settings}'",
                root.join("mod").display()
            );
            terminal.args(["-qec", &line, "/dev/null"]);
        }
        let screen = fs::File::create(root.join(format!("{name}.screen"))).unwrap();
        terminal.current_dir(root.join("shop")).stdin(Stdio::piped()).stdout(screen).stderr(Stdio::null());
        let folder = |name: &str| root.join(name);
        let homes = Homes {
            data: folder("data"),
            codex: folder("codex"),
            opencode: folder("opencode"),
            vscode: folder("vscode"),
        };
        let store = Store::open(&homes.data.join("graph.db")).unwrap();
        let (tell, hears) = channel();
        let mut lab =
            Self { terminal: terminal.spawn().unwrap(), homes, store, id: String::new(), hears, heard: Vec::new() };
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
                    there = did.is_none_or(|(did, _)| tell.send((did, Instant::now())).is_ok());
                    there
                });
            }
        });
        lab
    }

    /// What the person types there.
    fn types(&mut self, keys: &str) {
        let to = self.terminal.stdin.as_mut().unwrap();
        to.write_all(keys.as_bytes()).unwrap();
        to.flush().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        if !keys.starts_with('\x1b') {
            to.write_all(b"\r").unwrap();
        }
    }

    /// Reads the transcript, as the engine does all the time.
    fn look(&mut self) {
        let projects = PathBuf::from(env::var_os("CLAUDE_CONFIG_DIR").unwrap()).join("projects");
        let files = fs::read_dir(projects)
            .into_iter()
            .flatten()
            .flatten()
            .map(|dir| dir.path().join(format!("{}.jsonl", self.id)));
        for file in files.filter(|file| file.is_file()) {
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
        queued(&self.store, &self.id)
            .unwrap()
            .pop()
            .map(|last| format!("{} {:?}", last.status, last.given))
            .unwrap_or_default()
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
        self.says(
            false,
            &format!("{what}: {:?}, {}", self.live().map(|live| (live.busy, live.needs_you)), self.status()),
        );
        false
    }

    fn busy(&mut self, busy: bool) -> bool {
        let what = if busy { "the list says that it works" } else { "the list says that it is free" };
        self.until(what, |lab| lab.live().and_then(|live| live.busy) == Some(busy))
    }

    /// Waits until the page hears it.
    fn hears<T>(&mut self, what: &str, wanted: impl Fn(&Did) -> Option<T>) -> Option<T> {
        let began = Instant::now();
        while let Ok((did, _)) = self.hears.recv_timeout(LONGEST.saturating_sub(began.elapsed())) {
            let found = wanted(&did);
            self.heard.push(did);
            if found.is_some() {
                self.says(true, &format!("the page hears {what} ({:.1} s)", began.elapsed().as_secs_f32()));
                return found;
            }
        }
        self.says(false, &format!("the page never hears {what}"));
        None
    }

    fn turn(&mut self) -> String {
        self.hears("the name of the turn", |did| if let Did::Turn(turn) = did { Some(turn.clone()) } else { None })
            .unwrap_or_default()
    }

    fn asked(&mut self) -> Permission {
        self.hears("the question", |did| if let Did::Wants(asked) = did { Some(asked.clone()) } else { None })
            .expect("a question")
    }

    fn stops(&mut self, turn: &str) {
        self.look();
        let began = Instant::now();
        let done = stop(&self.store, &self.homes, &self.id, turn);
        self.says(
            done.is_ok(),
            &format!("the stop came back ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done.err()),
        );
    }

    fn answers(&mut self, asked: &str, answer: &Answer) -> bool {
        self.look();
        let began = Instant::now();
        let done = permit(&self.store, &self.homes, &self.id, asked, answer);
        println!("         the answer came back ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done);
        done.is_ok()
    }

    fn log(&self) {
        let all = events(&self.store, Some(&self.id), 0).unwrap_or_default();
        println!(
            "   log   {}",
            all.iter().rev().map(|event| format!("{:?}", event.what)).collect::<Vec<_>>().join(", ")
        );
    }
}

fn sends(lab: &mut Lab) {
    lab.sends("LATE made up");
    lab.until("sent", |lab| lab.status().starts_with("sent"));
    lab.busy(true);
    let sql = "SELECT count(*) FROM node WHERE label = 'user' AND body LIKE 'LATE%'";
    lab.until("written down", |lab| lab.store.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap() > 0);
    lab.busy(false);
    lab.sends("made up one");
    lab.until("a follow-up while it rests is sent", |lab| lab.status().starts_with("sent"));
    lab.busy(false);
    lab.sends("SLOW made up two");
    lab.turn();
    lab.turn();
    lab.sends("made up three");
    println!("         while it works: {}", lab.status());
    lab.until("one while it works goes when it is free", |lab| lab.status().starts_with("sent"));
}

fn sends_now(lab: &mut Lab) {
    lab.sends("TOUCH made up");
    let asked = lab.asked();
    let id = lab.sends("made up now");
    send_now(&lab.store, &lab.id, id).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    println!("         while it asks: {}", lab.status());
    lab.answers(&asked.id, &Answer::Allow);
    lab.until("it is sent", |lab| lab.status().starts_with("sent"));
}

fn stops(lab: &mut Lab) {
    lab.sends("SLOW made up");
    let turn = lab.turn();
    std::thread::sleep(Duration::from_secs(2));
    lab.stops(&turn);
    lab.busy(false);
    println!("         a second time, with the old name:");
    lab.stops(&turn);
    lab.sends("SLOW after the stop");
    lab.until("a follow-up after the stop is sent", |lab| lab.status().starts_with("sent"));
    lab.busy(true);
    println!("         the old name while the next turn runs:");
    lab.stops(&turn);
    lab.busy(true);
}

fn stops_a_command(lab: &mut Lab) {
    lab.sends("COMMAND made up");
    let turn = lab.turn();
    let asked = lab.asked();
    lab.answers(&asked.id, &Answer::Allow);
    std::thread::sleep(Duration::from_secs(3));
    lab.stops(&turn);
    lab.busy(false);
    // While it asks.
    lab.sends("TOUCH made up");
    let turn = lab.turn();
    lab.asked();
    lab.stops(&turn);
    lab.busy(false);
}

fn answers(lab: &mut Lab) {
    for answer in [Answer::Allow, Answer::Deny] {
        lab.sends("TOUCH made up");
        let asked = lab.asked();
        lab.busy(true);
        lab.answers(&asked.id, &answer);
        lab.hears("that the question is gone", |did| (*did == Did::Ends(asked.id.clone())).then_some(()));
        lab.busy(false);
    }
    lab.sends("TWO made up");
    let first = lab.asked();
    println!("         {:?}", first.about);
    lab.answers(&first.id, &Answer::Allow);
    let second = lab.asked();
    println!("         {:?}", second.about);
    lab.answers(&second.id, &Answer::Allow);
    lab.busy(false);
}

fn answers_in_words(lab: &mut Lab) {
    lab.sends("COLOR made up");
    let asked = lab.asked();
    lab.answers(&asked.id, &Answer::Says(vec![Said { picks: vec![1], words: String::new() }]));
    lab.busy(false);
}

fn answers_there(lab: &mut Lab) {
    lab.sends("TWO made up");
    let asked = lab.asked();
    std::thread::sleep(Duration::from_secs(2));
    lab.types("\x1b[13u");
    lab.types("1");
    std::thread::sleep(Duration::from_secs(2));
    println!("         {:?}", lab.live().map(|live| live.needs_you));
    let late = lab.answers(&asked.id, &Answer::Deny);
    lab.says(!late, "an answer after that of the terminal is refused");
}

fn closes(lab: &mut Lab) {
    lab.sends("SLOW made up");
    let turn = lab.turn();
    lab.sends("made up, for later");
    lab.terminal.kill().unwrap();
    lab.until("it is no longer open", |lab| lab.live().is_none());
    lab.stops(&turn);
}
