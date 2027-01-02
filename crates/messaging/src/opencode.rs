//! Plain HTTP to the address in the service file of OpenCode's background server, with the password from that file.

mod begin;
mod live;
mod size;
#[cfg(test)]
mod tests;

pub(crate) use begin::integrations;
pub use begin::{models_here, modes_here, start};
pub use live::listen;
pub use size::sizes;

use crate::behind::names;
use crate::local::{LIMIT, Timed, coded, connect, gone};
use crate::{Agent, Error, LiveSession, Res, Sent, Words};
use agentmind::background::Task;
use agentmind::live::{Answer, Told};
use agentmind::models::{self, Choice, Model, is_id};
use agentmind::modes::{Mode, Modes};
use agentmind::secrets::clean;
use agentmind::store::{clip, held};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// OpenCode has no "closed" session: the server can continue any of them, so the board shows the ones a person is
/// likely still working with.
const RECENT: Duration = Duration::from_secs(24 * 3600);

/// Nobody wrote to these yet. OpenCode puts a note into each copy, and gives it a turn of its own before a message that
/// waits in its queue.
static COPIES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Starts the server, or says why not.
type Start<'a> = &'a dyn Fn() -> Res<()>;

const OFF: &str = "OpenCode's background server is not running on this computer.";

fn plain(why: Error) -> Error {
    match why {
        why if gone(&why) => OFF.into(),
        Error::Io(_) => "OpenCode's background server does not answer.".into(),
        why => why,
    }
}

/// Fifty sessions take a few hundred kilobytes.
const LARGEST: u64 = 16 << 20;

struct Server {
    url: String,
    password: String,
    ends: Instant,
}

/// None when it is not running. The password is a secret: it never leaves this module, not even in an error.
fn server(state: &Path) -> Option<Server> {
    let file: Value = serde_json::from_slice(&std::fs::read(state.join("service.json")).ok()?).ok()?;
    let url = file["url"].as_str()?.to_string();
    let password = file["password"].as_str()?.to_string();
    Some(Server { url, password, ends: Instant::now() + LIMIT })
}

/// None as an answer of `busy` is unknown. Those in `finished`, with their folders, come too: without a server they do
/// nothing, and `send` starts one.
pub fn sessions(state: &Path, finished: &[(String, String)]) -> Res<Vec<LiveSession>> {
    Ok(listed(state, finished)?.into_iter().map(|(live, _)| live).collect())
}

/// Each with the names of what it runs in the background.
pub fn with_behind(state: &Path) -> Res<Vec<(LiveSession, Vec<String>)>> {
    // An older server does not say it, and one that hangs would take the time for each session.
    let mut says = true;
    let mut named = |(live, changed): (LiveSession, Value)| {
        let ask = || if says { behind(state, &live.session, &[]) } else { Err("It does not say it.".into()) };
        let names = names(&live.session, &changed, live.busy == Some(false), ask);
        says &= names.is_ok();
        (live, names.unwrap_or_default())
    };
    Ok(listed(state, &[])?.into_iter().map(&mut named).collect())
}

/// None runs. One that does not answer can run.
pub fn is_off(state: &Path) -> bool {
    server(state).is_none_or(|server| server.get("/api/session/active").is_err_and(|why| gone(&why)))
}

/// With the time when each changed last.
fn listed(state: &Path, finished: &[(String, String)]) -> Res<Vec<(LiveSession, Value)>> {
    let session = |id: &str, cwd: &str, busy, needs_you| LiveSession {
        busy,
        needs_you,
        joins: true,
        ..LiveSession::free(Agent::OpenCode, id, cwd)
    };
    let idle = || Ok(finished.iter().map(|(id, cwd)| (session(id, cwd, Some(false), None), Value::Null)).collect());
    let Some(server) = server(state) else { return idle() };
    let mut listed = match server.get("/api/session?limit=50&archived=false") {
        Err(e) if gone(&e) => return idle(),
        listed => listed?,
    };
    if let Some(rows) = listed["data"].as_array_mut() {
        for (id, cwd) in finished {
            if !rows.iter().any(|row| row["id"] == **id) {
                rows.push(json!({ "id": id, "location": { "directory": cwd } }));
            }
        }
    }
    let running = server.get("/api/session/active").unwrap_or_default();
    let asks = |id: &str, what: &str| {
        let answer = server.get(&format!("/api/session/{id}/{what}")).ok()?;
        Some(!answer["data"].as_array()?.is_empty())
    };
    let rows = || listed["data"].as_array().into_iter().flatten();
    let parents: HashMap<&str, &str> =
        rows().filter_map(|s| Some((s["id"].as_str()?, s["parentID"].as_str()?))).collect();
    // The limit is for a circle, which nothing rules out.
    let top = |id| std::iter::successors(Some(id), |id| parents.get(id).copied()).take(64).last().unwrap_or(id);
    // Only a running session can wait. What a helper agent asks counts for the session a person started.
    let (mut waiting, mut unsure) = (HashMap::new(), HashSet::new());
    for id in rows().filter_map(|s| s["id"].as_str()).filter(|id| !running["data"][id].is_null()) {
        let what = match (asks(id, "permission"), asks(id, "form")) {
            (Some(true), _) => "It needs your permission to continue.",
            (_, Some(true)) => "It asked you a question.",
            (Some(false), Some(false)) => continue,
            _ => {
                unsure.insert(top(id));
                continue;
            }
        };
        waiting.insert(top(id), what);
    }
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.);
    let open = rows()
        .filter_map(|s| {
            let id = s["id"].as_str()?;
            let busy = !running["data"][id].is_null();
            let needs_you = waiting.get(id).map(|what| what.to_string());
            let recent = s["time"]["updated"].as_f64().is_some_and(|ms| now - ms < RECENT.as_millis() as f64);
            if !(recent || busy || needs_you.is_some() || finished.iter().any(|(wanted, _)| wanted == id))
                || s["parentID"].is_string()
            {
                return None;
            }
            // Without an answer it is unknown, and nothing is sent.
            let busy = (busy || running["data"].is_object() && !unsure.contains(id)).then_some(busy);
            let live = session(id, s["location"]["directory"].as_str().unwrap_or_default(), busy, needs_you);
            Some((live, s["time"]["updated"].clone()))
        })
        .collect();
    Ok(open)
}

/// The project's own commands included.
pub fn commands(state: &Path, session: &str) -> Res<Vec<crate::Command>> {
    let (_, listed) = offers(state, session, "command")?;
    let command = |row: &Value| {
        Some(crate::Command {
            name: row["name"].as_str()?.into(),
            about: row["description"].as_str().unwrap_or_default().into(),
        })
    };
    Ok(listed["data"].as_array().into_iter().flatten().filter_map(command).collect())
}

fn offers(state: &Path, session: &str, what: &str) -> Res<(Value, Value)> {
    let server = server(state).ok_or(OFF)?;
    let found = server.get(&format!("/api/session/{session}")).map_err(plain)?;
    let folder =
        found["data"]["location"]["directory"].as_str().ok_or("OpenCode does not say where this session is")?;
    let listed = server.get(&of_folder(what, folder)).map_err(plain)?;
    Ok((found, listed))
}

fn of_folder(what: &str, folder: &str) -> String {
    format!("/api/{what}?location%5Bdirectory%5D={}", coded(folder, ""))
}

/// As `provider/model`. Those of the provider that the session uses now come first.
pub fn models(state: &Path, session: &str) -> Res<Vec<Model>> {
    let (found, listed) = offers(state, session, "model")?;
    listed_models(&listed, found["data"]["model"]["providerID"].as_str().unwrap_or_default())
}

fn listed_models(listed: &Value, own: &str) -> Res<Vec<Model>> {
    let model = |row: &Value| {
        let (provider, id) =
            (row["providerID"].as_str()?, format!("{}/{}", row["providerID"].as_str()?, row["id"].as_str()?));
        let usable = row["enabled"] != false && row["status"] != "deprecated" && is_id(&id) && !provider.contains('/');
        let efforts: Vec<String> = row["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|variant| variant["id"].as_str())
            .filter(|id| is_id(id))
            .map(String::from)
            .collect();
        let effort = row["experimental"]["defaultVariant"]
            .as_str()
            .filter(|id| efforts.iter().any(|known| known == id))
            .map(String::from);
        usable.then(|| Model { name: models::name(&id), id, efforts, effort })
    };
    let mut models: Vec<Model> = listed["data"]
        .as_array()
        .ok_or("OpenCode did not list its models in a form AgentMind can read.")?
        .iter()
        .filter_map(model)
        .collect();
    let own = format!("{own}/");
    models.sort_by_key(|model| !model.id.starts_with(&own));
    // Two providers can offer the same one.
    let names: Vec<String> = models.iter().map(|model| model.name.clone()).collect();
    for model in models.iter_mut().filter(|model| names.iter().filter(|name| **name == model.name).count() > 1) {
        model.name = format!("{} ({})", model.name, model.id.split('/').next().unwrap_or_default());
    }
    Ok(models)
}

/// The agents that a person talks to: Build, Plan and the person's own.
pub fn modes(state: &Path, session: &str) -> Res<Modes> {
    let (found, listed) = offers(state, session, "agent")?;
    let all = listed_modes(&listed);
    Ok(Modes {
        now: all.iter().find(|mode| found["data"]["agent"] == mode.id.as_str()).cloned(),
        all,
        ..Modes::default()
    })
}

fn listed_modes(listed: &Value) -> Vec<Mode> {
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["mode"] != "subagent" && row["hidden"] != true)
        .filter_map(|row| {
            let id = row["id"].as_str().filter(|id| is_id(id))?;
            let about = row["description"].as_str().unwrap_or_default().split(['.', '\n']).next().unwrap_or_default();
            Some(Mode {
                id: id.into(),
                name: clip(&clean(row["name"].as_str().unwrap_or(id)), 40),
                about: clip(&clean(about), 80),
            })
        })
        .collect()
}

const NO_MODE: &str = "OpenCode does not offer this mode here now, so nothing was sent.";

fn switch(state: &Path, session: &str, choice: &Choice, start: Start) -> Res<()> {
    let change = |what: &str, body: Value| -> Res<()> {
        let (status, answer) = post(state, &format!("/api/session/{session}/{what}"), body, start)?
            .map_err(|e| format!("OpenCode did not say whether it changed the {what}, so nothing was sent: {e}"))?;
        match status {
            200..=299 => Ok(()),
            _ => Err(refused(&format!("OpenCode did not change the {what}, so nothing was sent"), status, &answer)),
        }
    };
    if let Some(mode) = &choice.mode {
        // Its server would also take a helper agent.
        if !modes(state, session)?.all.iter().any(|known| known.id == *mode) {
            return Err(NO_MODE.into());
        }
        change("agent", json!({ "agent": mode }))?;
    }
    if choice.model.is_none() && choice.effort.is_none() {
        return Ok(());
    }
    // OpenCode needs the whole model even when only its variant changes.
    let mut choice = choice.clone();
    if let (None, Some(effort)) = (&choice.model, &choice.effort) {
        let (found, listed) = offers(state, session, "model")?;
        let current = &found["data"]["model"];
        let provider = current["providerID"].as_str().unwrap_or_default();
        let id = format!("{provider}/{}", current["id"].as_str().unwrap_or_default());
        let offered = listed_models(&listed, provider)?;
        if !offered.iter().any(|model| model.id == id && model.efforts.contains(effort)) {
            return Err("OpenCode does not offer this effort for the current model.".into());
        }
        choice.model = Some(id);
    }
    change("model", json!({ "model": model(&choice)? }))
}

/// Its server uses it from the next step of the turn that runs. False when none does.
pub fn turn_model(state: &Path, session: &str, choice: &Choice) -> Res<bool> {
    let Some(server) = server(state) else { return Ok(false) };
    if server.get("/api/session/active").map_err(plain)?["data"][session].is_null() {
        return Ok(false);
    }
    switch(state, session, choice, &|| Err(OFF.into())).map(|()| true)
}

fn model(choice: &Choice) -> Res<Value> {
    let (provider, id) =
        choice.model.as_deref().and_then(|model| model.split_once('/')).ok_or("That is not the name of a model.")?;
    let mut model = json!({ "id": id, "providerID": provider });
    if let Some(effort) = &choice.effort {
        model["variant"] = effort.as_str().into();
    }
    Ok(model)
}

/// When no server runs, `start` starts one, which opens no window. An outer error says that nothing was sent, and an
/// inner one that it may have arrived.
fn post(state: &Path, path: &str, body: Value, start: impl FnOnce() -> Res<()>) -> Res<Res<(u16, Value)>> {
    let post = || {
        server(state)
            .map(|server| server.request("POST", path, Some(&body.to_string())))
            .filter(|answer| !answer.as_ref().is_err_and(gone))
    };
    if let Some(answer) = post() {
        return Ok(answer);
    }
    start()?;
    let began = Instant::now();
    while began.elapsed() < LIMIT {
        if let Some(answer) = post() {
            return Ok(answer);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(crate::agents::OPENCODE_OFF.into())
}

/// OpenCode takes no id with a command, so it could arrive twice.
fn run(state: &Path, session: &str, name: &str, args: &str, start: Start) -> Res<()> {
    let body = json!({ "name": name, "text": args, "delivery": "queue" });
    let answer = post(state, &format!("/api/session/{session}/command"), body, start)?;
    let (status, answer) = answer.map_err(|e| {
        format!("OpenCode did not answer: {e}. This may have arrived. Check the session before you send it again.")
    })?;
    match status {
        200..=299 => Ok(()),
        _ => Err(refused("OpenCode refused the command", status, &answer)),
    }
}

fn files(pictures: &[Sent]) -> Value {
    let one = |(mime, data): &Sent| json!({ "uri": format!("data:{mime};base64,{data}"), "name": "picture" });
    pictures.iter().map(one).collect()
}

/// With `now` the running turn reads it after its present step; without one, that begins a turn too. OpenCode takes one
/// message id only once, so the same `key` never arrives twice.
pub fn send(state: &Path, session: &str, words: &Words, start: Start) -> Res<()> {
    let Words { key, text, now, pictures, choice } = *words;
    if *choice != Choice::default() {
        switch(state, session, choice, start)?;
    }
    // Here a command is a request of its own: in a prompt it would be plain text.
    if let Some((name, args)) = crate::command(text) {
        return run(state, session, name, args, start);
    }
    let now = now || held(&COPIES).remove(session);
    let mut body = json!({ "id": format!("msg_{key}"), "text": text, "delivery": if now { "steer" } else { "queue" } });
    if !pictures.is_empty() {
        body["files"] = files(pictures);
    }
    let (status, answer) = post(state, &format!("/api/session/{session}/prompt"), body, start)?.map_err(|e| {
        format!("OpenCode did not answer: {e}. This may have arrived. You can send it again, it does not arrive twice.")
    })?;
    match status {
        200 => Ok(()),
        409 => Err(Error::IdTaken),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(refused("OpenCode refused the follow-up", status, &answer)),
    }
}

/// OpenCode stops whatever runs, so AgentMind looks first whether it still is the turn that `Server::turn` named. False
/// when that was over before.
// shortcut: a turn that begins between the two questions would be stopped, name the turn when OpenCode takes one.
pub fn stop(state: &Path, session: &str, turn: &str) -> Res<bool> {
    let server = server(state).ok_or(OFF)?;
    if server.turn(session).map_err(plain)? != turn {
        return Ok(false);
    }
    let Ok((status, answer)) = server.request("POST", &format!("/api/session/{session}/interrupt"), Some("{}")) else {
        return Ok(true); // It can have arrived all the same, so `runs` has to say it.
    };
    match status {
        // It also says no when somebody else stops the turn just now.
        200..=299 => Ok(answer["interrupted"] == true || runs(state, session, turn)?),
        _ => Err(refused("OpenCode did not stop", status, &answer)),
    }
}

/// `PATCH /api/session/<id>` takes `title` and `archived`. An empty title would make OpenCode write a new one, so it is
/// never sent. No server is started for it: without one the name stays here.
pub fn update(state: &Path, session: &str, body: Value) -> Res<()> {
    let server = server(state).ok_or(OFF)?;
    let (status, answer) =
        server.request("PATCH", &format!("/api/session/{session}"), Some(&body.to_string())).map_err(plain)?;
    match status {
        200..=299 => Ok(()),
        _ => Err(refused("OpenCode did not take it", status, &answer)),
    }
}

/// Only those that run: it forgets one that has ended. Each has what it printed when its id is in `open`.
pub fn behind(state: &Path, session: &str, open: &[String]) -> Res<Vec<Task>> {
    let Some(server) = server(state) else { return Ok(Vec::new()) };
    let (status, listed) = match server.request("GET", &of_session(session), None) {
        Err(why) if gone(&why) => return Ok(Vec::new()),
        listed => listed.map_err(plain)?,
    };
    if status != 200 {
        return Err("This OpenCode does not say what it runs in the background. Update it, then try again.".into());
    }
    let mut folder = None;
    let mut all = Vec::new();
    for row in listed["data"].as_array().into_iter().flatten() {
        let text = |name: &str| row[name].as_str().unwrap_or_default();
        let runs = row["kind"] == "shell" && row["status"] == "running";
        let Some(id) = row["id"].as_str().filter(|_| runs) else { continue };
        let began = row["time"]["started"].as_f64().unwrap_or_default() / 1000.;
        let mut task = Task::new(id, text("title"), text("command"), began as i64);
        if open.iter().any(|open| open == id) {
            if folder.is_none() {
                folder = Some(server.get(&format!("/api/session/{session}")).map_err(plain)?);
            }
            let folder = folder.as_ref().and_then(|found| found["data"]["location"]["directory"].as_str());
            let what = format!("shell/{}/output", coded(text("shellID"), "-_"));
            let printed = server.get(&format!("{}&cursor=0", of_folder(&what, folder.unwrap_or_default())));
            task.prints(printed.map_err(plain)?["output"].as_str().unwrap_or_default());
        }
        all.push(task);
    }
    Ok(all)
}

fn of_session(session: &str) -> String {
    format!("/api/experimental/job?sessionID={session}&descendants=true")
}

pub fn end_task(state: &Path, session: &str, id: &str) -> Res<()> {
    let runs = || -> Res<bool> { Ok(behind(state, session, &[])?.iter().any(|task| task.id == id)) };
    if !runs()? {
        return Ok(());
    }
    let path = format!("/api/experimental/job/{}/cancel?quiet=true", coded(id, "-_"));
    let (status, answer) = server(state).ok_or(OFF)?.request("POST", &path, None).map_err(plain)?;
    if !(200..=299).contains(&status) {
        return Err(refused("OpenCode did not end this", status, &answer));
    }
    if runs()? { Err("OpenCode did not end this. Ask it to.".into()) } else { Ok(()) }
}

/// None runs without a server.
pub fn runs(state: &Path, session: &str, turn: &str) -> Res<bool> {
    let Some(server) = server(state) else { return Ok(false) };
    let active = match server.get("/api/session/active") {
        Err(why) if gone(&why) => return Ok(false),
        active => active.map_err(plain)?,
    };
    Ok(!active["data"][session].is_null() && server.turn(session).map_err(plain)? == turn)
}

/// Only this once: OpenCode keeps an `always` for the project, also for later sessions. After a no the session goes on
/// without it.
pub fn permit(state: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
    let server = server(state).ok_or(OFF)?;
    let what = if matches!(answer, Answer::Says(_)) { "form" } else { "permission" };
    let asks = server.get(&format!("/api/session/{session}/{what}")).map_err(plain)?;
    if !asks["data"].as_array().into_iter().flatten().any(|ask| ask["id"] == id) {
        return Err(crate::ANSWERED.into());
    }
    let answer = match answer {
        Answer::Allow => json!({ "decision": "once" }),
        Answer::AllowSession => return Err(crate::ONLY_ONCE.into()),
        // Without a message a no would end the turn.
        Answer::Deny => json!({ "decision": "reject", "message": "The user denied this." }),
        Answer::Says(all) => {
            let form = asks["data"].as_array().into_iter().flatten().find(|form| form["id"] == id);
            let asked = live::form(form.ok_or(crate::ANSWERED)?);
            let one = |one: Told| {
                let words = Some(one.words).filter(|words| !words.is_empty());
                let mut all = one.picked.into_iter().chain(words);
                let value = if one.question.many { json!(all.collect::<Vec<_>>()) } else { json!(all.next()?) };
                Some((one.question.key.clone(), value))
            };
            let told = asked.told(all).ok_or(crate::ANSWERED)?;
            json!({ "answer": told.into_iter().filter_map(one).collect::<serde_json::Map<_, _>>() })
        }
    };
    let (status, answer) = server
        .request("POST", &format!("/api/session/{session}/{what}/{id}/reply"), Some(&answer.to_string()))
        .map_err(|_| "OpenCode did not say that it took the answer. Look at the session.")?;
    match status {
        200..=299 => Ok(()),
        404 | 409 => Err(crate::ANSWERED.into()),
        _ => Err(refused("OpenCode did not take it", status, &answer)),
    }
}

fn refused(what: &str, status: u16, answer: &Value) -> Error {
    format!("{what} ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()
}

/// With all that the session holds, or with all that stands before one message. No model is asked.
pub fn fork(state: &Path, session: &str, before: Option<&str>) -> Res<String> {
    let body = before.map_or_else(|| json!({}), |message| json!({ "before": message }));
    let (status, answer) = post(state, &format!("/api/session/{session}/fork"), body, crate::agents::start_opencode)?
        .map_err(|e| {
        format!("OpenCode did not answer: {e}. It may have made the copy all the same, without your text.")
    })?;
    match status {
        200 => {
            let copy = answer["data"]["id"]
                .as_str()
                .filter(|id| crate::is_id(id))
                .ok_or("OpenCode did not say which session the copy is.")?;
            held(&COPIES).insert(copy.into());
            Ok(copy.into())
        }
        404 if before.is_some() => Err("OpenCode does not know this message any more.".into()),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(refused("OpenCode could not fork the session", status, &answer)),
    }
}

/// The server asks its model once and carries out nothing that the model wants, so no tool runs, and neither the
/// question nor the answer enters the session. The tokens count for it.
pub fn answer(state: &Path, session: &str, question: &str, pictures: &[Sent], limit: Duration) -> Res<String> {
    let ends = Instant::now() + limit;
    let server = Server { ends, ..begin::awake(state, crate::agents::start_opencode)? };
    let mut body = json!({ "prompt": question });
    if !pictures.is_empty() {
        body["files"] = files(pictures);
    }
    let asked = server.request("POST", &format!("/api/session/{session}/generate"), Some(&body.to_string()));
    let (status, answer) =
        asked.map_err(|e| if Instant::now() >= ends { crate::ask::late(limit).into() } else { e })?;
    match status {
        200..=299 => Ok(answer["data"]["text"].as_str().unwrap_or_default().into()),
        404 if answer["_tag"] != "SessionNotFoundError" => {
            Err("This OpenCode cannot answer beside a session. Update it, then try again.".into())
        }
        _ => Err(format!("OpenCode says: {}", answer["message"].as_str().unwrap_or("no reason given")).into()),
    }
}

impl Server {
    fn get(&self, path: &str) -> Res<Value> {
        let (status, answer) = self.request("GET", path, None)?;
        if status != 200 {
            return Err(format!("OpenCode answered {status}").into());
        }
        Ok(answer)
    }

    /// OpenCode gives a turn no name, so it is the end of the turn before, which stays the same until this one ends
    /// too.
    fn turn(&self, session: &str) -> Res<String> {
        let ended = self.get(&format!("/api/session/{session}/message?limit=1&order=desc&type=idle"))?;
        Ok(ended["data"][0]["id"].as_str().unwrap_or("first").into())
    }

    /// HTTP/1.1 without a library: the answer is small JSON.
    fn request(&self, method: &str, path: &str, body: Option<&str>) -> Res<(u16, Value)> {
        let stream = self.open(method, path, body)?;
        let mut answer = Vec::new();
        if stream.take(LARGEST).read_to_end(&mut answer)? as u64 == LARGEST {
            return Err("the answer is too large".into());
        }
        let (status, body) = parse(&answer).ok_or("the connection ended too early")?;
        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
    }

    /// What can be read then is the answer.
    fn open(&self, method: &str, path: &str, body: Option<&str>) -> Res<Timed<TcpStream>> {
        let address = self.url.strip_prefix("http://").ok_or("OpenCode's service file names no local address")?;
        let mut stream = connect(address, self.ends)?;
        let auth = data_encoding::BASE64.encode(format!("opencode:{}", self.password).as_bytes());
        let body = body.unwrap_or_default();
        let all = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Basic {auth}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        // At once: the server answers some requests without waiting for the body, and closes. Its answer would be lost then.
        stream.write_all(all.as_bytes())?;
        Ok(stream)
    }
}

/// `answer` is read to its end, and may be chunked.
fn parse(answer: &[u8]) -> Option<(u16, Vec<u8>)> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let (head, mut body) = (String::from_utf8_lossy(&answer[..split]).to_lowercase(), answer[split + 4..].to_vec());
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    if head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
        let (mut rest, mut joined) = (&body[..], Vec::new());
        while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
            let size =
                usize::from_str_radix(String::from_utf8_lossy(&rest[..end]).trim().split(';').next()?, 16).ok()?;
            // The size can be any number, so nothing is added to it.
            let Some(chunk) = rest[end + 2..].get(..size).filter(|chunk| !chunk.is_empty()) else { break };
            joined.extend_from_slice(chunk);
            rest = rest[end + 2..][size..].get(2..).unwrap_or_default();
        }
        body = joined;
    }
    Some((status, body))
}
