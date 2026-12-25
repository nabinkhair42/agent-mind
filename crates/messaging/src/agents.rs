//! What each agent's own command line offers for listing sessions, handing them a message and starting one.

use crate::{Agent, AgentState, Blocked, FollowUps, LiveSession, Res};
use agentmind::ingest;
use agentmind::models::{self, Choice, Model, is_id};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};

/// In the reason for a missing session id when the task runs all the same, so nobody starts it twice.
pub const RUNNING: &str = "The task is running, so do not start it again.";

const QUICK: Duration = Duration::from_secs(10);
const SLOW: Duration = Duration::from_secs(30);
const KEPT: Duration = Duration::from_secs(5);
/// How long a list of models is good for. New ones come with an update of the agent, or a few times a year.
const MODELS_KEPT: Duration = Duration::from_secs(10 * 60);
/// To add the mod or take it away.
const CHANGE: Duration = Duration::from_secs(60);
const ADD_ON: &str = "agentmind@agentmind";
/// The first Claude Code whose open sessions load a new add-on by themselves.
const LOADS_ALONE: &str = "2.1.339";
/// The first Claude Code that tells the mod whether its session is idle. The mod's plugin.json and README name it too.
pub const CLAUDE_NEEDED: &str = "2.1.333";

pub fn claude_sessions(data: &Path) -> Res<Vec<LiveSession>> {
    let rows = claude_rows(&[]).or_else(|e| if e.is::<NotFound>() { Ok(Vec::new()) } else { Err(e) })?;
    let mut found = rows.iter().filter_map(claude_session).collect::<Vec<_>>();
    for session in &mut found {
        session.can_send = crate::plugin_alive(data, &session.session);
        session.blocked = match session.can_send {
            true => None,
            false => Some(no_plugin()),
        };
    }
    Ok(found)
}

/// Those of Claude Code's own commands that only give the agent something to do. Many others open a dialog in the terminal,
/// or change what the agent may do.
const BUILT_IN: [&str; 6] = ["compact", "code-review", "review", "security-review", "simplify", "init"];

/// What the mod in the session wrote down from Claude Code's own list. An older mod writes none, and cannot run any.
pub fn claude_commands(data: &Path, session: &str) -> Vec<crate::Command> {
    let listed = std::fs::read(crate::signal(data, session, "commands")).ok().filter(|_| crate::plugin_alive(data, session));
    let listed: Vec<Value> = listed.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let offered = |row: &&Value| row["source"] != "builtin" || row["name"].as_str().is_some_and(|name| BUILT_IN.contains(&name));
    let command = |row: &Value| Some(crate::Command { name: row["name"].as_str()?.into(), about: row["description"].as_str().unwrap_or_default().into() });
    listed.iter().filter(offered).filter_map(command).collect()
}

/// Codex keeps its own queue per session and starts the message when the current turn ends. The process
/// that has the session open does the writing, so there is never a second writer.
// shortcut: other users of this computer can see the text in the process list for a moment, switch to
// the app server's thread/queue/add when it is no longer experimental.
pub fn send(session: &LiveSession, text: &str) -> Res<()> {
    // One argument, so text that starts with a dash is not read as an option.
    run("codex", &["queue", "--thread", &session.session, &format!("--message={text}")], None, SLOW)?.checked()?;
    Ok(())
}

type Last<T> = Mutex<Option<(Instant, T)>>;
/// What each agent's program said. Its own lock for each, because one may take long to answer.
static STATES: Mutex<BTreeMap<&str, Arc<Last<AgentState>>>> = Mutex::new(BTreeMap::new());
/// Why Claude Code's sessions without a mod have none.
static NO_MOD: Last<Blocked> = Mutex::new(None);

/// Which version is here, and whether follow-ups can reach it. `restart` says that an open session cannot take them.
/// Takes up to 10 seconds, so the answer is kept for a moment: a window that comes to the front asks each time.
pub fn agent(agent: Agent, restart: bool) -> AgentState {
    let last = STATES.lock().unwrap_or_else(|e| e.into_inner()).entry(agent.name()).or_default().clone();
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_none_or(|(at, _)| at.elapsed() > KEPT) {
        *last = None;
        let state = ask_agent(agent).unwrap_or_else(|e| if e.is::<NotFound>() { AgentState::NotFound } else { AgentState::Failed(e.to_string()) });
        *last = Some((Instant::now(), state));
    }
    match last.as_ref().unwrap().1.clone() {
        AgentState::Found { version, follow_ups: FollowUps::Ready } if restart => AgentState::Found { version, follow_ups: FollowUps::RestartNeeded },
        state => state,
    }
}

fn ask_agent(agent: Agent) -> Res<AgentState> {
    if matches!(agent, Agent::Antigravity | Agent::Kiro) {
        // Nothing says how to ask Antigravity for its version, `kiro` opens an editor, and their sessions are only read.
        return Ok(AgentState::NotFound);
    }
    let printed = run(agent.name(), &["--version"], None, QUICK)?.checked()?;
    let version = printed.split_whitespace().find(|word| word.starts_with(|c: char| c.is_ascii_digit())).unwrap_or_default().to_string();
    let follow_ups = match agent {
        // Such a Claude Code does not load the mod, or loads it and never says when the session is idle.
        Agent::Claude if older(&version, CLAUDE_NEEDED) => FollowUps::UpdateNeeded,
        Agent::Claude => claude_mod()?,
        // They need no preparation. Which of their sessions take follow-ups is known for each session.
        _ => FollowUps::Ready,
    };
    Ok(AgentState::Found { version, follow_ups })
}

/// False when one of the two cannot be read.
fn older(version: &str, needed: &str) -> bool {
    let parts = |version: &str| version.split('-').next()?.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>();
    parts(version).zip(parts(needed)).is_some_and(|(version, needed)| version < needed)
}

/// Whether Claude Code has the AgentMind mod, which its follow-ups need.
fn claude_mod() -> Res<FollowUps> {
    mod_in(&run("claude", &["plugin", "list", "--json"], None, QUICK)?.checked()?)
}

fn mod_in(listed: &str) -> Res<FollowUps> {
    let plugins: Vec<Value> = serde_json::from_str(listed).map_err(|_| "Claude Code did not list its plugins in a form AgentMind can read.")?;
    Ok(match plugins.iter().find(|p| p["id"] == ADD_ON) {
        Some(plugin) if plugin["enabled"] == true => FollowUps::Ready,
        Some(_) => FollowUps::ModOff,
        None => FollowUps::ModMissing,
    })
}

/// Whether the open sessions of this Claude Code start a new add-on by themselves. Before, a person has to say so in each.
pub fn loads_alone(version: &str) -> bool {
    !older(version, LOADS_ALONE)
}

/// Adds the mod to Claude Code, or switches it on. Changes the person's settings, so only after their click. `place` is the
/// folder of the mod and the `agentmind` program, which Claude Code remembers. Doing it twice changes nothing.
pub fn add_mod(place: Option<(&Path, &Path)>) -> Res<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let done = match claude_mod()? {
        FollowUps::ModOff => change(&["enable", ADD_ON]),
        FollowUps::ModMissing => {
            let paths = place.and_then(|(folder, program)| Some((folder.to_str()?, program.to_str()?)));
            let (folder, program) = paths.ok_or("AgentMind cannot find its add-on. Install AgentMind on this computer first, then try again.")?;
            change(&["install", "agentmind", "--marketplace", folder, "--config", &format!("program={program}")])
        }
        _ => Ok(()),
    };
    forget();
    done
}

/// Takes the mod away again, with everything that `add_mod` wrote into Claude Code's settings.
pub fn remove_mod() -> Res<()> {
    let done = change(&["uninstall", ADD_ON]).and_then(|_| change(&["marketplace", "remove", "agentmind"]));
    forget();
    done
}

fn change(args: &[&str]) -> Res<()> {
    run("claude", &[&["plugin"], args].concat(), None, CHANGE)?.checked().map(drop)
}

/// What Claude Code said about the mod before is no longer true.
fn forget() {
    STATES.lock().unwrap_or_else(|e| e.into_inner()).remove(Agent::Claude.name());
    *NO_MOD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Why no plugin answers in an open session. Remembered for half a minute, because the dashboard asks for the live
/// sessions every few seconds.
fn no_plugin() -> Blocked {
    let mut last = NO_MOD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, why)) = *last
        && at.elapsed() < Duration::from_secs(30)
    {
        return why;
    }
    let why = match ask_agent(Agent::Claude) {
        Ok(AgentState::Found { follow_ups: FollowUps::UpdateNeeded, .. }) => Blocked::UpdateClaude,
        Ok(AgentState::Found { follow_ups: FollowUps::Ready, version }) if loads_alone(&version) => Blocked::Starting,
        Ok(AgentState::Found { follow_ups: FollowUps::Ready, .. }) => Blocked::RestartSession,
        Ok(AgentState::Found { follow_ups: FollowUps::ModOff, .. }) => Blocked::ModOff,
        Ok(AgentState::Found { follow_ups: FollowUps::ModMissing, .. }) => Blocked::InstallPlugin,
        // It may be there, so nobody is told to add it.
        _ => Blocked::NoAnswer,
    };
    *last = Some((Instant::now(), why));
    why
}

/// The models an agent offers for a new task, in its own order. Empty when it cannot start tasks from here, or offers none.
/// Starts the agent's program without a session or a request to a model, which takes one to three seconds.
pub fn models(agent: Agent) -> Res<Vec<Model>> {
    type Last = Mutex<Option<(Instant, Vec<Model>)>>;
    static LAST: [Last; 2] = [Mutex::new(None), Mutex::new(None)];
    let last = match agent {
        Agent::Claude => &LAST[0],
        Agent::Codex => &LAST[1],
        _ => return Ok(Vec::new()),
    };
    // Held while the program answers, so that nobody starts a second one.
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, models)) = &*last
        && at.elapsed() < MODELS_KEPT
    {
        return Ok(models.clone());
    }
    let models = if agent == Agent::Claude { claude_models()? } else { codex_models()? };
    *last = Some((Instant::now(), models.clone()));
    Ok(models)
}

/// What the Agent SDK calls `supportedModels()`. In safe mode nothing of the person's own runs: no hooks, plugins or MCP
/// servers.
fn claude_models() -> Res<Vec<Model>> {
    let args = ["--safe-mode", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence"];
    let question = json!({"type": "control_request", "request_id": "models", "request": {"subtype": "initialize"}});
    let answer = ask("claude", &args, &[question], |row| row["type"] == "control_response")?;
    let listed = answer["response"]["response"]["models"].as_array().ok_or("Claude Code did not list its models in a form AgentMind can read.")?;
    let mut found: Vec<Model> = Vec::new();
    // `default` is what it does without a choice.
    for model in listed.iter().filter(|model| model["value"] != "default") {
        let Some(id) = model["value"].as_str().filter(|id| is_id(id)) else { continue };
        // An alias says which model it stands for today. Two can stand for the same one, such as `opusplan` and `opus`.
        let name = model["resolvedModel"].as_str().filter(|id| id.starts_with("claude-") && is_id(id)).map(models::name);
        let name = name.filter(|name| found.iter().all(|other| other.name != *name));
        let name = name.unwrap_or_else(|| model["displayName"].as_str().unwrap_or(id).into());
        found.push(Model { id: id.into(), name, efforts: ids(&model["supportedEffortLevels"], |effort| effort), effort: None });
    }
    Ok(found)
}

/// `model/list` of the app server: the models of Codex's own picker.
fn codex_models() -> Res<Vec<Model>> {
    let questions = [
        json!({"id": 0, "method": "initialize", "params": {"clientInfo": {"name": "agentmind", "version": env!("CARGO_PKG_VERSION")}}}),
        json!({"method": "initialized"}),
        json!({"id": 1, "method": "model/list", "params": {}}),
    ];
    let answer = ask("codex", &["app-server"], &questions, |row| row["id"] == 1 && row["method"].is_null())?;
    if let Some(why) = answer["error"]["message"].as_str() {
        return Err(format!("Codex did not list its models: {why}").into());
    }
    let listed = answer["result"]["data"].as_array().ok_or("Codex did not list its models in a form AgentMind can read.")?;
    let shown = listed.iter().filter(|model| model["hidden"] != true);
    let found = shown.filter_map(|model| {
        let id = model["model"].as_str().filter(|id| is_id(id))?;
        let effort = model["defaultReasoningEffort"].as_str().filter(|effort| is_id(effort)).map(String::from);
        // Named by the same rule as the model of a session, not as `displayName`, so that both read the same.
        Some(Model { id: id.into(), name: models::name(id), efforts: ids(&model["supportedReasoningEfforts"], |effort| &effort["reasoningEffort"]), effort })
    });
    Ok(found.collect())
}

fn ids(list: &Value, id: fn(&Value) -> &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|item| id(item).as_str()).filter(|id| is_id(id)).map(String::from).collect()
}

/// Writes one row of JSON for each question to a program, and returns the first row it prints that is the answer.
fn ask(program: &str, args: &[&str], questions: &[Value], answer: impl Fn(&Value) -> bool) -> Res<Value> {
    let mut child = launch(program, &|command| {
        // Not in a project, whose settings the program could read.
        command.args(args).current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        Ok(())
    })?;
    let deadline = Instant::now() + QUICK;
    let mut stdin = child.stdin.take();
    let rows: String = questions.iter().map(|question| format!("{question}\n")).collect();
    // It can have ended already. Then it prints nothing either.
    let _ = stdin.as_mut().map(|stdin| stdin.write_all(rows.as_bytes()));
    let (printed, mut bytes) = (read(child.stdout.take()), Vec::new());
    let found = loop {
        match printed.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(chunk) if Instant::now() < deadline => bytes.extend(chunk),
            Ok(_) | Err(RecvTimeoutError::Timeout) => break Err(format!("{program} did not list its models in time. Try again in a moment.")),
            Err(RecvTimeoutError::Disconnected) => break Err(format!("{program} did not list its models. Update it, then try again.")),
        }
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1);
        let rows: Vec<u8> = bytes.drain(..whole).collect();
        if let Some(row) = rows.split(|b| *b == b'\n').filter_map(|row| serde_json::from_slice(row).ok()).find(&answer) {
            break Ok(row);
        }
    };
    // Without input both end by themselves, also the program behind a script from npm, which a kill would not reach.
    drop(stdin);
    std::thread::spawn(move || {
        let deadline = Instant::now() + QUICK;
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    Ok(found?)
}

/// Uses a background session: Claude Code itself keeps it running after AgentMind closes. When it needs a
/// permission it waits, and `claude attach` answers it.
/// `from` is the session that the new one goes on from, as a copy.
pub fn start_claude(folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    if !run("claude", &["auth", "status"], None, QUICK)?.ok {
        return Err("Claude Code is not signed in on this computer. Run claude there and sign in.".into());
    }
    let mut args = vec!["--bg"];
    if let Some(session) = from {
        args.extend(["--resume", session, "--fork-session"]);
    }
    // Everything after `--` is the prompt, even if it looks like an option.
    let chosen = [("model", &choice.model), ("effort", &choice.effort)];
    let chosen: Vec<String> = chosen.iter().filter_map(|(option, id)| Some(format!("--{option}={}", id.as_ref()?))).collect();
    args.extend(chosen.iter().map(String::as_str));
    args.extend(["--", text]);
    let printed = run("claude", &args, Some(folder), SLOW)?.checked()?;
    let short = printed.split("backgrounded · ").nth(1).and_then(|rest| rest.split_whitespace().next()).unwrap_or_default();
    let deadline = Instant::now() + SLOW;
    while !short.is_empty() && Instant::now() < deadline {
        let rows = claude_rows(&["--all"]).unwrap_or_default();
        if let Some(id) = rows.iter().find(|row| row["id"] == short).and_then(|row| row["sessionId"].as_str()) {
            return Ok(id.into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!("{RUNNING} Claude Code did not say which session it is; run claude agents on that computer to find it.").into())
}

pub const OPENCODE_OFF: &str = "OpenCode's background server does not start on this computer. Open OpenCode here, then send this again.";

/// OpenCode's window starts the same server, and uses this one when it is opened later.
pub fn start_opencode() -> Res<()> {
    if run("opencode", &["service", "start"], None, QUICK)?.ok { Ok(()) } else { Err(OPENCODE_OFF.into()) }
}

/// Codex never asks for a permission in this mode: what the sandbox does not allow fails and the agent carries on.
// shortcut: Codex's default here is a read-only sandbox unless the user's config.toml says otherwise, offer
// workspace-write when the user can choose it on that computer.
pub fn start_codex(folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    if !run("codex", &["login", "status"], None, QUICK)?.ok {
        return Err("Codex is not signed in on this computer. Run codex login there.".into());
    }
    // A file and not a pipe, because Codex keeps printing after AgentMind has closed.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let log = std::env::temp_dir().join(format!("agentmind-{}-{nanos}.log", std::process::id()));
    let mut options = OpenOptions::new();
    options.append(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let id = options.open(&log).map_err(Into::into).and_then(|file| codex_thread(folder, from, text, choice, &log, file));
    let _ = std::fs::remove_file(&log); // It holds the agent's answers; Codex can still write to it once removed.
    id
}

fn codex_thread(folder: &Path, from: Option<&str>, text: &str, choice: &Choice, log: &Path, file: File) -> Res<String> {
    let (out, err) = (file.try_clone()?, file);
    let mut child = launch("codex", &|command| {
        command.args(["exec", "--json"]);
        if let Some(model) = &choice.model {
            command.arg(format!("--model={model}"));
        }
        if let Some(effort) = &choice.effort {
            // Codex has no option for it. In quotes it stays a text, and an id has none of its own.
            command.args(["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
        }
        command.args(from.iter().flat_map(|session| ["fork", *session])).arg("-");
        command.current_dir(folder).stdin(Stdio::piped());
        command.stdout(out.try_clone()?).stderr(err.try_clone()?);
        Ok(())
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let text = text.to_string();
        std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    }
    let deadline = Instant::now() + SLOW;
    loop {
        let ended = child.try_wait()?.is_some();
        // Lossy, because a message from Windows itself is not UTF-8.
        let printed = String::from_utf8_lossy(&std::fs::read(log)?).into_owned();
        if let Some(id) = thread_id(&printed) {
            std::thread::spawn(move || child.wait()); // Collects the process when it ends.
            return Ok(id);
        }
        if ended {
            return Err(format!("Codex could not start the task: {}", printed.trim()).into());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Codex did not start the task in time.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn thread_id(printed: &str) -> Option<String> {
    printed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| row["type"] == "thread.started")
        .and_then(|row| Some(row["thread_id"].as_str()?.to_string()))
}

/// `claude agents --json` is the documented way to see sessions from outside Claude Code.
fn claude_rows(extra: &[&str]) -> Res<Vec<Value>> {
    Ok(serde_json::from_str(&run("claude", &[&["agents", "--json"], extra].concat(), None, QUICK)?.out)?)
}

fn claude_session(row: &Value) -> Option<LiveSession> {
    row["pid"].as_u64()?; // Without a pid it is a background session that is not running.
    Some(LiveSession {
        agent: Agent::Claude,
        session: row["sessionId"].as_str()?.into(),
        cwd: row["cwd"].as_str().unwrap_or_default().into(),
        busy: match (row["state"].as_str(), row["status"].as_str()) {
            (Some("working"), _) | (_, Some("busy" | "waiting")) => Some(true),
            (_, Some("idle")) => Some(false),
            _ => None,
        },
        started_at: row["startedAt"].as_i64().map(|ms| ms / 1000),
        needs_you: needs_you(row),
        can_send: false,
        blocked: Some(Blocked::InstallPlugin),
        joins: false,
    })
}

/// `waitingFor` names an open prompt. Without it, `blocked` still means the user has to act.
fn needs_you(row: &Value) -> Option<String> {
    Some(match row["waitingFor"].as_str() {
        Some("permission prompt") => "It needs your permission to continue.".into(),
        Some("input needed") => "It asked you a question.".into(),
        Some("sandbox request") => "It needs your permission to leave the sandbox.".into(),
        Some("worker request") => "One of its helper agents needs your answer.".into(),
        Some("goal proposal") => "It proposed a goal for you to approve.".into(),
        Some("dialog open") => "A dialog is open and waits for your answer.".into(),
        Some(other) => format!("It is waiting for you: {other}."),
        None if row["status"] == "waiting" || row["state"] == "blocked" => "It needs you before it can continue.".into(),
        None => return None,
    })
}

/// Codex holds a lock on `thread-writer-locks/<session>.lock` for as long as a session is open.
// shortcut: that folder is not documented, use a session list command when Codex has one.
pub fn codex_sessions(home: &Path) -> Vec<LiveSession> {
    let locks = home.join("thread-writer-locks");
    let open: Vec<String> = std::fs::read_dir(&locks)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_locked(&entry.path()))
        .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".lock")?.to_string()))
        .filter(|id| id.len() == 36) // Not `.coordination.lock`.
        .collect();
    if open.is_empty() {
        return Vec::new(); // Skips listing every transcript.
    }
    let rollouts = ingest::transcripts(&[(Agent::Codex, home)]);
    open.into_iter()
        .map(|id| {
            let rollout = rollouts.iter().find(|(_, path)| path.to_string_lossy().contains(&format!("{id}.jsonl")));
            let meta = rollout.and_then(|(_, path)| first_row(path)).unwrap_or_default();
            // Only the terminal app is known to start a queued message by itself when it is idle.
            let terminal = meta["payload"]["source"] == "cli";
            LiveSession {
                agent: Agent::Codex,
                cwd: meta["payload"]["cwd"].as_str().unwrap_or_default().into(),
                busy: None,
                started_at: None,
                needs_you: None,
                can_send: terminal,
                blocked: (!terminal).then_some(Blocked::TerminalOnly),
                joins: false,
                session: id,
            }
        })
        .collect()
}

/// A crash leaves the file behind without its lock, so the file alone proves nothing.
fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

fn first_row(path: &Path) -> Option<Value> {
    let mut line = String::new();
    ingest::open(path, 0).ok()?.read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

struct Output {
    program: String,
    ok: bool,
    out: String,
    err: String,
}

impl Output {
    fn checked(self) -> Res<String> {
        if self.ok { Ok(self.out) } else { Err(format!("{} refused: {}", self.program, self.err.trim()).into()) }
    }
}

fn run(program: &str, args: &[&str], folder: Option<&Path>, limit: Duration) -> Res<Output> {
    let mut child = launch(program, &|command| {
        command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
        Ok(())
    })?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            // Only what changes something gets the longer time.
            let next = if limit == SLOW { ", so this may have arrived. Check before you try again." } else { ". Try again in a moment." };
            return Err(format!("{program} did not answer in time{next}").into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    Ok(Output { program: program.into(), ok: status.success(), out: collect(out), err: collect(err) })
}

fn read(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut buffer = [0; 8192];
        while let Ok(n @ 1..) = pipe.read(&mut buffer) {
            if tx.send(buffer[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    rx
}

/// A service the command started can keep the pipe open after the command has ended, so stop after a second.
fn collect(pipe: Receiver<Vec<u8>>) -> String {
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = Vec::new();
    while let Ok(chunk) = pipe.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        bytes.extend(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[derive(Debug)]
struct NotFound(String);

impl std::error::Error for NotFound {}

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "The {} command was not found on this computer.", self.0)
    }
}

type Setup<'a> = &'a dyn Fn(&mut Command) -> std::io::Result<()>;

fn launch(program: &str, setup: Setup) -> Res<Child> {
    find(program, setup).map_err(|e| match e.kind() {
        ErrorKind::NotFound => NotFound(program.into()).into(),
        _ => format!("Could not run {program}: {e}").into(),
    })
}

/// An app opened from the Dock or a launcher does not get the PATH from the user's shell, so ask the shell.
#[cfg(unix)]
fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    static SHELL_PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let mut command = Command::new(program);
    setup(&mut command)?;
    // Its own group, so stopping AgentMind from a terminal stops neither a task nor a message on its way.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    if SHELL_PATH.get().is_none() {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        // A shell that hangs is asked again next time; any other answer is kept.
        match ingest::output(Command::new(shell).args(["-ilc", "printf '\\n%s' \"$PATH\""]), QUICK) {
            Err(e) if e.kind() == ErrorKind::TimedOut => return Err(e),
            out => {
                let path = out.ok().and_then(|o| Some(String::from_utf8_lossy(&o.stdout).lines().last()?.to_string()));
                let _ = SHELL_PATH.set(path.unwrap_or_default());
            }
        }
    }
    command.env("PATH", SHELL_PATH.get().unwrap()).spawn()
}

/// npm installs an agent as a `.cmd` file. That goes through cmd.exe, which refuses line breaks, cuts long text and
/// runs a `node.exe` that lies in the project, so start what the file would start.
#[cfg(windows)]
fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    let spawn = |mut command: Command| {
        setup(&mut command)?;
        command.creation_flags(0x0800_0200).spawn() // CREATE_NO_WINDOW and CREATE_NEW_PROCESS_GROUP
    };
    match spawn(Command::new(program)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let shim = std::env::split_paths(&path).map(|dir| dir.join(format!("{program}.cmd"))).find(|file| file.is_file());
    let shim = shim.ok_or(ErrorKind::NotFound)?;
    let target = shim_target(&String::from_utf8_lossy(&std::fs::read(&shim)?)).map(|target| shim.with_file_name("").join(target));
    let target = target.filter(|target| target.is_file()).ok_or_else(|| {
        std::io::Error::other(format!("{} does not start it the way npm does. Install it again.", shim.display()))
    })?;
    if target.extension().is_some_and(|end| end == "exe") {
        return spawn(Command::new(target));
    }
    let own = shim.with_file_name("node.exe"); // Node unpacked by hand has npm's files beside it.
    let mut node = Command::new(if own.is_file() { own } else { "node".into() });
    node.arg(target);
    spawn(node)
}

/// The last program that a script made by npm or pnpm names beside itself is the one it starts.
#[cfg(any(windows, test))]
fn shim_target(script: &str) -> Option<&str> {
    let mut beside = script.split('"').filter_map(|part| part.strip_prefix(r"%dp0%\").or(part.strip_prefix(r"%~dp0\")));
    beside.next_back().filter(|target| target.ends_with(".js") || target.ends_with(".exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mod_is_on_off_or_missing() {
        assert_eq!(mod_in(r#"[{"id":"agentmind@agentmind","enabled":true}]"#).unwrap(), FollowUps::Ready);
        assert_eq!(mod_in(r#"[{"id":"agentmind@agentmind","enabled":false}]"#).unwrap(), FollowUps::ModOff);
        assert_eq!(mod_in(r#"[{"id":"another@one","enabled":true}]"#).unwrap(), FollowUps::ModMissing);
        assert!(mod_in("not a list").is_err());
    }

    #[test]
    fn claude_listing_keeps_running_sessions_and_reads_busy() {
        let rows: Vec<Value> = serde_json::from_str(
            r#"[{"pid":1,"sessionId":"a","cwd":"/w","kind":"interactive","status":"idle","startedAt":1798091000500},
                {"pid":2,"sessionId":"b","cwd":"/w","kind":"interactive","status":"busy"},
                {"pid":3,"sessionId":"c","cwd":"/w","kind":"interactive","status":"waiting","waitingFor":"permission prompt"},
                {"pid":4,"sessionId":"d","cwd":"/w","kind":"background","state":"working","status":"idle"},
                {"pid":5,"sessionId":"e","cwd":"/w","kind":"interactive"},
                {"sessionId":"f","cwd":"/w","kind":"background","state":"blocked"}]"#,
        )
        .unwrap();
        let got: Vec<_> = rows.iter().filter_map(claude_session).map(|s| (s.session, s.busy, s.can_send)).collect();
        let want = [("a", Some(false)), ("b", Some(true)), ("c", Some(true)), ("d", Some(true)), ("e", None)];
        assert_eq!(got, want.map(|(id, busy)| (id.to_string(), busy, false)));
        assert_eq!(claude_session(&rows[0]).unwrap().started_at, Some(1798091000));
        assert_eq!(needs_you(&rows[2]).unwrap(), "It needs your permission to continue.");
        assert_eq!(needs_you(&rows[0]), None);
    }

    #[test]
    fn a_claude_code_that_is_too_old_is_noticed() {
        for old in ["2.1.332", "2.1.99", "2.0.400", "1.9.999", "2.1.332-beta.1"] {
            assert!(older(old, CLAUDE_NEEDED), "{old}");
        }
        for new in ["2.1.333", "2.1.1000", "2.2.0-beta.1", "3.0.0", "", "what?"] {
            assert!(!older(new, CLAUDE_NEEDED), "{new}");
        }
        assert!(include_str!("../claude-mod/.claude-plugin/plugin.json").contains(&format!(r#""claude-code": ">={CLAUDE_NEEDED}""#)));
        assert!(include_str!("../claude-mod/README.md").contains(&format!("needs Claude Code {CLAUDE_NEEDED} or later")));
    }

    #[test]
    fn a_script_made_by_npm_names_what_it_starts() {
        let npm = r#"IF EXIST "%dp0%\node.exe" ( SET "_prog=%dp0%\node.exe" ) ELSE ( SET "_prog=node" )
endLocal & "%_prog%"  "%dp0%\node_modules\@openai\codex\bin\codex.js" %*"#;
        assert_eq!(shim_target(npm), Some(r"node_modules\@openai\codex\bin\codex.js"));
        let pnpm = r#"@IF EXIST "%~dp0\node.exe" ( "%~dp0\node.exe" "%~dp0\5\codex.js" %* ) ELSE ( node "%~dp0\5\codex.js" %* )"#;
        assert_eq!(shim_target(pnpm), Some(r"5\codex.js"));
        assert_eq!(shim_target(r#"@"%~dp0\..\codex.cmd" %*"#), None);
    }

    #[test]
    fn codex_sessions_are_the_locked_ones() {
        let home = std::env::temp_dir().join(format!("agentmind-codex-{}", std::process::id()));
        let (locks, day) = (home.join("thread-writer-locks"), home.join("sessions/2026/01/02"));
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::create_dir_all(&day).unwrap();
        let id = |n: u8| format!("00000000-0000-7000-8000-00000000000{n}");
        let mut held = Vec::new();
        for (n, source) in [(1, "cli"), (2, "vscode"), (3, "cli")] {
            let row = format!(r#"{{"type":"session_meta","payload":{{"cwd":"/w{n}","source":"{source}"}}}}"#);
            let file = day.join(format!("rollout-2026-01-02T03-04-05-{}.jsonl", id(n)));
            if n == 1 {
                // Codex keeps an old transcript compressed until something is added to it.
                let packed = ruzstd::encoding::compress_to_vec((row + "\n").as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
                std::fs::write(file.with_extension("jsonl.zst"), packed).unwrap();
            } else {
                std::fs::write(file, row + "\n").unwrap();
            }
            let lock = File::create(locks.join(format!("{}.lock", id(n)))).unwrap();
            if n != 3 {
                lock.lock().unwrap();
                held.push(lock);
            }
        }
        let mut got: Vec<_> = codex_sessions(&home).into_iter().map(|s| (s.session, s.cwd, s.can_send)).collect();
        got.sort();
        drop(held);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(got, [(id(1), "/w1".into(), true), (id(2), "/w2".into(), false)]);
    }
}
