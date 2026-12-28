//! New sessions in OpenCode, and what one can begin with.

use super::{NO_MODE, Server, listed_models, listed_modes, model, of_folder, post, send, server};
use crate::agents::{QUICK, run, start_opencode};
use crate::local::{gone, uuid};
use crate::{Res, Sent, Words};
use agentmind::models::{Choice, Model};
use agentmind::modes::Mode;
use agentmind::store::{GOES_ON, clip};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long a folder may take until all it offers is known. Less than `LIMIT`, which holds for all answers together.
const BOOT: Duration = Duration::from_secs(5);

/// The server, started when none runs. That opens no window.
pub(super) fn awake(state: &Path, start: impl FnOnce() -> Res<()>) -> Res<Server> {
    let answers = |server: &Server| !server.get("/api/session/active").is_err_and(|e| gone(&e));
    if let Some(server) = server(state).filter(answers) {
        return Ok(server);
    }
    start()?;
    server(state).ok_or_else(|| crate::agents::OPENCODE_OFF.into())
}

/// A list of a folder once it is whole. The server begins to read a folder when it is first asked about it, and until that
/// is done it lists nothing or only a part: it took half a second with 2.6.4.
fn whole(server: &Server, path: &str, enough: impl Fn(&Value) -> bool) -> Res<Value> {
    let began = Instant::now();
    let mut last = Value::Null;
    loop {
        let listed = server.get(path)?;
        if enough(&listed)
            || began.elapsed() > BOOT
            || last == listed && listed["data"].as_array().is_some_and(|rows| !rows.is_empty())
        {
            return Ok(listed);
        }
        last = listed;
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// The models for a task, in whatever folder: a project can add some of its own, and those are left out.
pub fn models_here(state: &Path) -> Res<Vec<Model>> {
    listed_models(&whole(&awake(state, start_opencode)?, "/api/model", |_| false)?, "")
}

/// The same for the modes. Empty while the server does not run.
pub fn modes_here(state: &Path) -> Res<Vec<Mode>> {
    server(state).map_or(Ok(Vec::new()), |server| Ok(listed_modes(&whole(&server, "/api/agent", |_| false)?)))
}

/// The providers of models that OpenCode knows, each with the names of its logins and without a secret. Unlike
/// `/api/credential`, which is never asked. Without the server a private one answers, so that none stays behind.
pub(crate) fn integrations(state: &Path) -> Res<Vec<Value>> {
    let listed = match server(state).map(|server| whole(&server, "/api/integration", |_| false)) {
        Some(Err(why)) if !gone(&why) => return Err(why),
        Some(Ok(mut listed)) => listed["data"].take(),
        _ => {
            let list = ["--standalone", "auth", "list", "--format", "json"];
            serde_json::from_str(&run("opencode", &list, Some(&std::env::temp_dir()), QUICK)?.checked()?)?
        }
    };
    match listed {
        Value::Array(all) => Ok(all),
        _ => Err("OpenCode does not say who is signed in.".into()),
    }
}

/// Starts a session in a folder with its first words, and returns its id. OpenCode shows it in its own window too.
pub fn start(state: &Path, folder: &Path, text: &str, pictures: &[Sent], choice: &Choice) -> Res<String> {
    start_with(state, folder, text, pictures, choice, start_opencode)
}

pub(super) fn start_with(
    state: &Path,
    folder: &Path,
    text: &str,
    pictures: &[Sent],
    choice: &Choice,
    start: impl Fn() -> Res<()>,
) -> Res<String> {
    let folder = folder.to_str().ok_or("OpenCode cannot read the name of this folder.")?;
    let mut body = json!({ "location": { "directory": folder } });
    // Work that goes on keeps its name. Otherwise OpenCode's model makes one up.
    if let Some(name) = text.strip_prefix(GOES_ON).and_then(|rest| rest.lines().next()) {
        body["title"] = clip(name.trim().trim_start_matches('@').trim_matches('"'), 80).into();
    }
    if let Some(mode) = &choice.mode {
        // It would also take a helper agent, or one that is not there.
        let offers = |listed: &Value| listed_modes(listed).iter().any(|known| known.id == *mode);
        if !offers(&whole(&awake(state, &start)?, &of_folder("agent", folder), offers)?) {
            return Err(NO_MODE.into());
        }
        body["agent"] = mode.as_str().into();
    }
    if *choice != (Choice { mode: choice.mode.clone(), ..Choice::default() }) {
        let offers = |listed: &Value| {
            listed_models(listed, "").is_ok_and(|all| {
                all.iter().any(|known| {
                    choice.model.as_ref() == Some(&known.id)
                        && choice.effort.as_ref().is_none_or(|effort| known.efforts.contains(effort))
                })
            })
        };
        if !offers(&whole(&awake(state, &start)?, &of_folder("model", folder), offers)?) {
            return Err("OpenCode does not offer the chosen model or strength here now, so nothing was sent.".into());
        }
        body["model"] = model(choice)?;
    }
    let (status, answer) = post(state, "/api/session", body, &start)?
        .map_err(|e| format!("OpenCode did not answer: {e}. The task did not start."))?;
    let id = match status {
        200..=299 => answer["data"]["id"]
            .as_str()
            .filter(|id| crate::is_id(id))
            .ok_or("OpenCode did not say which session it started.")?,
        _ => {
            return Err(format!(
                "OpenCode could not start the task ({status}): {}",
                answer["message"].as_str().unwrap_or_default()
            )
            .into());
        }
    };
    let key = uuid()?;
    let first = || send(state, id, &Words { key: &key, text, now: false, pictures, choice: &Choice::default() });
    // With one key the words arrive once, also when only the answer was lost. When nobody knows it after that either, the
    // person sees in the session what became of them.
    match first().or_else(|_| first()) {
        Err(why) if !crate::unsure(&why.to_string()) => {
            // So that no empty session stays behind.
            let _ = server(state).map(|server| server.request("DELETE", &format!("/api/session/{id}"), None));
            Err(why)
        }
        _ => Ok(id.into()),
    }
}
