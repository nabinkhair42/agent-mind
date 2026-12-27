//! Does with the real OpenCode what a person does, through AgentMind's own code, and records what its server says. It has a
//! made-up home, no login, and a stand-in for the model on this computer, so it costs nothing and touches nothing:
//! `cargo run -p agentmind-messaging --example real_opencode -- <new folder> [start|stop|asks|errors|offline|killed]...`

#![expect(clippy::unwrap_used, reason = "a check ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::live::{Answer, Did, Said};
use agentmind::models::Choice;
use agentmind::opencode;
use agentmind::store::Store;
use agentmind_messaging::{
    Agent, Homes, LiveSession, deliver, enqueue, events, listen, live_sessions, permit, queued, start_in, stop, tend,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs};

/// Its name and what it does.
type Check = (&'static str, fn(&mut Lab));

const LONGEST: Duration = Duration::from_secs(30);

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut lab = Lab::new(Path::new(args.first().expect("a new folder")));
    let wanted = |name: &str| args.len() == 1 || args[1..].iter().any(|arg| arg == name);
    let all: [Check; 6] = [
        ("start", starts),
        ("stop", stops),
        ("asks", asks),
        ("errors", errors),
        ("offline", offline),
        ("killed", killed),
    ];
    for (name, check) in all.into_iter().filter(|(name, _)| wanted(name)) {
        println!("== {name}");
        check(&mut lab);
    }
    println!("{}", Command::new("opencode").args(["service", "stop"]).status().unwrap());
}

/// The stand-in for the model. The last words of the person say what it does.
fn model(mut stream: TcpStream) -> std::io::Result<()> {
    let (mut head, mut reader) = (String::new(), BufReader::new(stream.try_clone()?));
    while !head.ends_with("\r\n\r\n") && reader.read_line(&mut head)? > 0 {}
    let length = head.to_lowercase().lines().find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let said =
        |message: &Value| message["content"].as_str().map_or_else(|| message["content"].to_string(), String::from);
    let messages: Vec<&Value> = body["messages"].as_array().into_iter().flatten().collect();
    let words = messages.iter().rfind(|message| message["role"] == "user").map(|last| said(last)).unwrap_or_default();
    let fresh = messages.last().is_some_and(|last| last["role"] == "user") && body["tools"].is_array();
    let refuse = |stream: &mut TcpStream, status: &str, error: Value| {
        let error = json!({ "error": error }).to_string();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",
            error.len()
        )
    };
    if fresh && words.contains("no credit") {
        let error = json!({ "message": "You exceeded your current quota.", "type": "insufficient_quota", "code": "insufficient_quota" });
        return refuse(&mut stream, "429 Too Many Requests", error);
    } else if fresh && words.contains("break") {
        return refuse(&mut stream, "400 Bad Request", json!({ "message": "The made-up model broke." }));
    }
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")?;
    let mut piece = |delta: Value, end: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": end });
        write!(
            stream,
            "data: {}\n\n",
            json!({ "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [choice] })
        )
    };
    let mut calls = |name: &str, input: Value| {
        let call = json!({ "index": 0, "id": format!("call_{}", messages.len()), "type": "function", "function": { "name": name, "arguments": input.to_string() } });
        piece(json!({ "role": "assistant", "tool_calls": [call] }), Value::Null)?;
        piece(json!({}), "tool_calls".into())
    };
    if let Some((_, command)) = words.split_once("run: ").filter(|_| fresh) {
        let has = |name: &str| body["tools"].as_array().unwrap().iter().any(|tool| tool["function"]["name"] == name);
        let command = command.lines().next().unwrap_or_default().trim_end_matches('"');
        calls(if has("shell") { "shell" } else { "bash" }, json!({ "command": command, "description": "Made up" }))?;
    } else if fresh && words.contains("question") {
        let options =
            json!([{ "label": "Cents", "description": "Whole" }, { "label": "Euros", "description": "Parts" }]);
        calls(
            "question",
            json!({ "questions": [{ "question": "Which unit?", "header": "Unit", "options": options }] }),
        )?;
    } else {
        for number in 0..if fresh && words.contains("count") { 600 } else { 1 } {
            piece(json!({ "role": "assistant", "content": format!("ready {number} ") }), Value::Null)?;
            std::thread::sleep(Duration::from_millis(50));
        }
        piece(json!({}), "stop".into())?;
    }
    write!(stream, "data: [DONE]\n\n")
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
        for dir in ["shop", "rows", "data", "home", "config/opencode", "tmp"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let path = env::var_os("PATH").unwrap();
        let bin = env::split_paths(&path).find(|dir| dir.join("opencode").is_file()).expect("opencode");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let provider = |port: u16| {
            json!({ "npm": "@ai-sdk/openai-compatible", "options": { "baseURL": format!("http://127.0.0.1:{port}/v1"), "apiKey": "made-up" },
            "models": { "m": { "name": "m", "limit": { "context": 64000, "output": 4000 } } } })
        };
        let config = json!({ "provider": { "made": provider(listener.local_addr().unwrap().port()), "away": provider(9) }, "model": "made/m",
            "autoupdate": false, "share": "disabled", "permission": { "bash": { "*": "allow", "touch *": "ask" } } });
        fs::write(root.join("config/opencode/opencode.json"), config.to_string()).unwrap();
        fs::write(root.join("models.json"), "{}").unwrap();
        // Another port than the usual one, which the OpenCode of the person can need meanwhile.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        fs::write(root.join("config/opencode/service.json"), json!({ "port": free }).to_string()).unwrap();
        // SAFETY: no thread is running yet.
        #[expect(unsafe_code, reason = "nothing of the person may reach the program")]
        unsafe {
            env::vars_os().for_each(|(name, _)| env::remove_var(name));
            env::set_var("PATH", env::join_paths([bin, "/usr/bin".into(), "/bin".into()]).unwrap());
            env::set_var("SHELL", "/bin/sh");
            env::set_var("OPENCODE_DISABLE_FREE_MODELS", "1");
            for (name, folder) in [
                ("HOME", "home"),
                ("TMPDIR", "tmp"),
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_DATA_HOME", "share"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_CACHE_HOME", "cache"),
                ("AGENTMIND_HOME", "data"),
                ("OPENCODE_MODELS_PATH", "models.json"),
            ] {
                env::set_var(name, root.join(folder));
            }
        }
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || drop(model(stream)));
            }
        });
        let folder = |name: &str| root.join(name);
        let homes = Homes {
            data: folder("data"),
            codex: folder("codex"),
            opencode: folder("state/opencode"),
            vscode: folder("vscode"),
        };
        let store = Store::open(&homes.data.join("graph.db")).unwrap();
        let lab = Self { shop: folder("shop"), root, homes, store };
        lab.serves();
        lab
    }

    fn server(&self) -> Value {
        serde_json::from_slice(&fs::read(self.homes.opencode.join("service.json")).unwrap()).unwrap()
    }

    /// Starts the server and writes down all that it tells.
    fn serves(&self) {
        assert!(Command::new("opencode").args(["service", "start"]).status().unwrap().success());
        let (server, rows) = (self.server(), self.root.join("rows"));
        let mut file = fs::File::create(rows.join(format!("{}.jsonl", fs::read_dir(&rows).unwrap().count()))).unwrap();
        let address = server["url"].as_str().unwrap().trim_start_matches("http://").to_string();
        let login =
            data_encoding::BASE64.encode(format!("opencode:{}", server["password"].as_str().unwrap()).as_bytes());
        let mut stream = TcpStream::connect(&address).unwrap();
        write!(stream, "GET /api/event HTTP/1.1\r\nHost: {address}\r\nAuthorization: Basic {login}\r\n\r\n").unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if let Some(row) = line.strip_prefix("data:") {
                    writeln!(file, "{}", row.trim()).unwrap();
                }
            }
        });
    }

    /// Reads what OpenCode wrote down, and does what the engine does then.
    fn look(&mut self, id: &str) -> String {
        opencode::read(&mut Ingester::new(), &mut self.store, &self.root.join("share/opencode/opencode.db")).unwrap();
        deliver(&self.store, &self.homes, Agent::OpenCode).unwrap();
        tend(&self.store).unwrap();
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND n.label = 'assistant' ORDER BY e.at DESC LIMIT 1";
        self.store.conn.query_row(sql, [id], |r| r.get(0)).unwrap_or_default()
    }

    fn begins(&mut self, text: &str, model: &str) -> String {
        let choice = Choice::new(Some(model), None);
        let id = start_in(&self.store, &self.homes, Agent::OpenCode, &self.shop, None, text, &choice).unwrap();
        println!("   session {id}");
        id
    }

    fn live(&self, id: &str) -> Option<LiveSession> {
        let all = live_sessions(&self.store, &self.homes, Agent::OpenCode).unwrap();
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
        self.look(id);
        self.says(
            matches!(self.last(id).as_str(), "waiting" | "sent"),
            &format!("OpenCode took it: {}", self.last(id)),
        );
    }

    fn last(&self, id: &str) -> String {
        queued(&self.store, id).unwrap().pop().map(|last| last.status).unwrap_or_default()
    }

    fn says(&self, ok: bool, what: &str) {
        println!("   {} {what}", if ok { "ok   " } else { "FAILS" });
    }

    fn hears(&self, id: &str, enough: impl Fn(&Did) -> bool) -> Vec<Did> {
        let (mut all, began) = (Vec::new(), Instant::now());
        let mut tell = |did: Option<(Did, i64)>| {
            let over = did.as_ref().is_some_and(|(did, _)| enough(did));
            all.extend(did.map(|(did, _)| did));
            !over && began.elapsed() < LONGEST
        };
        let done = listen(&self.homes, Agent::OpenCode, id, &mut tell);
        done.map_or_else(|why| println!("   the stream ended: {why}"), drop);
        all
    }

    /// Stops the turn that runs, and prints how long that took.
    fn stops(&mut self, id: &str) {
        self.look(id);
        let heard = self.hears(id, |did| matches!(did, Did::Turn(_)));
        let turn = heard.into_iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None });
        let began = Instant::now();
        let done = stop(&self.store, &self.homes, id, &turn.unwrap_or_default());
        self.says(done.is_ok(), &format!("it stopped ({:.1} s) {:?}", began.elapsed().as_secs_f32(), done.err()));
        self.says(self.live(id).unwrap().busy == Some(false), "it does nothing any more");
    }

    /// What the queue and the log of AgentMind have about a session.
    fn log(&mut self, id: &str) {
        self.look(id);
        let why: Option<String> = self
            .store
            .conn
            .query_row("SELECT why FROM turn WHERE session = ?1", [id], |r| r.get(0))
            .unwrap_or_default();
        println!("   queue {:?}, paused by {why:?}", self.last(id));
        let all = events(&self.store, Some(id), 0).unwrap();
        println!("   log   {:?}", all.iter().rev().map(|event| event.what).collect::<Vec<_>>());
    }
}

fn starts(lab: &mut Lab) {
    let id = lab.begins("Say one word", "made/m");
    lab.rests(&id);
    let said = lab.look(&id);
    lab.says(said.contains("ready"), &format!("it answered {said:?}"));
    lab.sends(&id, "Say another word");
    lab.rests(&id);
    lab.look(&id);
    lab.says(lab.last(&id) == "sent", "the follow-up counts as sent");
    lab.log(&id);
}

fn stops(lab: &mut Lab) {
    let id = lab.begins("Please count", "made/m");
    std::thread::sleep(Duration::from_secs(2));
    lab.stops(&id);
    lab.says(stop(&lab.store, &lab.homes, &id, "first").is_ok(), "a stop of the turn before does nothing");
    lab.sends(&id, "run: sleep 50");
    lab.hears(&id, |did| matches!(did, Did::Uses { about, .. } if about.contains("sleep")));
    std::thread::sleep(Duration::from_secs(1));
    lab.stops(&id);
    lab.sends(&id, "Say one word after it");
    lab.rests(&id);
    lab.log(&id);
}

fn asks(lab: &mut Lab) {
    for (answer, file, there) in [(Answer::Allow, "yes.txt", true), (Answer::Deny, "no.txt", false)] {
        let id = lab.begins(&format!("run: touch {file}"), "made/m");
        let heard = lab.hears(&id, |did| matches!(did, Did::Wants(_) | Did::Over));
        let Some(Did::Wants(asked)) = heard.last() else {
            lab.says(false, "it asks");
            continue;
        };
        lab.says(lab.live(&id).unwrap().needs_you.is_some(), "it needs the person");
        let done = permit(&lab.store, &lab.homes, &id, &asked.id, &answer);
        lab.says(done.is_ok(), &format!("it took the answer {:?}", done.err()));
        let late = permit(&lab.store, &lab.homes, &id, &asked.id, &answer);
        lab.says(late.is_err(), &format!("a second one is too late: {:?}", late.err()));
        lab.rests(&id);
        lab.says(lab.shop.join(file).exists() == there, &format!("the file is there: {there}"));
    }
    let id = lab.begins("Ask me a question", "made/m");
    let heard = lab.hears(&id, |did| matches!(did, Did::Wants(_) | Did::Over));
    let Some(Did::Wants(asked)) = heard.last() else { return lab.says(false, "it asks in words") };
    let says = Answer::Says(vec![Said { picks: vec![0], words: String::new() }]);
    let done = permit(&lab.store, &lab.homes, &id, &asked.id, &says);
    lab.says(done.is_ok(), &format!("it took the words {:?}", done.err()));
    lab.rests(&id);
    // A stop while it asks.
    lab.sends(&id, "Ask me another question");
    lab.hears(&id, |did| matches!(did, Did::Wants(_)));
    lab.stops(&id);
    lab.log(&id);
}

fn errors(lab: &mut Lab) {
    for text in ["Please break", "I have no credit"] {
        let id = lab.begins(text, "made/m");
        lab.rests(&id);
        lab.log(&id);
    }
}

fn offline(lab: &mut Lab) {
    let id = lab.begins("Say one word", "away/m");
    let heard = lab.hears(&id, |did| matches!(did, Did::Word(_) | Did::Over));
    println!("   heard {heard:?}");
    lab.stops(&id);
    lab.log(&id);
}

fn killed(lab: &mut Lab) {
    let id = lab.begins("Please count", "made/m");
    std::thread::sleep(Duration::from_secs(2));
    let pid = lab.server()["pid"].to_string();
    assert!(Command::new("/bin/kill").args(["-9", &pid]).status().unwrap().success());
    lab.hears(&id, |did| matches!(did, Did::Over));
    println!("   without the server it is {:?}", lab.live(&id).map(|live| live.busy));
    println!("   and a stop says {:?}", stop(&lab.store, &lab.homes, &id, "first").map_err(|e| e.to_string()));
    lab.log(&id);
    lab.sends(&id, "Say one word");
    println!("   after the follow-up it is {:?}", lab.live(&id).map(|live| live.busy));
    lab.stops(&id);
    lab.log(&id);
}
