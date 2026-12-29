//! One agent with a session, and what AgentMind does for it in each of its rounds.

use crate::{CANNOT, FAULT, codex, servers};
use agentmind::ingest::Ingester;
use agentmind::live::{Did, Permission};
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::turns::{Why, paused};
use agentmind_messaging::{
    Agent, Does, Error, Homes, LiveSession, deliver, end_ours, enqueue_with, go_on, listen, live_sessions, queued,
    stop, tell_silent,
};
use serde_json::{Value, json};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Not {
    /// With the reason that the window shows.
    Able(String),
    Right(String),
}

impl fmt::Display for Not {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Able(why) if why.trim().is_empty() => write!(f, "{FAULT}no reason given"),
            Self::Able(why) => write!(f, "{CANNOT}{why}"),
            Self::Right(what) => write!(f, "{FAULT}{what}"),
        }
    }
}

impl From<Error> for Not {
    fn from(why: Error) -> Self {
        Self::Able(why.to_string())
    }
}

pub type Is<T = ()> = Result<T, Not>;

pub fn right(is: bool, what: &str) -> Is {
    if is { Ok(()) } else { Err(Not::Right(what.into())) }
}

pub struct Lab {
    pub root: PathBuf,
    pub agent: Agent,
    pub program: &'static str,
    pub shop: PathBuf,
    pub homes: Homes,
    pub store: Store,
    pub session: String,
    editor: Option<Child>,
}

impl Lab {
    pub fn new(root: PathBuf, agent: Agent, program: &'static str) -> Self {
        let (data, home) = (root.join("data"), root.join("home"));
        let homes = Homes {
            codex: home.join(".codex"),
            opencode: root.join("opencode"),
            vscode: root.join("vscode"),
            data: data.clone(),
        };
        let shop = root.join("shop");
        fs::write(root.join("rows"), "[]").unwrap();
        fs::write(root.join("listed"), "ID STATUS TITLE\nmade-agy idle Begin\n").unwrap();
        fs::write(root.join("signed"), "aaaaaaaa-0000-4000-8000-000000000001").unwrap();
        let trust = json!({ "projects": { shop.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
        fs::write(home.join(".claude.json"), trust.to_string()).unwrap();
        let store = Store::open(&data.join("graph.db")).unwrap();
        let mut lab = Self { root, agent, program, shop, homes, store, session: String::new(), editor: None };
        lab.opens_editor();
        lab
    }

    /// VS Code runs by itself, and the person opens it again when it crashed.
    pub fn opens_editor(&mut self) {
        if self.program != "code" || self.editor.as_mut().is_some_and(|editor| editor.try_wait().unwrap().is_none()) {
            return;
        }
        let entry = self.homes.vscode.join("agent-host/local-endpoint/entries/a.json");
        let _ = fs::remove_file(&entry);
        let mut code = Command::new(self.root.join("bin").join(format!("code{}", std::env::consts::EXE_SUFFIX)));
        self.editor = Some(code.stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap());
        servers::wait_for_file(&entry);
    }

    pub fn transcript(&self) -> PathBuf {
        let (id, home) = (&self.session, self.root.join("home"));
        match self.program {
            "claude" => home.join("projects/shop").join(format!("{id}.jsonl")),
            "codex" => codex::transcript(&self.homes.codex, id),
            "opencode" => self.root.join("opencode.db"),
            "code" | "copilot" => home.join(".copilot/session-state").join(id).join("events.jsonl"),
            // AgentMind writes it, because Cursor does not.
            "cursor-agent" => {
                let project = self.homes.data.join("cursor/projects/agentmind-acp/agent-transcripts");
                project.join(id).join(format!("{id}.jsonl"))
            }
            "agy" => {
                home.join(".gemini/antigravity-cli/brain").join(id).join(".system_generated/logs/transcript.jsonl")
            }
            "kiro-cli" => home.join(".kiro/sessions/0a").join(id).join("messages.jsonl"),
            "grok" => home.join(".grok/sessions/w").join(id).join("updates.jsonl"),
            _ => home.join(".cline/data/sessions").join(id).join(format!("{id}.messages.json")),
        }
    }

    /// For a stand-in that writes no transcript, its place and folder are enough.
    pub fn knows(&mut self, session: &str) {
        self.session = session.into();
        let path = self.transcript();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if !path.exists() {
            let sql = "INSERT OR IGNORE INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)";
            let row = [path.to_str().unwrap(), session, self.shop.to_str().unwrap()];
            self.store.conn.execute(sql, row).unwrap();
            let sql = "INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Begin', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))";
            self.store.conn.execute(sql, [session]).unwrap();
        }
    }

    fn reads(&mut self) {
        let path = self.transcript();
        if !path.exists() {
            return;
        }
        let mut reader = Ingester::new();
        if self.agent == Agent::OpenCode {
            agentmind::opencode::read(&mut reader, &mut self.store, &path).unwrap();
        } else {
            reader.file(&mut self.store, self.agent, &path).unwrap();
        }
    }

    pub fn live(&self) -> Option<LiveSession> {
        let all = live_sessions(&self.store, &self.homes, self.agent).unwrap_or_default();
        all.into_iter().find(|live| live.session == self.session)
    }

    /// One round, as the engine does it.
    pub fn round(&mut self) -> Option<LiveSession> {
        self.reads();
        let live = self.live();
        deliver(&self.store, &self.homes, self.agent).unwrap();
        let does = match live.as_ref().map(|live| (live.busy, &live.needs_you)) {
            Some((Some(false), None)) => Does::Rests,
            Some((None, None)) => Does::Unknown,
            Some(_) => Does::Works,
            None => Does::Closed,
        };
        tell_silent(&self.store, false, |_| does).unwrap();
        live
    }

    pub fn until<T>(&mut self, what: &str, mut look: impl FnMut(&Self, Option<LiveSession>) -> Option<T>) -> Is<T> {
        let begun = Instant::now();
        loop {
            let live = self.round();
            if let Some(found) = look(self, live) {
                return Ok(found);
            }
            if begun.elapsed() > Duration::from_secs(20) {
                return Err(Not::Right(format!("{what}, after 20 seconds: {}", self.last())));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn works(&mut self) -> Is {
        self.until("it does not work", |_, live| live.filter(|live| live.busy == Some(true)).map(drop))
    }

    pub fn rests(&mut self) -> Is {
        self.until("it still works", |_, live| live.is_none_or(|live| live.busy == Some(false)).then_some(()))
    }

    /// Ten minutes later, as far as AgentMind can tell.
    pub fn waits_long(&self) {
        let earlier = "UPDATE edge SET at = strftime('%Y-%m-%dT%H:%M:%fZ', at, '-10 minutes') WHERE rel = 'said_in';
            UPDATE node SET at = strftime('%Y-%m-%dT%H:%M:%fZ', at, '-10 minutes') WHERE kind = 'session';
            UPDATE turn_time SET ended = strftime('%Y-%m-%dT%H:%M:%fZ', ended, '-10 minutes');
            UPDATE event SET at = at - 600;
            UPDATE follow_up SET at = at - 600, claimed_at = claimed_at - 600;";
        self.store.conn.execute_batch(earlier).unwrap();
    }

    pub fn asks(&self, text: &str, choice: &Choice) -> Is<i64> {
        Ok(enqueue_with(&self.store, &self.session, text, choice)?)
    }

    pub fn last(&self) -> String {
        queued(&self.store, &self.session).unwrap().pop().map_or("nothing was sent".into(), |last| last.status)
    }

    pub fn failed(&self) -> Option<String> {
        let all = queued(&self.store, &self.session).unwrap();
        all.into_iter().find_map(|one| one.status.strip_prefix("failed: ").map(String::from))
    }

    /// The last message of the conversation with this in it.
    pub fn shows(&self, words: &str) -> Option<String> {
        let sql = "SELECT body FROM node JOIN edge ON src = id AND rel = 'said_in' WHERE instr(body, ?1) ORDER BY edge.at DESC LIMIT 1";
        self.store.conn.query_row(sql, [words], |r| r.get(0)).ok()
    }

    /// The agent has it, and says so.
    pub fn sends(&mut self, text: &str, choice: &Choice) -> Is<Value> {
        let before = self.rows("with").len();
        self.asks(text, choice)?;
        let new = |lab: &Self| lab.rows("with").into_iter().skip(before).find(|row| row["text"] == text);
        self.until("it was not sent", |lab, _| new(lab))
    }

    /// Whether the agent got these words since the last check.
    pub fn got(&self, text: &str) -> bool {
        self.rows("with").iter().any(|row| row["text"] == text)
    }

    /// These two know a message by its id, so a cut-off turn goes on by itself, with what waits or with our word.
    pub fn goes_on(&self) -> bool {
        matches!(self.agent, Agent::Claude | Agent::Codex) && (self.got("Continue") || self.got("Later"))
    }

    pub fn rows(&self, file: &str) -> Vec<Value> {
        let rows = fs::read_to_string(self.root.join(file)).unwrap_or_default();
        rows.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|_| line.into())).collect()
    }

    pub fn why(&self) -> Option<Why> {
        paused(&self.store.conn).unwrap().get(&self.session).map(|pause| pause.why)
    }

    pub fn hears(&self) -> Receiver<Did> {
        let ((tell, told), homes, agent, session) = (channel(), self.homes.clone(), self.agent, self.session.clone());
        std::thread::spawn(move || {
            drop(listen(&homes, agent, &session, &mut |did| did.is_none_or(|(did, _)| tell.send(did).is_ok())))
        });
        told
    }

    pub fn hears_of<T>(&mut self, what: &str, page: &Receiver<Did>, look: impl Fn(Did) -> Option<T>) -> Is<T> {
        self.until(what, |_, _| page.try_iter().find_map(&look))
    }

    pub fn turn(&mut self) -> Is<String> {
        let page = self.hears();
        self.hears_of("it names no turn", &page, |did| if let Did::Turn(turn) = did { Some(turn) } else { None })
    }

    pub fn question(&mut self) -> Is<Permission> {
        let page = self.hears();
        self.hears_of("it does not ask", &page, |did| if let Did::Wants(asked) = did { Some(asked) } else { None })
    }

    pub fn stops(&mut self) -> Is {
        let turn = self.turn()?;
        stop(&self.store, &self.homes, &self.session, &turn)?;
        self.rests()
    }

    /// So that one check has nothing to do with the next.
    pub fn clears(&mut self) {
        if self.session.is_empty() {
            return;
        }
        self.opens_editor();
        for file in ["decided", "with"] {
            let _ = fs::remove_file(self.root.join(file));
        }
        self.store.conn.execute("DELETE FROM follow_up", []).unwrap();
        if self.live().is_some_and(|live| live.busy != Some(false)) {
            let _ = self.stops();
        }
        end_ours();
        self.reads();
        let _ = go_on(&self.store, &self.session);
        self.store.conn.execute_batch("DELETE FROM follow_up; UPDATE turn SET paused = NULL, why = NULL, until = NULL, go_on = NULL, said = NULL").unwrap();
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if let Some(editor) = &mut self.editor {
            let _ = editor.kill();
            let _ = editor.wait();
        }
        servers::remove(&self.root.join("opencode")); // Its server ends with the folder.
    }
}
