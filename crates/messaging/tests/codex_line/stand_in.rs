//! A stand-in for `codex app-server`, as Codex 0.180.0 talks. What it gets stands in the folder `FAKE`, and a word in a
//! message says what it does with it. `home` has the login, and the sessions where `sqlite_home` names no other one.

use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::{env, thread, time::Duration};

fn say(row: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{row}").and_then(|()| out.flush()).is_err() {
        exit(0);
    }
}

fn note(file: PathBuf, row: &Value) {
    let mut file = File::options().append(true).create(true).open(file).unwrap();
    file.write_all(format!("{row}\n").as_bytes()).unwrap();
}

fn time() -> String {
    let now = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ')";
    rusqlite::Connection::open_in_memory().unwrap().query_row(now, [], |r| r.get(0)).unwrap()
}

pub fn transcript(home: &Path, id: &str) -> PathBuf {
    home.join("sessions/2026/01/02").join(format!("rollout-2026-01-02T03-04-05-{id}.jsonl"))
}

pub fn begins(folder: &Path, sandbox: &str) -> [Value; 2] {
    let meta = json!({ "type": "session_meta", "payload": { "cwd": folder, "source": "vscode" } });
    [meta, context(sandbox)]
}

fn context(sandbox: &str) -> Value {
    json!({ "type": "turn_context", "timestamp": time(), "payload": { "sandbox_policy": { "type": sandbox }, "approval_policy": "on-request" } })
}

struct Codex {
    root: PathBuf,
    home: PathBuf,
    /// Of a session that lies in another home.
    state: Option<PathBuf>,
    thread: String,
    /// Held for as long as the thread is open.
    lock: Option<File>,
    turn: Option<String>,
    turns: u32,
    model: String,
    mode: String,
    behind: bool,
}

impl Codex {
    fn file(&self, id: &str) -> PathBuf {
        let lent = self.state.as_ref().map(|state| transcript(state, id)).filter(|file| file.exists());
        lent.unwrap_or_else(|| transcript(&self.home, id))
    }

    fn write(&self, kind: &str, mut payload: Value, more: &str) {
        payload["type"] = more.into();
        note(self.file(&self.thread), &json!({ "type": kind, "timestamp": time(), "payload": payload }));
    }

    fn tell(&self, method: &str, mut params: Value) {
        params["threadId"] = self.thread.as_str().into();
        say(json!({ "method": method, "params": params }));
    }

    fn open(&mut self, id: &str) -> Result<Value, String> {
        fs::create_dir_all(transcript(&self.home, id).parent().unwrap()).unwrap();
        let locks = self.home.join("thread-writer-locks");
        fs::create_dir_all(&locks).unwrap();
        let lock = File::create(locks.join(format!("{id}.lock"))).unwrap();
        lock.try_lock().map_err(|_| format!("thread {id} already has an active writer"))?;
        (self.thread, self.lock) = (id.into(), Some(lock));
        let sandbox = json!({ "type": "readOnly", "networkAccess": false });
        Ok(
            json!({ "thread": { "id": id }, "sandbox": sandbox, "approvalPolicy": "on-request", "approvalsReviewer": "user" }),
        )
    }

    fn begins(&mut self) -> Value {
        self.turns += 1;
        let id = format!("turn-{}-{}", std::process::id(), self.turns);
        self.turn = Some(id.clone());
        self.write("event_msg", json!({}), "task_started");
        json!({ "turn": { "id": id, "status": "inProgress" } })
    }

    fn ends(&mut self, status: &str, error: Value) {
        let Some(turn) = self.turn.take() else { return };
        let end = if status == "interrupted" { "turn_aborted" } else { "task_complete" };
        let mut row = json!({ "reason": status });
        if !error.is_null() {
            let kind = if error["codexErrorInfo"] == "usageLimitExceeded" { "usage_limit_exceeded" } else { "other" };
            row["error"] = json!({ "message": error["message"], "codex_error_info": kind });
        }
        self.write("event_msg", row, end);
        self.tell("turn/completed", json!({ "turn": { "id": turn, "status": status, "error": error } }));
    }

    fn reads(&self, params: &Value) {
        let text = &params["input"][0]["text"];
        self.write("response_item", json!({ "role": "user", "content": [{ "text": text }] }), "message");
        let item = json!({ "type": "userMessage", "id": "u", "clientId": params["clientUserMessageId"] });
        self.tell("item/completed", json!({ "item": item }));
    }

    fn answers(&mut self) {
        self.write("response_item", json!({ "role": "assistant", "content": [{ "text": "Made up." }] }), "message");
        self.tell("item/started", json!({ "item": { "type": "agentMessage", "id": "m", "text": "" } }));
        self.tell("item/agentMessage/delta", json!({ "itemId": "m", "delta": "Made up." }));
        self.tell("item/completed", json!({ "item": { "type": "agentMessage", "id": "m", "text": "Made up." } }));
        self.ends("completed", Value::Null);
    }

    fn runs(&self, command: &str) {
        let item = json!({ "type": "commandExecution", "id": "c", "command": command, "status": "inProgress" });
        self.tell("item/started", json!({ "item": item }));
    }

    fn takes(&mut self, params: &Value) {
        let turn = self.turn.clone();
        self.tell("turn/started", json!({ "turn": { "id": turn, "status": "inProgress" } }));
        let text = params["input"][0]["text"].as_str().unwrap_or_default();
        note(self.root.join("with"), &json!({ "text": text, "model": self.model, "mode": self.mode }));
        // Codex writes them down only a moment later.
        match text {
            "silent" => return,
            "die" => exit(1),
            _ => {}
        }
        self.reads(params);
        // What another session wrote has words of AgentMind around it.
        match text.lines().find(|line| *line == "waits").unwrap_or(text) {
            "waits" => {}
            "crash" => exit(1),
            "runs" => self.runs("npm test"),
            // Nobody waits for it any more, and the turn ends before it does.
            "behind" => {
                self.runs("npm run dev");
                self.tell("item/commandExecution/outputDelta", json!({ "itemId": "c", "delta": "It serves\n" }));
                self.behind = true;
                self.answers();
            }
            "blocked" => {
                self.runs("git push");
                let item =
                    json!({ "type": "commandExecution", "id": "c", "command": "git push", "status": "declined" });
                self.tell("item/completed", json!({ "item": item }));
                self.answers();
            }
            "limit" => {
                let error =
                    json!({ "message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded" });
                self.ends("failed", error);
            }
            "form" => {
                let options = json!([{ "label": "fast", "description": "" }, { "label": "safe", "description": "" }]);
                let question =
                    json!({ "id": "way", "header": "Way", "question": "How?", "options": options, "isOther": true });
                let asks = json!({ "threadId": self.thread, "itemId": "q", "questions": [question] });
                say(json!({ "id": 1, "method": "item/tool/requestUserInput", "params": asks }));
            }
            // Codex goes on so for ever.
            "offline" | "hush" => {
                let error = json!({ "message": "Reconnecting... waiting for network" });
                self.tell("error", json!({ "error": error, "willRetry": true }));
            }
            "sealed" => {
                let why = json!({ "error": { "code": "invalid_encrypted_content", "message": "Made up" } }).to_string();
                self.ends("failed", json!({ "message": why, "codexErrorInfo": "other" }));
            }
            "fails" => self.ends("failed", json!({ "message": "Made-up reason", "codexErrorInfo": "other" })),
            "ask" => {
                let asks = json!({ "threadId": self.thread, "itemId": "c", "command": "ls", "availableDecisions": ["accept", "cancel"] });
                say(json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": asks }));
            }
            _ => self.answers(),
        }
    }
}

pub fn app_server(args: &[String], home: PathBuf) {
    let root = PathBuf::from(env::var("FAKE").unwrap());
    note(root.join("codex-starts"), &json!({ "in": env::current_dir().unwrap(), "args": args }));
    if root.join("broken").exists() {
        eprintln!("Error loading config.toml: made up");
        exit(1);
    }
    let state = args.iter().find_map(|arg| serde_json::from_str(arg.strip_prefix("sqlite_home=")?).ok());
    let mut codex = Codex {
        root,
        home,
        state,
        thread: String::new(),
        lock: None,
        turn: None,
        turns: 0,
        model: String::new(),
        mode: String::new(),
        behind: false,
    };
    println!("not JSON");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let got: Value = serde_json::from_str(&line).unwrap();
        note(codex.root.join("codex-got"), &got);
        let params = &got["params"];
        if params["input"][0]["text"] == "stuck" {
            note(codex.root.join("stuck"), &got);
            thread::sleep(Duration::from_secs(60));
        }
        let done = match got["method"].as_str() {
            Some("initialized") => continue,
            None => {
                codex.tell("serverRequest/resolved", json!({ "requestId": got["id"] }));
                let (decision, words) = (&got["result"]["decision"], &got["result"]["answers"]["way"]["answers"][0]);
                note(codex.root.join("decided"), if decision.is_null() { words } else { decision });
                if decision == "cancel" {
                    codex.ends("interrupted", Value::Null);
                } else {
                    codex.answers();
                }
                continue;
            }
            Some("initialize") => Ok(json!({})),
            Some("model/list") if !codex.home.join("says").exists() => {
                let model = |id: &str| json!({ "model": id, "hidden": false, "supportedReasoningEfforts": [{ "reasoningEffort": "high" }], "defaultReasoningEffort": "high" });
                Ok(json!({ "data": [model("small"), model("big")] }))
            }
            Some("thread/start" | "thread/fork") => {
                let id = format!("77777777-0000-7000-8000-{:012}", std::process::id());
                let opened = codex.open(&id);
                for row in begins(&env::current_dir().unwrap(), "read-only") {
                    note(transcript(&codex.home, &id), &row);
                }
                opened
            }
            Some("thread/unarchive") => {
                let id = params["threadId"].as_str().unwrap();
                let (back, aside) = (transcript(&codex.home, id), codex.home.join("archived_sessions"));
                let aside = aside.join(back.file_name().unwrap());
                // A thread that is not in the archive stays where it is.
                if aside.exists() {
                    fs::rename(aside, back).map(|()| json!({})).map_err(|e| e.to_string())
                } else {
                    Ok(json!({}))
                }
            }
            Some("thread/resume") => codex.open(params["threadId"].as_str().unwrap()),
            Some("thread/read") => {
                let id = params["threadId"].as_str().unwrap();
                Ok(json!({ "thread": { "id": id, "path": codex.file(id) } }))
            }
            Some("thread/settings/update") if params["model"] == "refused" => Err("made up".into()),
            Some("thread/settings/update") => {
                let set = |old: &mut String, new: &Value| new.as_str().map(|new| *old = new.into());
                set(&mut codex.model, &params["model"]);
                set(&mut codex.mode, &params["permissions"]);
                Ok(json!({}))
            }
            Some("thread/backgroundTerminals/list") => {
                let row = json!({ "itemId": "c", "processId": "7", "command": "npm run dev" });
                Ok(json!({ "data": if codex.behind { vec![row] } else { vec![] } }))
            }
            Some("thread/backgroundTerminals/terminate") if params["processId"] == "7" => {
                codex.behind = false;
                Ok(json!({ "terminated": true }))
            }
            Some("skills/list") => Ok(json!({ "data": [{ "skills": [{ "name": "ship", "enabled": true }] }] })),
            Some("turn/start") => {
                note(codex.root.join("codex-said"), &params["input"][0]["text"]);
                Ok(codex.begins())
            }
            Some("review/start") => Ok(codex.begins()),
            Some("turn/steer")
                if codex.turn.is_none() || codex.turn.as_deref() != params["expectedTurnId"].as_str() =>
            {
                Err("no active turn to steer".into())
            }
            Some("turn/interrupt") if params["turnId"].as_str() != codex.turn.as_deref() => Err("another turn".into()),
            // What a test wrote there.
            Some(_) => {
                Ok(fs::read(codex.home.join("says")).map_or(json!({}), |says| serde_json::from_slice(&says).unwrap()))
            }
        };
        let fine = done.is_ok();
        match done {
            Ok(result) => say(json!({ "id": got["id"], "result": result })),
            Err(why) => say(json!({ "id": got["id"], "error": { "code": -32600, "message": why } })),
        }
        match got["method"].as_str().unwrap_or_default() {
            "turn/start" => {
                thread::sleep(Duration::from_millis(20));
                codex.takes(params);
            }
            "review/start" => {
                let turn = codex.turn.clone();
                codex.tell("turn/started", json!({ "turn": { "id": turn } }));
                codex.answers();
            }
            "turn/steer" if fine => codex.reads(params),
            "turn/interrupt" if fine && codex.root.join("stubborn").exists() => {}
            "turn/interrupt" if fine => codex.ends("interrupted", Value::Null),
            _ => {}
        }
    }
}
