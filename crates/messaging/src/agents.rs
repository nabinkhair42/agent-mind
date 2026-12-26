//! What each agent's own command line offers for listing sessions, handing them a message and starting one.

use crate::claude::{self, MODE};
use crate::{Agent, AgentState, Blocked, FollowUps, Homes, LiveSession, Res};
use crate::{acp, codex, delivery, free};
use agentmind::models::{self, Choice, Model, is_id};
use agentmind::store::held;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};

/// In the reason for a missing session id when the task runs all the same, so nobody starts it twice.
pub const RUNNING: &str = "The task is running, so do not start it again.";

pub(crate) const QUICK: Duration = Duration::from_secs(10);
pub(crate) const SLOW: Duration = Duration::from_secs(30);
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
        // Written by the first mod that asks for something new while a turn runs.
        session.joins = session.can_send && std::fs::read(crate::signal(data, &session.session, "alive")).is_ok_and(|says| says.starts_with(b"joins"));
        session.blocked = match session.can_send {
            true => None,
            false => Some(no_plugin()),
        };
    }
    Ok(found)
}

/// Those of Claude Code's own commands that only give the agent something to do. Many others open a dialog in the terminal,
/// or change what the agent may do.
pub(crate) const BUILT_IN: [&str; 6] = ["compact", "code-review", "review", "security-review", "simplify", "init"];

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
/// Held while the mod is added or moved, so that two changes never mix.
static CHANGING: Mutex<()> = Mutex::new(());

/// Which version is here, and whether follow-ups can reach it. `restart` says that an open session cannot take them.
/// Takes up to 10 seconds, so the answer is kept for a moment: a window that comes to the front asks each time.
pub fn agent(agent: Agent, restart: bool) -> AgentState {
    let last = STATES.lock().unwrap_or_else(|e| e.into_inner()).entry(agent.name()).or_default().clone();
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_none_or(|(at, _)| at.elapsed() > KEPT) {
        #[cfg(unix)]
        if matches!(last.take(), Some((_, AgentState::NotFound))) {
            // It may have been installed since, into a folder that the shell only names now.
            SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(at, _)| at.elapsed() > KEPT);
        }
        *last = None;
        let state = ask_agent(agent).unwrap_or_else(|e| if e.is::<NotFound>() { AgentState::NotFound } else { AgentState::Failed(e.to_string()) });
        *last = Some((Instant::now(), state));
    }
    match last.as_ref().expect("it was just set").1.clone() {
        AgentState::Found { version, follow_ups: FollowUps::Ready } if restart => AgentState::Found { version, follow_ups: FollowUps::RestartNeeded },
        state => state,
    }
}

/// Whether the program of an agent is here. Kept for some minutes: every look at a missing one asks the person's shell.
pub fn is_here(agent: Agent) -> bool {
    static LAST: Mutex<BTreeMap<&str, (Instant, bool)>> = Mutex::new(BTreeMap::new());
    if let Some((at, here)) = held(&LAST).get(agent.name())
        && at.elapsed() < Duration::from_secs(5 * 60)
    {
        return *here;
    }
    let here = matches!(self::agent(agent, false), AgentState::Found { .. });
    held(&LAST).insert(agent.name(), (Instant::now(), here));
    here
}

fn ask_agent(agent: Agent) -> Res<AgentState> {
    // The programs of some have another name: `kiro` and `cursor` open an editor.
    let printed = acp::version(agent).unwrap_or_else(|| run(agent.name(), &["--version"], None, QUICK)?.checked())?;
    let version = printed.split_whitespace().map(|word| word.trim_start_matches('v')).find(|word| word.starts_with(|c: char| c.is_ascii_digit()));
    let version = version.unwrap_or_default().trim_end_matches(['.', ',']).to_string();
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
pub fn older(version: &str, needed: &str) -> bool {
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
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let done = match claude_mod()? {
        FollowUps::ModOff => change(&["enable", ADD_ON]),
        FollowUps::ModMissing => {
            let (folder, program) = place.ok_or("AgentMind cannot find its add-on. Install AgentMind on this computer first, then try again.")?;
            install(folder, program)
        }
        _ => Ok(()),
    };
    forget();
    done
}

/// Moves a mod that the person added before to this AgentMind, when Claude Code still has the one of an AgentMind elsewhere,
/// whose folder may be gone, or an older one. Never adds it for someone who does not have it, and leaves one that is off.
pub fn move_mod(data: &Path, folder: &Path, program: &Path) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let list = |args: &[&str]| run("claude", &[&["plugin"], args, &["list", "--json"]].concat(), None, QUICK)?.checked();
    let plugins: Vec<Value> = serde_json::from_str(&list(&[])?)?;
    // Between taking it out and adding it again AgentMind can end, and then the next one goes on here.
    let moves = data.join("claude-mod-moves");
    if moves.exists() && !plugins.iter().any(|p| p["id"] == ADD_ON) {
        let done = install(folder, program).and_then(|_| Ok(std::fs::remove_file(moves)?));
        forget();
        return done;
    }
    let Some(plugin) = plugins.iter().find(|p| p["id"] == ADD_ON && p["enabled"] == true) else { return Ok(()) };
    let markets: Vec<Value> = serde_json::from_str(&list(&["marketplace"])?)?;
    // One that does not come from a folder was not added by AgentMind.
    let Some(from) = markets.iter().find(|m| m["name"] == "agentmind").and_then(|m| m["path"].as_str()) else { return Ok(()) };
    let same = Path::new(from).canonicalize().is_ok_and(|from| folder.canonicalize().is_ok_and(|folder| from == folder));
    if same && !older(plugin["version"].as_str().unwrap_or_default(), env!("CARGO_PKG_VERSION")) {
        return Ok(());
    }
    std::fs::write(&moves, "")?;
    // An open session loads the new one only when it saw the old one go, also while it waits for an answer.
    let done = take_out().and_then(|_| {
        delivery::let_go(data);
        install(folder, program)?;
        Ok(std::fs::remove_file(moves)?)
    });
    forget();
    done
}

fn install(folder: &Path, program: &Path) -> Res<()> {
    let paths = folder.to_str().zip(program.to_str());
    let (folder, program) = paths.ok_or("AgentMind lies in a folder whose name Claude Code cannot read.")?;
    change(&["install", "agentmind", "--marketplace", folder, "--config", &format!("program={program}")])
}

fn take_out() -> Res<()> {
    change(&["uninstall", ADD_ON]).and_then(|_| change(&["marketplace", "remove", "agentmind"]))
}

/// Takes the mod away again, with everything that `add_mod` wrote into Claude Code's settings.
pub fn remove_mod() -> Res<()> {
    let done = take_out();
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
/// Starts the agent's program without a request to a model, which takes one to three seconds, and longer for one of ADR 0022.
pub fn models(homes: &Homes, agent: Agent) -> Res<Vec<Model>> {
    type Last = Mutex<Option<(Instant, Vec<Model>)>>;
    static LAST: [Last; 2] = [Mutex::new(None), Mutex::new(None)];
    let last = match agent {
        Agent::Claude => &LAST[0],
        Agent::Codex => &LAST[1],
        _ if acp::speaks(agent) => return acp::models(&homes.data, agent),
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
    let answer = ask("claude", &args, &[question], QUICK, |row| row["type"] == "control_response")?;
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
    let [begin, begun] = client();
    let questions = [begin, begun, json!({"id": 1, "method": "model/list", "params": {}})];
    let answer = ask("codex", &["app-server"], &questions, QUICK, |row| row["id"] == 1 && row["method"].is_null())?;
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

/// What Codex's app server hears first. Only so does it take the turn before which a copy ends.
pub(crate) fn client() -> [Value; 2] {
    let client = json!({"name": "agentmind", "version": env!("CARGO_PKG_VERSION")});
    [json!({"id": 0, "method": "initialize", "params": {"clientInfo": client, "capabilities": {"experimentalApi": true}}}), json!({"method": "initialized"})]
}

/// Writes one row of JSON for each question to a program, and returns the first row it prints that is the answer.
pub(crate) fn ask(program: &str, args: &[&str], questions: &[Value], limit: Duration, answer: impl Fn(&Value) -> bool) -> Res<Value> {
    let mut child = launch(program, &|command| {
        // Not in a project, whose settings the program could read.
        command.args(args).current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        Ok(())
    })?;
    let deadline = Instant::now() + limit;
    let mut stdin = child.stdin.take();
    let rows: String = questions.iter().map(|question| format!("{question}\n")).collect();
    // It can have ended already. Then it prints nothing either.
    let _ = stdin.as_mut().map(|stdin| stdin.write_all(rows.as_bytes()));
    let (printed, mut bytes) = (read(child.stdout.take()), Vec::new());
    let found = loop {
        match printed.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(chunk) if Instant::now() < deadline => bytes.extend(chunk),
            Ok(_) | Err(RecvTimeoutError::Timeout) => break Err(format!("{program} did not answer in time. Try again in a moment.")),
            Err(RecvTimeoutError::Disconnected) => break Err(format!("{program} did not answer. Update it, then try again.")),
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
/// `from` is the session that the new one goes on from, as a copy, and `sender` the teammate who starts it.
pub fn start_claude(data: &Path, folder: &Path, from: Option<&str>, sender: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    signed_in()?;
    // The add-on comes along, so that this session takes follow-ups whether it is installed or not.
    let with_mod = crate::claude::with_mod(data, sender)?;
    let mut args = vec!["--bg"];
    args.extend(with_mod.iter().map(String::as_str));
    if let Some(session) = from {
        args.extend(["--resume", session, "--fork-session"]);
    }
    if let Some(mode) = &choice.mode {
        args.extend([MODE, mode]);
    }
    let chosen = claude_choice(choice);
    args.extend(chosen.iter().map(String::as_str));
    // Everything after `--` is the prompt, even if it looks like an option.
    args.extend(["--", text]);
    let printed = run("claude", &args, Some(folder), SLOW)?.checked()?;
    let short = short(&printed);
    if free::frees(choice) && !short.is_empty() {
        free::note(data, short, true)?; // The rest of its id can stay unknown.
    }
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

/// The options with which Claude Code starts a session, new or not, with a chosen model.
pub(crate) fn claude_choice(choice: &Choice) -> Vec<String> {
    [("model", &choice.model), ("effort", &choice.effort)].iter().filter_map(|(option, id)| Some(format!("--{option}={}", id.as_ref()?))).collect()
}

pub const OPENCODE_OFF: &str = "OpenCode's background server does not start. Open OpenCode, then try again.";

/// OpenCode's window starts the same server, and uses this one when it is opened later.
pub fn start_opencode() -> Res<()> {
    if run("opencode", &["service", "start"], None, QUICK)?.ok { Ok(()) } else { Err(OPENCODE_OFF.into()) }
}

pub(crate) fn signed_in() -> Res<()> {
    if run("claude", &["auth", "status"], None, QUICK)?.ok { Ok(()) } else { Err("Claude Code is not signed in on this computer. Run claude there and sign in.".into()) }
}

/// The first part of the id of a session that Claude Code just started in the background. Empty when it did not say it.
pub(crate) fn short(printed: &str) -> &str {
    printed.split("backgrounded · ").nth(1).and_then(|rest| rest.split_whitespace().next()).unwrap_or_default()
}

/// Codex never asks for a permission in this mode: what the sandbox does not allow fails and the agent carries on.
// shortcut: Codex's default here is a read-only sandbox unless the user's config.toml says otherwise, offer
// workspace-write when the user can choose it on that computer.
pub fn start_codex(folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    codex_exec(from.map(|session| ("fork", session)), folder, text, choice)
}

/// Starts a new session, or does what `with` says to one that is there: `fork` or `resume`. Returns once Codex says which
/// session it is. It runs to its end without AgentMind, also when AgentMind closes.
pub fn codex_exec(with: Option<(&str, &str)>, folder: &Path, text: &str, choice: &Choice) -> Res<String> {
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
    let id = options.open(&log).map_err(Into::into).and_then(|file| codex_thread(with, folder, text, choice, &log, file));
    let _ = std::fs::remove_file(&log); // It holds the agent's answers; Codex can still write to it once removed.
    id
}

fn codex_thread(with: Option<(&str, &str)>, folder: &Path, text: &str, choice: &Choice, log: &Path, file: File) -> Res<String> {
    let (out, err, mode) = (file.try_clone()?, file, choice.mode.as_deref().map(codex::settings).transpose()?);
    let mut child = launch("codex", &|command| {
        command.arg("exec");
        if let Some(("resume", session)) = with {
            // It goes on also where no repository is, as the session did.
            command.args(["resume", "--skip-git-repo-check", session]);
        }
        command.arg("--json");
        if let Some(model) = &choice.model {
            command.arg(format!("--model={model}"));
        }
        if let Some(effort) = &choice.effort {
            // Codex has no option for it. In quotes it stays a text, and an id has none of its own.
            command.args(["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
        }
        if let Some([sandbox, _, asks, reviewer]) = mode {
            // `codex exec resume` has no options for them either, and one that is left out would stay as it was.
            for setting in [format!("sandbox_mode=\"{sandbox}\""), format!("approval_policy=\"{asks}\""), format!("approvals_reviewer=\"{reviewer}\"")] {
                command.args(["-c", &setting]);
            }
        }
        // Only for this run: nothing in the person's settings changes. A string of JSON is one of TOML too.
        if let Some(program) = claude::server() {
            command.args(["-c", &format!("mcp_servers.agentmind.command={}", json!(program)), "-c", "mcp_servers.agentmind.args=[\"mcp\"]"]);
            if let Ok(home) = std::env::var("AGENTMIND_HOME") {
                command.args(["-c", &format!("mcp_servers.agentmind.env.AGENTMIND_HOME={}", json!(home))]);
            }
        }
        if let Some(("fork", session)) = with {
            command.args(["fork", session]);
        }
        command.arg("-").current_dir(folder).stdin(Stdio::piped());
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
            let running = id.clone();
            codex::began(&running, child.id());
            std::thread::spawn(move || {
                let _ = child.wait(); // Collects the process when it ends.
                codex::ended(&running);
            });
            return Ok(id);
        }
        if ended {
            let what = if with.is_some_and(|(what, _)| what == "resume") { "continue this session" } else { "start the task" };
            return Err(format!("Codex could not {what}: {}", printed.trim()).into());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            // What npm installs is a script, and the program behind it can live on.
            return Err("Codex did not start in time, so this may have arrived. Check before you try again.".into());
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
pub(crate) fn claude_rows(extra: &[&str]) -> Res<Vec<Value>> {
    let output = run("claude", &[&["agents", "--json"], extra].concat(), None, QUICK)?;
    if let Some(why) = crate::claude::refused(&output.err).filter(|_| !output.ok) {
        return Err(why.into());
    }
    Ok(serde_json::from_str(&output.checked()?)?)
}

fn claude_session(row: &Value) -> Option<LiveSession> {
    let pid = row["pid"].as_u64()?; // Without a pid it is a background session that is not running.
    claude::note_job(row["sessionId"].as_str()?, (row["kind"] == "background").then_some(pid));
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

pub(crate) struct Output {
    program: String,
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Output {
    pub fn checked(self) -> Res<String> {
        if self.ok { Ok(self.out) } else { Err(format!("{} refused: {}", self.program, self.err.trim()).into()) }
    }
}

pub(crate) fn run(program: &str, args: &[&str], folder: Option<&Path>, limit: Duration) -> Res<Output> {
    run_with(program, args, folder, &[], limit)
}

pub(crate) fn run_with(program: &str, args: &[&str], folder: Option<&Path>, env: &[(&str, &str)], limit: Duration) -> Res<Output> {
    let mut child = launch(program, &|command| {
        command.args(args).envs(env.iter().copied()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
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

pub fn read(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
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
pub(crate) fn collect(pipe: Receiver<Vec<u8>>) -> String {
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = Vec::new();
    while let Ok(chunk) = pipe.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        bytes.extend(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[derive(Debug)]
pub(crate) struct NotFound(String);

impl std::error::Error for NotFound {}

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "The {} command was not found on this computer.", self.0)
    }
}

pub type Setup<'a> = &'a dyn Fn(&mut Command) -> std::io::Result<()>;

pub fn launch(program: &str, setup: Setup) -> Res<Child> {
    find(program, setup).map_err(|e| match e.kind() {
        ErrorKind::NotFound => NotFound(program.into()).into(),
        _ => format!("Could not run {program}: {e}").into(),
    })
}

/// Ends a program of `launch` with everything it started: what npm installs is a script, and the agent behind it would go on.
/// Windows knows only one way to do that, whatever `how` says.
pub(crate) fn end_all(program: u32, how: &str) {
    // `find` gave it a group of its own.
    #[cfg(unix)]
    let mut all = Command::new("/bin/kill");
    #[cfg(unix)]
    all.args([how, "--", &format!("-{program}")]);
    #[cfg(windows)]
    let mut all = Command::new("taskkill");
    #[cfg(windows)]
    let _ = how;
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(all.args(["/T", "/F", "/PID", &program.to_string()]), 0x0800_0000); // CREATE_NO_WINDOW
    let _ = all.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// The PATH of the user's shell, and when it was asked.
#[cfg(unix)]
static SHELL_PATH: Mutex<Option<(Instant, String)>> = Mutex::new(None);

/// An app opened from the Dock or a launcher does not get the PATH from the user's shell, so ask the shell.
#[cfg(unix)]
fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    setup(&mut command)?;
    // Its own group, so stopping AgentMind from a terminal stops neither a task nor a message on its way.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let known = || SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, path)| path.clone());
    let path = if let Some(path) = known() {
        path
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        // A shell that hangs is asked again next time; any other answer is kept.
        match agentmind::ingest::output(Command::new(shell).args(["-ilc", "printf '\\n%s' \"$PATH\""]), QUICK) {
            Err(e) if e.kind() == ErrorKind::TimedOut => return Err(e),
            out => {
                let path = out.ok().and_then(|o| Some(String::from_utf8_lossy(&o.stdout).lines().last()?.to_string()));
                let path = path.unwrap_or_default();
                *SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), path.clone()));
                path
            }
        }
    };
    command.env("PATH", path).spawn()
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

    /// Else `move_mod` would add it again at each start, or never.
    #[test]
    fn the_mod_has_the_version_of_agentmind() {
        let manifest: Value = serde_json::from_str(include_str!("../claude-mod/.claude-plugin/plugin.json")).unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }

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
}
