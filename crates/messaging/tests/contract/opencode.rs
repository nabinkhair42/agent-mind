//! A stand-in for the background server of OpenCode 2.6.7: what AgentMind asks of it, with the events in the form of
//! `tests/real/opencode-2.6.7`. It has one session, in a database like the real one, and a word in a message says what
//! it does with it.

use crate::servers::{Http, now, wait_for_file};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs};

pub const ID: &str = "ses_1";

#[expect(clippy::zombie_processes, reason = "the server goes on after the command that starts it, as the real one")]
pub fn opencode(args: &[String]) {
    let root = PathBuf::from(env::var("FAKE").unwrap());
    let service = root.join("opencode/service.json");
    match args.join(" ").as_str() {
        "--version" => println!("2.6.7"),
        "service start" => {
            let _ = fs::remove_file(&service);
            let mut server = Command::new(env::current_exe().unwrap());
            server.arg("serve").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            wait_for_file(&service);
        }
        "serve" => serve(&root, &service),
        other => panic!("{other}"),
    }
}

struct Server {
    root: PathBuf,
    db: Connection,
    streams: Vec<TcpStream>,
    /// The message that runs, with the answer to it so far.
    turn: Option<Value>,
    asks: Option<Value>,
    form: Option<Value>,
    jobs: Vec<Value>,
    mode: String,
    model: Value,
    /// "crash": once somebody saw that it works, it dies between two questions of one round: the one whether it runs at
    /// all, and the one for its sessions.
    dies: Option<Instant>,
    listed: bool,
}

fn serve(root: &Path, service: &Path) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    fs::create_dir_all(service.parent().unwrap()).unwrap();
    let db = Connection::open(root.join("opencode.db")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = wal;
         CREATE TABLE IF NOT EXISTS session_v2(id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
         CREATE TABLE IF NOT EXISTS session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE IF NOT EXISTS session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
    )
    .unwrap();
    let server = Arc::new(Mutex::new(Server {
        root: root.into(),
        db,
        streams: Vec::new(),
        turn: None,
        asks: None,
        form: None,
        jobs: Vec::new(),
        mode: "build".into(),
        model: json!({ "id": "small", "providerID": "made" }),
        dies: None,
        listed: false,
    }));
    let url = format!("http://{}", listener.local_addr().unwrap());
    let new = service.with_extension("new");
    fs::write(&new, json!({ "url": url, "password": "made-up" }).to_string()).unwrap();
    fs::rename(new, service).unwrap();
    // Not with the whole folder of the check: on Windows this program holds the output of the one that would remove it.
    crate::servers::ends_with(service.parent().unwrap());
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        std::thread::spawn(move || {
            let Some(mut asked) = Http::read(stream) else { return };
            if asked.path == "/api/event" {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"type\":\"server.connected\"}\n\n";
                asked.stream.write_all(head.as_bytes()).unwrap();
                server.lock().unwrap().streams.push(asked.stream);
                return;
            }
            let mut server = server.lock().unwrap();
            let (status, answer) = server.answer(&asked);
            asked.answer(status, &answer);
            let whether = asked.path == "/api/session/active" && !server.listed;
            if whether && server.dies.is_some_and(|at| at < Instant::now()) {
                exit(1);
            }
            server.listed = asked.path.starts_with("/api/session?");
        });
    }
}

impl Server {
    fn answer(&mut self, asked: &Http) -> (u16, Value) {
        let (path, query) = asked.path.split_once('?').unwrap_or((&asked.path, ""));
        let parts: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
        let body = &asked.body;
        let ok = |data: Value| (200, json!({ "data": data }));
        match (asked.method.as_str(), &parts[..]) {
            ("GET", ["session"]) => ok(self.session().into_iter().collect()),
            ("GET", ["session", "active"]) => {
                ok(if self.turn.is_some() { json!({ ID: { "type": "running" } }) } else { json!({}) })
            }
            ("GET", ["agent"]) => {
                ok(json!([{ "id": "build", "mode": "primary" }, { "id": "plan", "mode": "primary" }]))
            }
            ("GET", ["model"]) => ok(
                json!([{ "providerID": "made", "id": "small", "enabled": true }, { "providerID": "made", "id": "big", "enabled": true }]),
            ),
            ("GET", ["command"]) => ok(json!([])),
            ("POST", ["session"]) => {
                let folder = body["location"]["directory"].as_str().unwrap();
                let sql = "INSERT INTO session_v2 VALUES (?1, 'p', NULL, ?2, 'Begin', ?3, ?3)";
                self.db.execute(sql, (ID, folder, now())).unwrap();
                ok(json!({ "id": ID }))
            }
            ("GET", ["experimental", "job"]) => ok(json!(self.jobs)),
            ("POST", ["experimental", "job", id, "cancel"]) => {
                self.jobs.retain(|job| job["id"] != **id);
                (204, Value::Null)
            }
            ("GET", ["shell", _, "output"]) => {
                (200, json!({ "output": "It serves\n", "cursor": 10, "size": 10, "truncated": false }))
            }
            (_, ["session", id, ..]) if *id != ID => (404, json!({ "message": "made up" })),
            ("GET", ["session", _]) => ok(self.session().unwrap_or_default()),
            ("GET", ["session", _, "permission"]) => ok(self.asks.iter().cloned().collect()),
            ("GET", ["session", _, "form"]) => ok(self.form.iter().cloned().collect()),
            ("GET", ["session", _, "message"]) => ok(self.messages(query)),
            ("POST", ["session", _, "agent"]) => {
                self.mode = body["agent"].as_str().unwrap().into();
                (204, Value::Null)
            }
            ("POST", ["session", _, "model"]) => {
                self.model = body["model"].clone();
                (204, Value::Null)
            }
            ("POST", ["session", _, "prompt"]) => {
                self.prompt(body);
                ok(json!({}))
            }
            ("POST", ["session", _, "interrupt"]) => {
                let runs = self.turn.is_some();
                if runs {
                    self.ends(json!({ "outcome": "interrupted" }));
                }
                (200, json!({ "interrupted": runs }))
            }
            ("POST", ["session", _, "permission", id, "reply"]) => {
                let yes = body["decision"] == "once";
                self.note("decided", &json!(if yes { "allow" } else { "deny" }));
                self.asks = None;
                self.tell("permission.replied", json!({ "requestID": id }));
                self.over("call_1", if yes { None } else { Some("The user denied this.") });
                self.says();
                (204, Value::Null)
            }
            ("POST", ["session", _, "form", id, "reply"]) => {
                self.note("decided", &body["answer"]["way"]);
                self.form = None;
                self.tell("form.replied", json!({ "id": id }));
                self.says();
                (204, Value::Null)
            }
            other => panic!("{other:?}"),
        }
    }

    fn note(&self, file: &str, row: &Value) {
        crate::servers::note(&self.root.join(file), row);
    }

    fn session(&self) -> Option<Value> {
        let sql = "SELECT directory, time_updated FROM session_v2";
        let row = |r: &rusqlite::Row| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?));
        let (folder, at) = self.db.query_row(sql, [], row).ok()?;
        let model = &self.model;
        Some(
            json!({ "id": ID, "location": { "directory": folder }, "time": { "updated": at }, "agent": self.mode, "model": model }),
        )
    }

    fn messages(&self, query: &str) -> Value {
        let kind = query.split('&').find_map(|part| part.strip_prefix("type="));
        let sql =
            "SELECT id, type, time_created, data FROM session_message WHERE ?1 IS NULL OR type = ?1 ORDER BY seq DESC";
        let mut rows = self.db.prepare(sql).unwrap();
        let row = |r: &rusqlite::Row| {
            let mut row: Value = serde_json::from_str(&r.get::<_, String>(3)?).unwrap();
            (row["id"], row["type"]) = (r.get::<_, String>(0)?.into(), r.get::<_, String>(1)?.into());
            row["time"]["created"] = r.get::<_, i64>(2)?.into();
            Ok(row)
        };
        let rows = rows.query_map([kind], row).unwrap().map(Result::unwrap);
        // The answer that it writes now is in no table yet.
        let now =
            self.turn.clone().filter(|now| now["content"].is_array() && kind.is_none_or(|kind| kind == "assistant"));
        now.into_iter().chain(rows).collect()
    }

    fn put(&self, id: Option<&str>, kind: &str, data: Value) -> String {
        let seq: i64 = self.db.query_row("SELECT count(*) + 1 FROM session_message", [], |r| r.get(0)).unwrap();
        let id = id.map_or_else(|| format!("msg_{seq:04}"), String::from);
        let sql = "INSERT INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)";
        // So that no two rows have one time.
        std::thread::sleep(Duration::from_millis(2));
        self.db.execute(sql, (&id, ID, kind, seq, now(), data.to_string())).unwrap();
        self.db.execute("UPDATE session_v2 SET time_updated = ?1", [now()]).unwrap();
        id
    }

    fn tell(&mut self, kind: &str, mut data: Value) {
        if data["form"].is_null() {
            data["sessionID"] = ID.into();
        }
        let event = json!({ "id": "evt", "created": now(), "type": kind, "data": data });
        self.streams.retain_mut(|stream| stream.write_all(format!("data: {event}\n\n").as_bytes()).is_ok());
    }

    fn uses(&mut self, name: &str, input: Value) {
        let part =
            json!({ "type": "tool", "id": "call_1", "name": name, "state": { "status": "running", "input": input } });
        self.turn = Some(json!({ "type": "assistant", "id": "msg_now", "content": [part] }));
        self.tell("session.tool.input.started", json!({ "id": "call_1", "name": name }));
        self.tell("session.tool.called", json!({ "id": "call_1", "input": input }));
    }

    fn over(&mut self, id: &str, error: Option<&str>) {
        let kind = if error.is_some() { "session.tool.failed" } else { "session.tool.success" };
        self.tell(kind, json!({ "id": id, "error": { "message": error } }));
    }

    fn says(&mut self) {
        let part = json!({ "assistantMessageID": "msg_a", "ordinal": 0, "delta": "Made up.", "text": "Made up." });
        for kind in ["session.text.started", "session.text.delta", "session.text.ended"] {
            self.tell(kind, part.clone());
        }
        let model = &self.model;
        let data = json!({ "content": [{ "type": "text", "text": "Made up." }], "model": model, "time": { "completed": now() } });
        self.put(None, "assistant", data);
        self.ends(json!({ "outcome": "succeeded" }));
    }

    fn ends(&mut self, how: Value) {
        let outcome = how["outcome"].as_str().unwrap().to_string();
        self.put(None, "idle", how);
        (self.turn, self.asks, self.form) = (None, None, None);
        self.tell(&format!("session.execution.{outcome}"), json!({}));
    }

    fn prompt(&mut self, body: &Value) {
        let text = body["text"].as_str().unwrap().to_string();
        let model = &self.model["id"];
        self.note("with", &json!({ "text": text, "model": model, "mode": self.mode }));
        self.put(body["id"].as_str(), "user", json!({ "text": text }));
        if self.turn.is_some() {
            assert_eq!(body["delivery"], "steer", "AgentMind waits for the turn that runs");
            return;
        }
        self.turn = Some(json!({}));
        self.tell("session.execution.started", json!({}));
        let error = |kind: &str| json!({ "outcome": "failed", "error": { "type": kind, "message": "The made-up model broke." } });
        match text.as_str() {
            "crash" => self.dies = Some(Instant::now() + Duration::from_millis(500)),
            "waits" => {}
            // After its own limit of five minutes it says so.
            "hush" => self.tell("session.retry.scheduled", json!({ "attempt": 2 })),
            "runs" => self.uses("shell", json!({ "command": "npm test" })),
            "ask" => {
                self.uses("shell", json!({ "command": "ls" }));
                let asks = json!({ "id": "per_1", "action": "shell", "resources": ["ls"], "metadata": {}, "source": { "id": "call_1" } });
                self.asks = Some(asks.clone());
                self.tell("permission.asked", asks);
            }
            "form" => {
                let options = json!([{ "value": "fast", "label": "fast" }, { "value": "safe", "label": "safe" }]);
                let field = json!({ "key": "way", "title": "Way", "description": "How?", "type": "string", "options": options, "custom": true });
                let form = json!({ "id": "frm_1", "sessionID": ID, "title": "Questions", "fields": [field] });
                self.form = Some(form.clone());
                self.tell("form.created", json!({ "form": form }));
            }
            "blocked" => {
                self.uses("shell", json!({ "command": "git push" }));
                self.over("call_1", Some("A rule does not allow this."));
                self.says();
            }
            "fails" => self.ends(error("provider.invalid-request")),
            "limit" => self.ends(error("provider.quota")),
            "behind" => {
                let started = json!({ "started": now() });
                self.jobs.push(json!({ "kind": "shell", "id": "job_1", "sessionID": ID, "status": "running", "title": "Serve", "time": started, "shellID": "sh_1", "command": "npm run dev" }));
                self.says();
            }
            _ => self.says(),
        }
    }
}
