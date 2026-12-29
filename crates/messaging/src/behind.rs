//! The commands that go on beside the turns of a session, from whoever knows them (`docs/agents.md`, "Commands in the
//! background").

use crate::{Agent, Homes, Res, claude, line, opencode, tasks_ended, vscode};
use agentmind::background::{State, Task, Tasks};
use agentmind::store::held;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

/// Why nobody can say it for this agent.
fn nothing(agent: Agent) -> Option<&'static str> {
    Some(match agent {
        Agent::Kiro => "Kiro ends each command with its turn, so nothing runs in the background.",
        Agent::Cursor => "Cursor does not tell what it runs in the background.",
        Agent::Cline => "Cline does not tell what it runs in the background.",
        _ => return None,
    })
}

/// The latest first. `path` is the transcript and `known` what the last look read of it. `since` is when the program began
/// that has the session open, and None when none has. Those in `open` come with what they printed. Can take ten seconds.
pub fn behind(
    homes: &Homes,
    known: &Mutex<Tasks>,
    session: &str,
    path: &Path,
    since: Option<i64>,
    open: &[String],
) -> Res<Vec<Task>> {
    let agent = Agent::of_source(&path.to_string_lossy());
    if let Some(why) = nothing(agent) {
        return Err(why.into());
    }
    let written = || if path.exists() { held(known).read(agent, path, since) } else { Ok(Vec::new()) };
    let mut all = match agent {
        Agent::Claude => {
            let (mut all, ended) = (written()?, tasks_ended(&homes.data, session));
            for task in all.iter_mut().filter(|task| task.state == State::Runs && ended.contains(&task.id)) {
                task.state = State::Stopped;
            }
            all
        }
        // The editor names them in its own way, so those that run come from it and the others from the transcript.
        Agent::Copilot if since.is_some() && !line::has(session) && vscode::wrote(path) => {
            let mut all = vscode::behind(&homes.vscode, session, open)?;
            all.extend(written()?.into_iter().filter(|task| task.state != State::Runs));
            all
        }
        Agent::Copilot => written()?,
        Agent::OpenCode => opencode::behind(&homes.opencode, session, open)?,
        _ => match line::ours(session) {
            Some(line) => line.tasks()?,
            None if since.is_none() => Vec::new(),
            None => {
                return Err("Only a session that AgentMind runs tells what goes on in the background. \
                    This one is open somewhere else."
                    .into());
            }
        },
    };
    all.sort_by_key(|task| std::cmp::Reverse(task.began));
    Ok(all)
}

/// For the card, in a few words each. A command begins only in a turn, and each turn changes the session. So one that
/// rests and had none is not asked again before its provider names another time of its last change.
pub(crate) fn names(
    session: &str,
    changed: &Value,
    rests: bool,
    ask: impl FnOnce() -> Res<Vec<Task>>,
) -> Res<Vec<String>> {
    static NONE: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
    if rests && held(&NONE).get(session) == Some(changed) {
        return Ok(Vec::new());
    }
    let all = ask()?;
    if rests && all.is_empty() {
        held(&NONE).insert(session.into(), changed.clone());
    } else {
        held(&NONE).remove(session);
    }
    Ok(all.iter().take(20).map(|task| claude::few_words(&task.name)).collect())
}

/// Comes back when it is over. Can take fifteen seconds.
pub fn end_behind(homes: &Homes, session: &str, path: &Path, task: &str) -> Res<()> {
    match Agent::of_source(&path.to_string_lossy()) {
        Agent::Claude => claude::end_task(&homes.data, session, task),
        Agent::OpenCode => opencode::end_task(&homes.opencode, session, task),
        Agent::Copilot if !line::has(session) && vscode::wrote(path) => vscode::end_task(&homes.vscode, session, task),
        _ => line::ours(session).ok_or("This session does not run any more.")?.end_task(task),
    }
}
