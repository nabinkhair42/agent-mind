//! Measures how soon the list of sessions knows what an agent does, for each provider, against the stand-ins of
//! `crates/messaging/tests/contract`. Nothing here is a real agent's.
//!
//! `cargo run --release -p agentmind-engine --example how_soon [program...]`
//!
//! Each time is from the moment when the agent did it until a list with it was read, as the window reads it: 50 ms after
//! the engine told of a change. What the window needs to draw it comes on top. `claude agents` starts a program, so its
//! stand-in takes as long as the real one, about a quarter of a second.

#![expect(clippy::unwrap_used, reason = "a measurement ends where something fails")]

#[path = "../../messaging/tests/acp/stand_in.rs"]
mod acp;
#[path = "../../messaging/tests/claude_line/stand_in.rs"]
mod claude;
#[path = "../../messaging/tests/codex_line/stand_in.rs"]
mod codex;
#[path = "../../messaging/tests/contract/opencode.rs"]
mod opencode;
#[path = "../../messaging/tests/contract/programs.rs"]
mod programs;
#[path = "../../messaging/tests/contract/servers.rs"]
mod servers;
#[path = "../../messaging/tests/contract/vscode.rs"]
mod vscode;

use agentmind::live::{Answer, Did};
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind_engine::Folders;
use agentmind_engine::app::{App, HERE};
use agentmind_engine::graph::{Agent, Session, State};
use agentmind_messaging::{self as messaging, Homes};
use serde_json::{Value, json};
use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

const AGENTS: [(&str, Agent, &str); 11] = [
    ("Claude Code", Agent::Claude, "claude"),
    ("Claude Code without the add-on", Agent::Claude, "claude"),
    ("Codex", Agent::Codex, "codex"),
    ("OpenCode", Agent::OpenCode, "opencode"),
    ("Copilot in VS Code", Agent::Copilot, "code"),
    ("Copilot in a terminal", Agent::Copilot, "copilot"),
    ("Cursor", Agent::Cursor, "cursor-agent"),
    ("Antigravity", Agent::Antigravity, "agy"),
    ("Kiro", Agent::Kiro, "kiro-cli"),
    ("Grok Build", Agent::Grok, "grok"),
    ("Cline", Agent::Cline, "cline"),
];
const TIMES: usize = 4;
const LONGEST: Duration = Duration::from_secs(40);
const TOLD: Duration = Duration::from_millis(50);
const THEIRS: &str = "55555555-5555-4555-8555-555555555555";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let name = env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap().to_string();
    if name == "claude" && args.first().is_some_and(|arg| arg == "agents") {
        sleep(Duration::from_millis(250));
    }
    if programs::plays(&name, &args) {
        return;
    }
    if let Ok(name) = env::var("MEASURE") {
        return measure(&name);
    }
    println!("| Provider | Where | What | Middle | Longest |\n|---|---|---|---:|---:|");
    let root = env::temp_dir().join(format!("agentmind-how-soon-{}", std::process::id()));
    // All at the same time, because each of them mostly waits.
    let asked = AGENTS.into_iter().enumerate();
    let asked = asked.filter(|(_, (_, _, program))| args.is_empty() || args.iter().any(|arg| arg == program));
    let begun: Vec<_> = asked
        .map(|(at, (name, _, program))| {
            let root = root.join(at.to_string());
            programs::prepare(&root, program);
            let mut run = Command::new(env::current_exe().unwrap());
            programs::surround(run.env("MEASURE", name), &root, program);
            // Then each folder follows from the made-up home.
            for var in ["COPILOT_HOME", "KIRO_HOME", "GROK_HOME", "CLINE_DIR", "XDG_CONFIG_HOME"] {
                run.env_remove(var);
            }
            (name, run.stdout(Stdio::piped()).spawn().unwrap())
        })
        .collect();
    for (name, run) in begun {
        let done = run.wait_with_output().unwrap();
        print!("{}", String::from_utf8(done.stdout).unwrap());
        assert!(done.status.success(), "{name}");
    }
    servers::remove(&root);
}

type Seen = Arc<Mutex<Vec<Arc<Session>>>>;

struct Lab {
    root: PathBuf,
    name: String,
    agent: Agent,
    program: &'static str,
    app: Arc<App>,
    homes: Homes,
    store: Store,
    seen: Seen,
}

fn measure(name: &str) {
    let (_, agent, program) = AGENTS.into_iter().find(|known| known.0 == name).unwrap();
    let root = PathBuf::from(env::var("FAKE").unwrap());
    let home = root.join("home");
    let folders = Folders {
        data: root.join("data"),
        home: home.clone(),
        claude: home.clone(),
        codex: home.join(".codex"),
        opencode: root.clone(),
        opencode_state: root.join("opencode"),
        copilot: home.join(".copilot"),
        gemini: home.join(".gemini"),
        kiro: home.join(".kiro"),
        cursor: home.join(".cursor"),
        grok: home.join(".grok"),
        cline: home.join(".cline/data/sessions"),
        cursor_editor: home.join("none"),
        vscode: root.join("vscode"),
        documents: home.clone(),
    };
    fs::create_dir_all(folders.data.join("claude")).unwrap();
    fs::write(root.join("rows"), "[]").unwrap();
    fs::write(root.join("listed"), "ID STATUS TITLE\nmade-agy idle Begin\n").unwrap();
    fs::write(root.join("signed"), "aaaaaaaa-0000-4000-8000-000000000001").unwrap();
    let trust = json!({ "projects": { root.join("shop").to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
    fs::write(home.join(".claude.json"), trust.to_string()).unwrap();
    let mut editor = (program == "code").then(|| {
        let code = root.join("bin").join(format!("code{}", env::consts::EXE_SUFFIX));
        let editor = Command::new(code).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
        servers::wait_for_file(&root.join("vscode/agent-host/local-endpoint/entries/a.json"));
        editor
    });
    let homes = Homes {
        data: folders.data.clone(),
        codex: folders.codex.clone(),
        opencode: folders.opencode_state.clone(),
        vscode: folders.vscode.clone(),
    };
    let store = Store::open(&folders.data.join("graph.db")).unwrap();
    let app = Arc::new(App::open(folders).unwrap());
    let (changed, changes) = channel();
    app.start(move || changed.send(()).unwrap_or_default());
    let seen = Seen::default();
    let (window, list) = (app.clone(), seen.clone());
    spawn(move || {
        while changes.recv().is_ok() {
            sleep(TOLD);
            changes.try_iter().for_each(drop);
            *list.lock().unwrap() = window.overview().unwrap().sessions;
        }
    });
    let lab = Lab { root, name: name.into(), agent, program, app, homes, store, seen };
    sleep(Duration::from_secs(5)); // Until the first look at everything is over.
    if !matches!(name, "Cline" | "Claude Code without the add-on") {
        lab.in_agentmind();
    }
    lab.elsewhere();
    messaging::end_ours();
    if let Some(editor) = &mut editor {
        let _ = editor.kill();
        let _ = editor.wait();
    }
}

impl Lab {
    /// Since `begun`, until a list says it. None when none ever does.
    fn until(&self, begun: Instant, session: &str, right: impl Fn(&Session) -> bool) -> Option<Duration> {
        while begun.elapsed() < LONGEST {
            let all = self.seen.lock().unwrap().clone();
            if all.iter().any(|one| one.id == session && right(one)) {
                return Some(begun.elapsed());
            }
            sleep(Duration::from_millis(5));
        }
        None
    }

    fn row(&self, place: &str, what: &str, mut took: Vec<Option<Duration>>) {
        took.sort_by_key(|one| one.unwrap_or(Duration::MAX));
        let [middle, longest] = [took[took.len() / 2], took[took.len() - 1]]
            .map(|took| took.map_or("never".into(), |took| format!("{} ms", took.as_millis())));
        println!("| {} | {place} | {what} | {middle} | {longest} |", self.name);
    }

    fn lines(&self, file: &str) -> usize {
        fs::read_to_string(self.root.join(file)).unwrap_or_default().lines().count()
    }

    /// When the stand-in wrote the next line there.
    fn next(&self, file: &str, before: usize) -> Instant {
        let begun = Instant::now();
        while self.lines(file) == before {
            assert!(begun.elapsed() < LONGEST, "{}: nothing in {file}", self.name);
            sleep(Duration::from_millis(2));
        }
        Instant::now()
    }

    /// Of the question that the agent asks now.
    fn question(&self, session: &str) -> String {
        let (tell, told) = channel();
        let (homes, agent, session) = (self.homes.clone(), self.agent, session.to_string());
        spawn(move || {
            drop(messaging::listen(&homes, agent, &session, &mut |did| {
                did.is_none_or(|(did, _)| if let Did::Wants(asked) = did { tell.send(asked.id).is_ok() } else { true })
            }))
        });
        told.recv_timeout(LONGEST).unwrap()
    }

    /// One that AgentMind runs, or whose server it speaks to. Its answers do not go through the engine, which would then
    /// look at once: a turn mostly ends by itself.
    fn in_agentmind(&self) {
        let folder = self.root.join("shop");
        let begun = self.app.start_task(HERE, self.agent, None, folder.to_str().unwrap(), "Begin", &Choice::default());
        let (session, begun) = (begun.unwrap(), Instant::now());
        let bare = session.trim_start_matches("session:").to_string();
        // The stand-in for the protocol writes no transcript, so its session is made known as the contract test does it.
        if programs::over_acp(self.program) {
            let known = "INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Begin', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))";
            self.store.conn.execute(known, [&bare]).unwrap();
            let known = "INSERT OR IGNORE INTO edge VALUES ('session:' || ?1, 'in', 'project:made-up', '')";
            self.store.conn.execute(known, [&bare]).unwrap();
            let known = "INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('project:made-up', 'project', 'made-up', '', '')";
            self.store.conn.execute(known, []).unwrap();
            let known = "INSERT OR IGNORE INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)";
            let path = programs::transcript(&self.root, self.program, &bare);
            self.store.conn.execute(known, [path.to_str(), Some(&bare), folder.to_str()]).unwrap();
        } else {
            self.row("here", "new", vec![self.until(begun, &session, |_| true)]);
        }
        let rests = |one: &Session| !one.works();
        self.until(Instant::now(), &session, rests);
        let [mut works, mut asks, mut ends] = [Vec::new(), Vec::new(), Vec::new()];
        for _ in 0..TIMES {
            sleep(Duration::from_millis(3300)); // So that nobody still looks because of the last one.
            let (with, decided) = (self.lines("with"), self.lines("decided"));
            self.app.send(&session, "ask", &Choice::default()).unwrap();
            let at = self.next("with", with);
            works.push(self.until(at, &session, Session::works));
            asks.push(self.until(at, &session, |one| one.state == State::NeedsYou));
            let question = self.question(&bare);
            sleep(Duration::from_millis(3300));
            messaging::permit(&self.store, &self.homes, &bare, &question, &Answer::Allow).unwrap();
            let at = self.next("decided", decided);
            ends.push(self.until(at, &session, rests));
        }
        self.row("here", "works", works);
        self.row("here", "needs the person", asks);
        self.row("here", "ends", ends);
        if programs::over_acp(self.program) {
            let mut asks = Vec::new();
            for _ in 0..TIMES {
                sleep(Duration::from_millis(3300));
                let (with, decided) = (self.lines("with"), self.lines("decided"));
                self.app.send(&session, "later", &Choice::default()).unwrap();
                let at = self.next("with", with) + Duration::from_millis(1300);
                sleep(at.saturating_duration_since(Instant::now()));
                asks.push(self.until(at, &session, |one| one.state == State::NeedsYou));
                let question = self.question(&bare);
                messaging::permit(&self.store, &self.homes, &bare, &question, &Answer::Allow).unwrap();
                self.next("decided", decided);
            }
            self.row("here", "needs the person, in a turn of its own", asks);
        }
    }

    /// One in a window of its own: what the agent leaves on the disk and says when asked.
    fn elsewhere(&self) {
        let mut new = Vec::new();
        for n in 0..TIMES {
            let id = format!("{n}{}", &THEIRS[1..]);
            sleep(Duration::from_millis(1300 + 170 * n as u64));
            let at = Instant::now();
            let session = self.writes(&id);
            new.push(self.until(at, &session, |_| true));
        }
        self.row("elsewhere", "new", new);
        match self.agent {
            Agent::Claude => self.claude(),
            Agent::Codex => self.codex(),
            Agent::Cline => self.cline(),
            _ => {}
        }
    }

    /// The first words of a session, in the form of its agent. Returns its id in the graph.
    fn writes(&self, id: &str) -> String {
        let (home, time) = (self.root.join("home"), servers::time());
        let words = "Add coupons";
        let (path, row) = match self.program {
            "claude" => {
                (home.join(format!("projects/shop/{id}.jsonl")), claude::row(&self.root.join("shop"), "default", words))
            }
            "codex" => {
                let said = json!({ "type": "message", "role": "user", "content": [{ "text": words }] });
                let said = json!({ "type": "response_item", "timestamp": time, "payload": said });
                let rows = codex::begins(&self.root.join("shop"), "read-only").into_iter().chain([said]);
                (codex::transcript(&home.join(".codex"), id), rows.map(|row| format!("{row}\n")).collect())
            }
            "opencode" => {
                let db = rusqlite::Connection::open(self.root.join("opencode.db")).unwrap();
                let (shop, now) = (self.root.join("shop"), servers::now());
                let sql = "INSERT INTO session_v2 VALUES (?1, 'p', NULL, ?2, 'Coupons', ?3, ?3)";
                db.execute(sql, (format!("ses_{id}"), shop.to_str().unwrap(), now)).unwrap();
                let sql =
                    "INSERT INTO session_message VALUES (?1, ?2, 'user', 1, ?3, ?3, '{\"text\":\"Add coupons\"}')";
                db.execute(sql, (format!("m{id}"), format!("ses_{id}"), now)).unwrap();
                return format!("session:ses_{id}");
            }
            "code" | "copilot" => {
                let row = json!({ "type": "user.message", "timestamp": time, "data": { "content": words } });
                (home.join(format!(".copilot/session-state/{id}/events.jsonl")), format!("{row}\n"))
            }
            "cursor-agent" => {
                let words = format!("<user_query>\n{words}\n</user_query>");
                let row = json!({ "role": "user", "message": { "content": [{ "type": "text", "text": words }] } });
                (home.join(format!(".cursor/projects/shop/agent-transcripts/{id}/{id}.jsonl")), format!("{row}\n"))
            }
            "agy" => {
                let row = json!({ "step_index": 1, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": time, "content": words });
                let logs = format!(".gemini/antigravity-cli/brain/{id}/.system_generated/logs/transcript.jsonl");
                (home.join(logs), format!("{row}\n"))
            }
            "kiro-cli" => {
                let row = json!({ "id": "1", "timestamp": time, "payload": { "type": "user", "content": words } });
                let path = home.join(format!(".kiro/sessions/0a/sess_{id}/messages.jsonl"));
                self.leaves(&path, &format!("{row}\n"));
                return self.known(&path);
            }
            "grok" => {
                let said = json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": words }, "_meta": { "promptIndex": 0 } });
                let row = json!({ "timestamp": servers::now() / 1000, "method": "session/update", "params": { "sessionId": id, "update": said } });
                (home.join(format!(".grok/sessions/shop/{id}/updates.jsonl")), format!("{row}\n"))
            }
            _ => return self.says_cline(id, "idle", &[("user", words)]),
        };
        self.leaves(&path, &row);
        format!("session:{id}")
    }

    fn leaves(&self, path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn known(&self, path: &Path) -> String {
        format!("session:{}", path.parent().unwrap().file_name().unwrap().to_str().unwrap())
    }

    fn says_cline(&self, id: &str, status: &str, said: &[(&str, &str)]) -> String {
        let folder = self.root.join("home/.cline/data/sessions").join(id);
        let rows = said.iter().enumerate().map(|(n, (who, words))| {
            json!({ "id": n.to_string(), "role": who, "ts": servers::now() + n as i64, "content": [{ "type": "text", "text": words }] })
        });
        let about =
            json!({ "session_id": id, "status": status, "pid": std::process::id(), "cwd": self.root.join("shop") });
        self.leaves(&folder.join(format!("{id}.json")), &about.to_string());
        let rows = json!({ "messages": rows.collect::<Vec<_>>() }).to_string();
        self.leaves(&folder.join(format!("{id}.messages.json")), &rows);
        format!("session:{id}")
    }

    fn claude(&self) {
        let (id, with) = (THEIRS, self.name == "Claude Code");
        let transcript = self.root.join(format!("home/projects/shop/{id}.jsonl"));
        let sign = |name: &str| self.root.join(format!("data/claude/{id}.{name}"));
        if with {
            fs::write(sign("alive"), "joins 2").unwrap();
            let alive = sign("alive");
            spawn(move || {
                loop {
                    sleep(Duration::from_secs(10));
                    let _ = fs::write(&alive, "joins 2");
                }
            });
        }
        // The list says it first, as the real one.
        let does = |status: &str, state: &str| {
            let mut row = json!([{ "pid": std::process::id(), "sessionId": id, "cwd": self.root.join("shop"), "kind": "interactive", "status": status }]);
            if status == "waiting" {
                row[0]["waitingFor"] = "permission prompt".into();
            }
            fs::write(self.root.join("rows"), row.to_string()).unwrap();
            if with {
                fs::write(sign("state"), state).unwrap();
            }
        };
        let said = |content: Value, ends: &str| {
            let message = json!({ "id": "m", "role": "assistant", "stop_reason": ends, "content": content });
            servers::note(
                &transcript,
                &json!({ "type": "assistant", "timestamp": servers::time(), "message": message }),
            );
        };
        let session = self.writes(id);
        does("idle", "idle");
        self.until(Instant::now(), &session, |one| one.state == State::Ready);
        let [mut works, mut asks, mut ends] = [Vec::new(), Vec::new(), Vec::new()];
        for n in 0..TIMES {
            sleep(Duration::from_millis(4100 + 370 * n as u64));
            let at = Instant::now();
            does("busy", "busy");
            servers::note(
                &transcript,
                &serde_json::from_str(&claude::row(&self.root.join("shop"), "default", "Go on")).unwrap(),
            );
            works.push(self.until(at, &session, |one| one.state == State::Working));
            sleep(Duration::from_millis(4100 + 370 * n as u64));
            let at = Instant::now();
            said(
                json!([{ "type": "tool_use", "id": format!("t{n}"), "name": "Bash", "input": { "command": "ls" } }]),
                "tool_use",
            );
            does("waiting", "waiting");
            asks.push(self.until(at, &session, |one| one.state == State::NeedsYou));
            sleep(Duration::from_millis(4100 + 370 * n as u64));
            let at = Instant::now();
            said(json!([{ "type": "text", "text": "Done." }]), "end_turn");
            does("idle", "idle");
            ends.push(self.until(at, &session, |one| one.state == State::Ready));
        }
        self.row("elsewhere", "works", works);
        self.row("elsewhere", "needs the person", asks);
        self.row("elsewhere", "ends", ends);
    }

    fn codex(&self) {
        let home = self.root.join("home/.codex");
        let lock = home.join("thread-writer-locks").join(format!("{THEIRS}.lock"));
        fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let session = self.writes(THEIRS);
        let transcript = codex::transcript(&home, THEIRS);
        let event = |kind: &str| {
            let row = json!({ "type": "event_msg", "timestamp": servers::time(), "payload": { "type": kind } });
            servers::note(&transcript, &row);
        };
        event("task_complete");
        let [mut opens, mut works, mut ends, mut closes] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for n in 0..TIMES {
            let rests = || sleep(Duration::from_millis(4100 + 370 * n as u64));
            rests();
            let (at, file) = (Instant::now(), File::create(&lock).unwrap());
            file.lock().unwrap();
            opens.push(self.until(at, &session, Session::is_open));
            rests();
            let at = Instant::now();
            event("task_started");
            works.push(self.until(at, &session, |one| one.state == State::Working));
            rests();
            let at = Instant::now();
            event("task_complete");
            ends.push(self.until(at, &session, |one| one.state == State::Ready));
            rests();
            let at = Instant::now();
            drop(file);
            closes.push(self.until(at, &session, Session::is_closed));
        }
        self.row("elsewhere", "opens", opens);
        self.row("elsewhere", "works", works);
        self.row("elsewhere", "ends", ends);
        self.row("elsewhere", "closes", closes);
    }

    fn cline(&self) {
        let [mut works, mut ends] = [Vec::new(), Vec::new()];
        for n in 0..TIMES {
            sleep(Duration::from_millis(4100 + 370 * n as u64));
            let at = Instant::now();
            let session = self.says_cline(THEIRS, "running", &[("user", "Go on")]);
            works.push(self.until(at, &session, |one| one.state == State::Working));
            sleep(Duration::from_millis(4100 + 370 * n as u64));
            let at = Instant::now();
            self.says_cline(THEIRS, "idle", &[("user", "Go on"), ("assistant", "Done.")]);
            ends.push(self.until(at, &session, |one| one.state != State::Working));
        }
        self.row("elsewhere", "works", works);
        self.row("elsewhere", "ends", ends);
    }
}
