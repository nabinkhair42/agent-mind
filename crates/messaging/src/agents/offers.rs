//! The models that each agent offers, and questions to an agent that answers in JSON.

use super::QUICK;
use super::run::{launch, read};
use crate::accounts::{Own, enter};
use crate::acp;
use crate::{Agent, Homes, Res};
use agentmind::models::{self, Model, is_id};
use agentmind::store::held;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a list of models is good for. New ones come with an update of the agent, or a few times a year.
const MODELS_KEPT: Duration = Duration::from_secs(10 * 60);

/// The models an agent offers for a new task, in its own order. Empty when it cannot start tasks from here, or offers none.
/// Starts the agent's program without a request to a model, which takes one to three seconds, and longer for one of ADR 0022.
/// `own` is the folder of an account that the person added, which can have other ones.
pub fn models(homes: &Homes, agent: Agent, own: Own) -> Res<Vec<Model>> {
    type Last = Arc<Mutex<Option<(Instant, Vec<Model>)>>>;
    static LAST: Mutex<BTreeMap<(&str, Option<PathBuf>), Last>> = Mutex::new(BTreeMap::new());
    if !matches!(agent, Agent::Claude | Agent::Codex) {
        return if acp::speaks(agent) { acp::models(&homes.data, agent) } else { Ok(Vec::new()) };
    }
    let last = held(&LAST).entry((agent.name(), own.map(PathBuf::from))).or_default().clone();
    // Held while the program answers, so that nobody starts a second one.
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, models)) = &*last
        && at.elapsed() < MODELS_KEPT
    {
        return Ok(models.clone());
    }
    let models = if agent == Agent::Claude { claude_models(own)? } else { codex_models(own)? };
    *last = Some((Instant::now(), models.clone()));
    Ok(models)
}

/// Asks Claude Code itself, not a model. In safe mode nothing of the person's own runs: no hooks, plugins or MCP servers.
pub(crate) fn ask_claude(own: Own, subtype: &str) -> Res<Value> {
    let args = [
        "--safe-mode",
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
    ];
    let question = json!({"type": "control_request", "request_id": "ask", "request": {"subtype": subtype}});
    let answer = ask((Agent::Claude, own), &args, &[question], QUICK, |row| row["type"] == "control_response");
    answer.map(|mut row| row["response"]["response"].take())
}

/// What the Agent SDK calls `supportedModels()`.
fn claude_models(own: Own) -> Res<Vec<Model>> {
    let answer = ask_claude(own, "initialize")?;
    let listed =
        answer["models"].as_array().ok_or("Claude Code did not list its models in a form AgentMind can read.")?;
    let mut found: Vec<Model> = Vec::new();
    // `default` is what it does without a choice.
    for model in listed.iter().filter(|model| model["value"] != "default") {
        let Some(id) = model["value"].as_str().filter(|id| is_id(id)) else { continue };
        // An alias says which model it stands for today. Two can stand for the same one, such as `opusplan` and `opus`.
        let name =
            model["resolvedModel"].as_str().filter(|id| id.starts_with("claude-") && is_id(id)).map(models::name);
        let name = name.filter(|name| found.iter().all(|other| other.name != *name));
        let name = name.unwrap_or_else(|| model["displayName"].as_str().unwrap_or(id).into());
        found.push(Model {
            id: id.into(),
            name,
            efforts: ids(&model["supportedEffortLevels"], |effort| effort),
            effort: None,
        });
    }
    Ok(found)
}

/// Asks Codex's app server one thing, and returns the whole answer. No model is asked.
pub(crate) fn ask_codex(own: Own, method: &str, params: Option<Value>, limit: Duration) -> Res<Value> {
    let [begin, begun] = client();
    let mut question = json!({ "id": 1, "method": method });
    if let Some(params) = params {
        question["params"] = params;
    }
    ask((Agent::Codex, own), &["app-server"], &[begin, begun, question], limit, |row| {
        row["id"] == 1 && row["method"].is_null()
    })
}

/// `model/list` of the app server: the models of Codex's own picker.
fn codex_models(own: Own) -> Res<Vec<Model>> {
    let answer = ask_codex(own, "model/list", Some(json!({})), QUICK)?;
    if let Some(why) = answer["error"]["message"].as_str() {
        return Err(format!("Codex did not list its models: {why}").into());
    }
    let listed =
        answer["result"]["data"].as_array().ok_or("Codex did not list its models in a form AgentMind can read.")?;
    let shown = listed.iter().filter(|model| model["hidden"] != true);
    let found = shown.filter_map(|model| {
        let id = model["model"].as_str().filter(|id| is_id(id))?;
        let effort = model["defaultReasoningEffort"].as_str().filter(|effort| is_id(effort)).map(String::from);
        // Named by the same rule as the model of a session, not as `displayName`, so that both read the same.
        Some(Model {
            id: id.into(),
            name: models::name(id),
            efforts: ids(&model["supportedReasoningEfforts"], |effort| &effort["reasoningEffort"]),
            effort,
        })
    });
    Ok(found.collect())
}

fn ids(list: &Value, id: fn(&Value) -> &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| id(item).as_str())
        .filter(|id| is_id(id))
        .map(String::from)
        .collect()
}

/// What Codex's app server hears first. Only so does it take the turn before which a copy ends.
pub(crate) fn client() -> [Value; 2] {
    let client = json!({"name": "agentmind", "version": env!("CARGO_PKG_VERSION")});
    [
        json!({"id": 0, "method": "initialize", "params": {"clientInfo": client, "capabilities": {"experimentalApi": true}}}),
        json!({"method": "initialized"}),
    ]
}

/// Writes one row of JSON for each question to an agent's program, and returns the first row it prints that is the answer.
pub(crate) fn ask(
    who: (Agent, Own),
    args: &[&str],
    questions: &[Value],
    limit: Duration,
    answer: impl Fn(&Value) -> bool,
) -> Res<Value> {
    talk(who, args, questions, limit, Cut::Lines, answer)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cut {
    Lines,
    /// `Content-Length` and an empty line stand before each, as with a language server.
    Counted,
}

impl Cut {
    fn write(self, message: &Value) -> String {
        let message = message.to_string();
        if self == Self::Lines { message + "\n" } else { format!("Content-Length: {}\r\n\r\n{message}", message.len()) }
    }

    fn take(self, bytes: &mut Vec<u8>) -> Vec<Value> {
        if self == Self::Lines {
            let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1);
            let rows: Vec<u8> = bytes.drain(..whole).collect();
            return rows.split(|b| *b == b'\n').filter_map(|row| serde_json::from_slice(row).ok()).collect();
        }
        let mut found = Vec::new();
        while let Some(head) = bytes.windows(4).position(|end| end == b"\r\n\r\n") {
            let words = String::from_utf8_lossy(&bytes[..head]).to_ascii_lowercase();
            let long =
                words.lines().find_map(|line| line.split_once("content-length:")?.1.trim().parse::<usize>().ok());
            let end = (head + 4).saturating_add(long.unwrap_or_default());
            if end > bytes.len() {
                break;
            }
            found.extend(serde_json::from_slice(&bytes[head + 4..end]).ok());
            bytes.drain(..end);
        }
        found
    }
}

pub(crate) fn talk(
    (agent, own): (Agent, Own),
    args: &[&str],
    questions: &[Value],
    limit: Duration,
    cut: Cut,
    answer: impl Fn(&Value) -> bool,
) -> Res<Value> {
    let program = agent.name();
    let mut child = launch(program, &|command| {
        enter(command, agent, own);
        // Not in a project, whose settings the program could read.
        command
            .args(args)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(())
    })?;
    let deadline = Instant::now() + limit;
    let mut stdin = child.stdin.take();
    let rows: String = questions.iter().map(|question| cut.write(question)).collect();
    // It can have ended already. Then it prints nothing either.
    let _ = stdin.as_mut().map(|stdin| stdin.write_all(rows.as_bytes()));
    let (printed, mut bytes) = (read(child.stdout.take()), Vec::new());
    let found = loop {
        match printed.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(chunk) if Instant::now() < deadline => bytes.extend(chunk),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {
                break Err(format!("{program} did not answer in time. Try again in a moment."));
            }
            Err(RecvTimeoutError::Disconnected) => {
                break Err(format!("{program} did not answer. Update it, then try again."));
            }
        }
        if let Some(row) = cut.take(&mut bytes).into_iter().find(&answer) {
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
