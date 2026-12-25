//! OpenCode's background server: it says which sessions run or wait, and queues follow-ups for them.
//! Everything goes over plain HTTP to the address in its service file, with the password from that file.

mod live;

pub use live::listen;

use crate::local::{LIMIT, Timed, connect, gone};
use crate::{Agent, LiveSession, Res, Sent};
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

/// How long ago a session may have changed to still count as open. OpenCode has no "closed" session: the
/// server can continue any of them, so the board shows the ones a person is likely still working with.
const RECENT: Duration = Duration::from_secs(24 * 3600);

/// The copies that nobody wrote to yet. OpenCode puts a note into each, and gives it a turn of its own before a message
/// that waits in its queue.
static COPIES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The largest answer that is read. Fifty sessions take a few hundred kilobytes.
const LARGEST: u64 = 16 << 20;

struct Server {
    url: String,
    password: String,
    /// When all its answers must be in.
    ends: Instant,
}

/// The server's address and password, or None when it is not running. The password is a secret: it never
/// leaves this module, not even in an error.
fn server(state: &Path) -> Option<Server> {
    let file: Value = serde_json::from_slice(&std::fs::read(state.join("service.json")).ok()?).ok()?;
    let url = file["url"].as_str()?.to_string();
    let password = file["password"].as_str()?.to_string();
    Some(Server { url, password, ends: Instant::now() + LIMIT })
}

/// What the server knows: every session changed lately, whether it runs, and whether it waits for a person. None without
/// a server. Those in `finished`, with their folders, come too: without a server they do nothing, and `send` starts one.
pub fn sessions(state: &Path, finished: &[(String, String)]) -> Res<Vec<LiveSession>> {
    let session = |id: &str, cwd: &str, busy, needs_you| LiveSession {
        agent: Agent::OpenCode,
        session: id.into(),
        cwd: cwd.into(),
        busy,
        started_at: None,
        needs_you,
        can_send: true,
        blocked: None,
        joins: true,
    };
    let idle = || Ok(finished.iter().map(|(id, cwd)| session(id, cwd, Some(false), None)).collect());
    let Some(server) = server(state) else { return idle() };
    let mut listed = match server.get("/api/session?limit=50&archived=false") {
        Err(e) if gone(&*e) => return idle(),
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
    let parents: HashMap<&str, &str> = rows().filter_map(|s| Some((s["id"].as_str()?, s["parentID"].as_str()?))).collect();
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
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.);
    let open = rows()
        .filter_map(|s| {
            let id = s["id"].as_str()?;
            let busy = !running["data"][id].is_null();
            let needs_you = waiting.get(id).map(|what| what.to_string());
            let recent = s["time"]["updated"].as_f64().is_some_and(|ms| now - ms < RECENT.as_millis() as f64);
            if !(recent || busy || needs_you.is_some() || finished.iter().any(|(wanted, _)| wanted == id)) || s["parentID"].is_string() {
                return None;
            }
            // Without an answer it is unknown, and nothing is sent.
            let busy = (busy || running["data"].is_object() && !unsure.contains(id)).then_some(busy);
            Some(session(id, s["location"]["directory"].as_str().unwrap_or_default(), busy, needs_you))
        })
        .collect();
    Ok(open)
}

/// OpenCode knows this message id from another session. It took nothing, and only another id can help.
#[derive(Debug)]
pub struct IdTaken;

impl std::error::Error for IdTaken {}

impl std::fmt::Display for IdTaken {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("OpenCode refused the follow-up (409). Send it again.")
    }
}

/// What the server runs in the folder of a session, the project's own commands included.
pub fn commands(state: &Path, session: &str) -> Res<Vec<crate::Command>> {
    let (_, listed) = offers(state, session, "command")?;
    let command = |row: &Value| Some(crate::Command { name: row["name"].as_str()?.into(), about: row["description"].as_str().unwrap_or_default().into() });
    Ok(listed["data"].as_array().into_iter().flatten().filter_map(command).collect())
}

/// A session, and what the server offers in its folder.
fn offers(state: &Path, session: &str, what: &str) -> Res<(Value, Value)> {
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    let found = server.get(&format!("/api/session/{session}"))?;
    let folder = found["data"]["location"]["directory"].as_str().ok_or("OpenCode does not say where this session is")?;
    let folder: String = folder.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    let listed = server.get(&format!("/api/{what}?location%5Bdirectory%5D={folder}"))?;
    Ok((found, listed))
}

/// The models of a session's folder, as `provider/model`. Those of the provider that it uses now come first.
pub fn models(state: &Path, session: &str) -> Res<Vec<Model>> {
    let (found, listed) = offers(state, session, "model")?;
    let model = |row: &Value| {
        let (provider, id) = (row["providerID"].as_str()?, format!("{}/{}", row["providerID"].as_str()?, row["id"].as_str()?));
        let usable = row["enabled"] != false && row["status"] != "deprecated" && is_id(&id) && !provider.contains('/');
        let efforts: Vec<String> = row["variants"].as_array().into_iter().flatten().filter_map(|variant| variant["id"].as_str()).filter(|id| is_id(id)).map(String::from).collect();
        let effort = row["experimental"]["defaultVariant"].as_str().filter(|id| efforts.iter().any(|known| known == id)).map(String::from);
        usable.then(|| Model { name: models::name(&id), id, efforts, effort })
    };
    let mut models: Vec<Model> = listed["data"].as_array().ok_or("OpenCode did not list its models in a form AgentMind can read.")?.iter().filter_map(model).collect();
    let own = format!("{}/", found["data"]["model"]["providerID"].as_str().unwrap_or_default());
    models.sort_by_key(|model| !model.id.starts_with(&own));
    // Two providers can offer the same one.
    let names: Vec<String> = models.iter().map(|model| model.name.clone()).collect();
    for model in models.iter_mut().filter(|model| names.iter().filter(|name| **name == model.name).count() > 1) {
        model.name = format!("{} ({})", model.name, model.id.split('/').next().unwrap_or_default());
    }
    Ok(models)
}

/// The agents of a session's folder that a person talks to, which are its modes: Build, Plan and the person's own.
pub fn modes(state: &Path, session: &str) -> Res<Modes> {
    let (found, listed) = offers(state, session, "agent")?;
    let all: Vec<Mode> = listed["data"].as_array().into_iter().flatten().filter(|row| row["mode"] != "subagent" && row["hidden"] != true).filter_map(|row| {
        let id = row["id"].as_str().filter(|id| is_id(id))?;
        let about = row["description"].as_str().unwrap_or_default().split(['.', '\n']).next().unwrap_or_default();
        Some(Mode { id: id.into(), name: clip(&clean(row["name"].as_str().unwrap_or(id)), 40), about: clip(&clean(about), 80) })
    }).collect();
    Ok(Modes { now: all.iter().find(|mode| found["data"]["agent"] == mode.id.as_str()).cloned(), all })
}

/// Changes the mode and the model of a session from its next turn on, and waits until the server says so.
fn switch(state: &Path, session: &str, choice: &Choice) -> Res<()> {
    let change = |what: &str, body: Value| -> Res<()> {
        let (status, answer) = post(state, &format!("/api/session/{session}/{what}"), body, crate::agents::start_opencode)?
            .map_err(|e| format!("OpenCode did not say whether it changed the {what}, so nothing was sent: {e}"))?;
        match status {
            200..=299 => Ok(()),
            _ => Err(format!("OpenCode did not change the {what}, so nothing was sent ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
        }
    };
    if let Some(mode) = &choice.mode {
        // Its server would also take a helper agent.
        if !modes(state, session)?.all.iter().any(|known| known.id == *mode) {
            return Err("OpenCode does not offer this mode here now, so nothing was sent.".into());
        }
        change("agent", json!({ "agent": mode }))?;
    }
    if choice.model.is_none() && choice.effort.is_none() {
        return Ok(());
    }
    let (provider, id) = choice.model.as_deref().and_then(|model| model.split_once('/')).ok_or("That is not the name of a model.")?;
    let mut model = json!({ "id": id, "providerID": provider });
    if let Some(effort) = &choice.effort {
        model["variant"] = effort.as_str().into();
    }
    change("model", json!({ "model": model }))
}

/// Hands something to the server. When none runs, `start` starts one, which opens no window. An outer error says that
/// nothing was sent, and an inner one that it may have arrived.
fn post(state: &Path, path: &str, body: Value, start: impl FnOnce() -> Res<()>) -> Res<Res<(u16, Value)>> {
    let post = || server(state).map(|server| server.request("POST", path, Some(&body.to_string()))).filter(|answer| !answer.as_ref().is_err_and(|e| gone(&**e)));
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

/// Runs a command as a turn of its own. OpenCode takes no id with one, so it could arrive twice.
fn run(state: &Path, session: &str, name: &str, args: &str) -> Res<()> {
    let body = json!({ "name": name, "text": args, "delivery": "queue" });
    let answer = post(state, &format!("/api/session/{session}/command"), body, crate::agents::start_opencode)?;
    let (status, answer) = answer.map_err(|e| format!("OpenCode did not answer: {e}. This may have arrived. Check the session before you send it again."))?;
    match status {
        200..=299 => Ok(()),
        _ => Err(format!("OpenCode refused the command ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
    }
}

/// Queues a follow-up, or with `now` has the running turn read it after its present step; without one, that begins a turn
/// too. OpenCode takes one message id only once, so the same `key` never arrives twice. Starts the server when none runs.
/// With a `choice` the session changes its model or its mode first.
pub fn send(state: &Path, session: &str, key: &str, text: &str, now: bool, pictures: &[Sent], choice: &Choice) -> Res<()> {
    if *choice != Choice::default() {
        switch(state, session, choice)?;
    }
    // Here a command is a request of its own: in a prompt it would be plain text.
    if let Some((name, args)) = crate::command(text) {
        return run(state, session, name, args);
    }
    let now = now || held(&COPIES).remove(session);
    let mut body = json!({ "id": format!("msg_{key}"), "text": text, "delivery": if now { "steer" } else { "queue" } });
    if !pictures.is_empty() {
        body["files"] = pictures.iter().map(|(mime, data)| json!({ "uri": format!("data:{mime};base64,{data}"), "name": "picture" })).collect();
    }
    let (status, answer) = post(state, &format!("/api/session/{session}/prompt"), body, crate::agents::start_opencode)?
        .map_err(|e| format!("OpenCode did not answer: {e}. This may have arrived. You can send it again, it does not arrive twice."))?;
    match status {
        200 => Ok(()),
        409 => Err(IdTaken.into()),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(format!("OpenCode refused the follow-up ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
    }
}

/// Ends the turn that `Server::turn` named. OpenCode stops whatever runs, so AgentMind looks first whether it still is that
/// one. False when it was over before.
// shortcut: a turn that begins between the two questions would be stopped, name the turn when OpenCode takes one.
pub fn stop(state: &Path, session: &str, turn: &str) -> Res<bool> {
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    if server.turn(session)? != turn {
        return Ok(false);
    }
    let (status, answer) = server.request("POST", &format!("/api/session/{session}/interrupt"), Some("{}"))?;
    match status {
        200..=299 => Ok(answer["interrupted"] == true),
        _ => Err(format!("OpenCode did not stop ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
    }
}

/// Copies a session with all it holds, or with all that stands before one message, and returns the copy's id. No model is
/// asked.
pub fn fork(state: &Path, session: &str, before: Option<&str>) -> Res<String> {
    let body = before.map_or_else(|| json!({}), |message| json!({ "before": message }));
    let (status, answer) = post(state, &format!("/api/session/{session}/fork"), body, crate::agents::start_opencode)?
        .map_err(|e| format!("OpenCode did not answer: {e}. It may have made the copy all the same, without your text."))?;
    match status {
        200 => {
            let copy = answer["data"]["id"].as_str().filter(|id| crate::is_id(id)).ok_or("OpenCode did not say which session the copy is.")?;
            held(&COPIES).insert(copy.into());
            Ok(copy.into())
        }
        404 if before.is_some() => Err("OpenCode does not know this message any more.".into()),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(format!("OpenCode could not fork the session ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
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

    /// A name for the turn that runs. OpenCode gives a turn none, so it is the end of the turn before, which stays the same
    /// until this one ends too.
    fn turn(&self, session: &str) -> Res<String> {
        let ended = self.get(&format!("/api/session/{session}/message?limit=1&order=desc&type=idle"))?;
        Ok(ended["data"][0]["id"].as_str().unwrap_or("first").into())
    }

    /// One HTTP/1.1 request to the local server, without a library: the answer is small JSON.
    fn request(&self, method: &str, path: &str, body: Option<&str>) -> Res<(u16, Value)> {
        let stream = self.open(method, path, body)?;
        let mut answer = Vec::new();
        if stream.take(LARGEST).read_to_end(&mut answer)? as u64 == LARGEST {
            return Err("the answer is too large".into());
        }
        let (status, body) = parse(&answer).ok_or("the connection ended too early")?;
        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
    }

    /// Sends a request. What can be read then is the answer.
    fn open(&self, method: &str, path: &str, body: Option<&str>) -> Res<Timed<TcpStream>> {
        let address = self.url.strip_prefix("http://").ok_or("OpenCode's service file names no local address")?;
        let mut stream = connect(address, self.ends)?;
        let auth = data_encoding::BASE64.encode(format!("opencode:{}", self.password).as_bytes());
        let body = body.unwrap_or_default();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Basic {auth}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        Ok(stream)
    }
}

/// The status and body of an HTTP answer read to its end, whether chunked or not.
fn parse(answer: &[u8]) -> Option<(u16, Vec<u8>)> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let (head, mut body) = (String::from_utf8_lossy(&answer[..split]).to_lowercase(), answer[split + 4..].to_vec());
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    if head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
        let (mut rest, mut joined) = (&body[..], Vec::new());
        while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
            let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..end]).trim().split(';').next()?, 16).ok()?;
            // The size can be any number, so nothing is added to it.
            let Some(chunk) = rest[end + 2..].get(..size).filter(|chunk| !chunk.is_empty()) else { break };
            joined.extend_from_slice(chunk);
            rest = rest[end + 2..][size..].get(2..).unwrap_or_default();
        }
        body = joined;
    }
    Some((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn answers_are_read_plain_and_chunked() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse(plain).unwrap(), (200, b"{}".to_vec()));
        let chunked = b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n2\r\n\"}\r\n0\r\n\r\n";
        assert_eq!(parse(chunked).unwrap(), (404, b"{\"a\"}".to_vec()));
        assert!(parse(b"nonsense").is_none());
        let endless = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n{}\r\n";
        assert_eq!(parse(endless).unwrap(), (200, Vec::new()));
    }

    /// A stand-in server and its service file. `answer` gets the first line and the body of every request, and gives a
    /// status and a body, or None to break the connection.
    fn serve(name: &str, answer: impl Fn(&str, &str) -> Option<(u16, Value)> + Send + 'static) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(dir.join("service.json"), json!({ "url": url, "password": "quokka-77" }).to_string()).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = BufReader::new(stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    stream.read_line(&mut head).unwrap();
                }
                let length: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")?.parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let expected = format!("Authorization: Basic {}", data_encoding::BASE64.encode(b"opencode:quokka-77"));
                let answer = match head.contains(&expected) {
                    true => answer(head.lines().next().unwrap(), &String::from_utf8_lossy(&body)),
                    false => Some((401, json!({ "message": "no" }))),
                };
                let Some((status, answer)) = answer else { continue };
                let answer = answer.to_string();
                // The client may have hung up on an answer that is too large.
                let _ = write!(stream.get_mut(), "HTTP/1.1 {status} Made up\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
            }
        });
        dir
    }

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
    }

    fn one(id: &str) -> Value {
        json!({ "data": [{ "id": id, "time": { "updated": now() }, "location": { "directory": "/w" } }] })
    }

    #[test]
    fn sessions_come_from_the_server_and_follow_ups_are_queued_there() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("list", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            Some(match () {
                _ if line.starts_with("GET /api/session?") => (200, json!({ "data": [
                    { "id": "ses_a", "time": { "updated": now() }, "location": { "directory": "/w" } },
                    { "id": "ses_old", "time": { "updated": 1 }, "location": { "directory": "/o" } },
                    { "id": "ses_child", "parentID": "ses_a", "time": { "updated": now() } },
                    { "id": "ses_grandchild", "parentID": "ses_child", "time": { "updated": now() } },
                    { "id": "ses_asks", "time": { "updated": now() }, "location": { "directory": "/q" } },
                    { "id": "ses_busy", "time": { "updated": 1 }, "location": { "directory": "/b" } } ] })),
                _ if line.starts_with("GET /api/session/active") => (200, json!({ "data": { "ses_busy": {}, "ses_grandchild": {}, "ses_asks": {} } })),
                _ if line.starts_with("GET /api/session/ses_grandchild/permission ") => (200, json!({ "data": [{ "id": "per_1" }] })),
                _ if line.starts_with("GET /api/session/ses_asks/form ") => (200, json!({ "data": [{ "id": "frm_1" }] })),
                _ if line.contains("/permission ") || line.contains("/form ") => (200, json!({ "data": [] })),
                _ if line.starts_with("POST /api/session/ses_a/prompt") => (200, json!({})),
                _ => (404, json!({ "name": "SessionNotFoundError" })),
            })
        });
        let service = std::fs::read_to_string(dir.join("service.json")).unwrap();
        std::fs::write(dir.join("service.json"), service.replace("quokka-77", "wrong")).unwrap();
        assert!(sessions(&dir, &[]).is_err(), "a refused list is no list");
        let error = send(&dir, "ses_a", "k", "hi", false, &[], &Choice::default()).unwrap_err().to_string();
        assert!(error.contains("401") && !error.contains("wrong"), "{error}");

        std::fs::write(dir.join("service.json"), service).unwrap();
        let listed = |finished: &[&str]| {
            let finished: Vec<_> = finished.iter().map(|id| (id.to_string(), "/kept".to_string())).collect();
            let mut got: Vec<_> = sessions(&dir, &finished).unwrap().into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you)).collect();
            got.sort();
            got
        };
        // One that is older than a day, and one that is older than the fifty in the list.
        let finished: Vec<_> = listed(&["ses_old", "ses_older"]).into_iter().filter(|s| s.0.starts_with("ses_old")).collect();
        assert_eq!(finished, [("ses_old".into(), "/o".into(), Some(false), None), ("ses_older".into(), "/kept".into(), Some(false), None)]);
        let got = listed(&[]);
        assert_eq!(got, [
            ("ses_a".into(), "/w".into(), Some(false), Some("It needs your permission to continue.".into())),
            ("ses_asks".into(), "/q".into(), Some(true), Some("It asked you a question.".into())),
            ("ses_busy".into(), "/b".into(), Some(true), None),
        ]);
        send(&dir, "ses_a", "k0", "stop there", true, &[], &Choice::default()).unwrap();
        send(&dir, "ses_a", "k3", "what is this", false, &[("image/png", "b25l".into())], &Choice::default()).unwrap();
        send(&dir, "ses_a", "k1", "do this next", false, &[], &Choice::default()).unwrap();
        assert!(send(&dir, "ses_gone", "k2", "hi", false, &[], &Choice::default()).unwrap_err().to_string().contains("does not know this session"));
        std::fs::remove_dir_all(&dir).unwrap();

        let requests = requests.lock().unwrap();
        let sent = requests.iter().rfind(|r| r.starts_with("POST /api/session/ses_a/prompt")).unwrap();
        let body: Value = serde_json::from_str(sent.splitn(4, ' ').nth(3).unwrap()).unwrap();
        assert_eq!(body, json!({ "id": "msg_k1", "text": "do this next", "delivery": "queue" }));
        let body = |key: &str| serde_json::from_str::<Value>(requests.iter().find(|r| r.contains(key)).unwrap().splitn(4, ' ').nth(3).unwrap()).unwrap();
        assert_eq!(body("msg_k3")["files"], json!([{ "name": "picture", "uri": "data:image/png;base64,b25l" }]));
        assert!(requests.iter().any(|r| r.contains("msg_k0") && r.contains(r#""delivery":"steer""#)));
        assert!(requests.iter().all(|r| !r.contains("quokka-77")), "the password is only in the header, never in a path");
    }

    #[test]
    fn a_command_runs_through_a_request_of_its_own() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("command", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            match () {
                _ if line.starts_with("GET /api/session/ses_a ") => Some((200, json!({ "data": { "location": { "directory": "/my shop/é" } } }))),
                _ if line.starts_with("GET /api/command?") => Some((200, json!({ "data": [{ "name": "review", "description": "Look" }, { "name": "notes" }] }))),
                _ if body.contains("\"gone\"") => Some((404, json!({ "message": "Command not found: gone" }))),
                _ if body.contains("\"lost\"") => None,
                _ => Some((204, Value::Null)),
            }
        });
        let command = |name: &str, about: &str| crate::Command { name: name.into(), about: about.into() };
        assert_eq!(commands(&dir, "ses_a").unwrap(), [command("review", "Look"), command("notes", "")]);
        send(&dir, "ses_a", "k", "/review the cart", false, &[], &Choice::default()).unwrap();
        assert!(send(&dir, "ses_a", "k", "/gone", false, &[], &Choice::default()).unwrap_err().to_string().contains("(404): Command not found"));
        let lost = send(&dir, "ses_a", "k", "/lost", false, &[], &Choice::default()).unwrap_err().to_string();
        assert!(lost.contains("may have arrived") && !lost.contains("twice"), "{lost}");
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        assert!(requests[1].starts_with("GET /api/command?location%5Bdirectory%5D=%2Fmy%20shop%2F%C3%A9 "), "{}", requests[1]);
        let body: Value = serde_json::from_str(requests[2].strip_prefix("POST /api/session/ses_a/command HTTP/1.1 ").unwrap()).unwrap();
        assert_eq!(body, json!({ "name": "review", "text": "the cart", "delivery": "queue" }));
    }

    #[test]
    fn a_session_changes_its_mode_before_it_gets_the_text() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("mode", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            let agent = |id: &str, mode: &str, hidden: bool| json!({ "id": id, "name": id.to_uppercase(), "description": "Does this. And that.", "mode": mode, "hidden": hidden });
            Some(match () {
                _ if line.starts_with("GET /api/session/ses_a ") => (200, json!({ "data": { "location": { "directory": "/w" }, "agent": "build" } })),
                _ if line.starts_with("GET /api/agent?location%5Bdirectory%5D=%2Fw ") => {
                    (200, json!({ "data": [agent("build", "primary", false), agent("mine", "all", false), agent("explore", "subagent", false), agent("title", "primary", true)] }))
                }
                _ => (200, json!({})),
            })
        });
        let mode = |id: &str| Mode { id: id.into(), name: id.to_uppercase(), about: "Does this".into() };
        assert_eq!(modes(&dir, "ses_a").unwrap(), Modes { now: Some(mode("build")), all: vec![mode("build"), mode("mine")] });
        requests.lock().unwrap().clear();
        let with = |id: &str| Choice { mode: Some(id.into()), ..Choice::default() };
        send(&dir, "ses_a", "k", "hi", false, &[], &with("mine")).unwrap();
        assert!(send(&dir, "ses_a", "k2", "never", false, &[], &with("explore")).unwrap_err().to_string().contains("does not offer this mode"));
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        let posts: Vec<_> = requests.iter().filter_map(|line| line.strip_prefix("POST /api/session/ses_a/")).collect();
        assert_eq!(posts.len(), 2, "{posts:?}");
        assert!(posts[0] == r#"agent HTTP/1.1 {"agent":"mine"}"# && posts[1].starts_with("prompt "));
    }

    #[test]
    fn a_session_changes_its_model_before_it_gets_the_text() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("model", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            Some(match () {
                _ if line.starts_with("GET /api/session/ses_a ") => (200, json!({ "data": { "location": { "directory": "/w" }, "model": { "providerID": "near", "id": "glm-6" } } })),
                _ if line.starts_with("GET /api/model?location%5Bdirectory%5D=%2Fw ") => (200, json!({ "data": [
                    { "id": "gpt-6-sol", "providerID": "far", "variants": [{ "id": "low" }, { "id": "a b" }, { "id": "high" }], "experimental": { "defaultVariant": "low" } },
                    { "id": "glm-6", "providerID": "far" }, { "id": "glm-6", "providerID": "near", "variants": [] },
                    { "id": "gone", "providerID": "far", "enabled": false }, { "id": "--odd x", "providerID": "far" } ] })),
                _ if body.contains("unknown") => (404, json!({ "message": "Model not found" })),
                _ if line.contains("/model ") => (204, Value::Null),
                _ => (200, json!({})),
            })
        });
        let listed: Vec<_> = models(&dir, "ses_a").unwrap().into_iter().map(|m| (m.id, m.name, m.efforts, m.effort)).collect();
        let efforts = vec!["low".to_string(), "high".into()];
        assert_eq!(listed, [
            ("near/glm-6".into(), "GLM 6 (near)".into(), vec![], None),
            ("far/gpt-6-sol".into(), "GPT 6 Sol".into(), efforts, Some("low".into())),
            ("far/glm-6".into(), "GLM 6 (far)".into(), vec![], None),
        ]);
        requests.lock().unwrap().clear();
        send(&dir, "ses_a", "k", "hi", false, &[], &Choice::new(Some("far/gpt-6-sol"), Some("high"))).unwrap();
        let refused = send(&dir, "ses_a", "k2", "never", false, &[], &Choice::new(Some("far/unknown"), None)).unwrap_err().to_string();
        assert!(refused.contains("nothing was sent (404): Model not found"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        let model = requests[0].strip_prefix("POST /api/session/ses_a/model HTTP/1.1 ").unwrap();
        assert_eq!(serde_json::from_str::<Value>(model).unwrap(), json!({ "model": { "providerID": "far", "id": "gpt-6-sol", "variant": "high" } }));
        assert!(requests[1].starts_with("POST /api/session/ses_a/prompt ") && requests.len() == 3, "{requests:?}");
    }

    #[test]
    fn a_fork_is_a_copy_and_its_first_message_waits_in_the_queue() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("fork", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            Some(match () {
                _ if line.starts_with("POST /api/session/ses_a/fork ") => (200, json!({ "data": { "id": "ses_copy" } })),
                _ if line.starts_with("POST /api/session/ses_copy/prompt ") => (200, json!({})),
                _ if line.starts_with("POST /api/session/ses_odd/fork ") => (200, json!({ "data": { "id": "../x" } })),
                _ => (404, json!({})),
            })
        });
        let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
        for id in ["ses_a", "ses_odd", "ses_gone", "--x"] {
            store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?1, '/w', '', 0)", [id]).unwrap();
        }
        let homes = crate::Homes { opencode: dir.clone(), ..Default::default() };
        let fork = |id: &str, text| crate::fork(&store, &homes, Agent::OpenCode, id, text).map_err(|e| e.to_string());
        assert_eq!(fork("ses_a", "try the other way").unwrap(), "ses_copy");
        assert_eq!(crate::queued(&store, "ses_copy").unwrap()[0].text, "try the other way");
        assert!(fork("ses_a", " ").is_err() && fork("ses_odd", "x").unwrap_err().contains("which session"));
        assert!(fork("ses_gone", "x").unwrap_err().contains("does not know"));
        assert!(fork("ses_unknown", "x").unwrap_err().contains("not on this computer") && fork("--x", "x").is_err());
        assert_eq!(super::fork(&dir, "ses_a", Some("msg_2")).unwrap(), "ses_copy");
        for key in ["k", "l"] {
            send(&dir, "ses_copy", key, "hi", false, &[], &Choice::default()).unwrap();
        }
        assert!(super::fork(&dir, "ses_gone", Some("msg_2")).unwrap_err().to_string().contains("this message"));
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0], "POST /api/session/ses_a/fork HTTP/1.1 {}");
        assert_eq!(requests[3], r#"POST /api/session/ses_a/fork HTTP/1.1 {"before":"msg_2"}"#);
        assert!(requests[4].contains(r#""steer""#) && requests[5].contains(r#""queue""#), "the first message goes along with OpenCode's note");
        assert_eq!(requests.len(), 7, "nothing is asked without text, for an unknown session or a strange id");
    }

    #[test]
    fn a_stop_ends_only_the_turn_it_was_meant_for_and_the_queue_waits() {
        let (requests, runs) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new("i1")));
        let (log, ended) = (requests.clone(), runs.clone());
        let dir = serve("stop", move |line, _| {
            log.lock().unwrap().push(line.to_string());
            Some(match () {
                _ if line.starts_with("GET /api/session/ses_a/message?limit=1&order=desc&type=idle ") => (200, json!({ "data": [{ "id": *ended.lock().unwrap() }] })),
                _ if line.starts_with("POST /api/session/ses_a/interrupt ") => (200, json!({ "interrupted": true })),
                _ => (404, json!({})),
            })
        });
        let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
        store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('opencode.db#ses_a', 0, 'ses_a', '/w', '', 0)", []).unwrap();
        let homes = crate::Homes { opencode: dir.clone(), ..Default::default() };
        let stop = |session: &str, turn: &str| crate::stop(&store, &homes, session, turn).map_err(|e| e.to_string());
        let stopped = || agentmind::turns::stopped(&store.conn, "ses_a").unwrap();
        // The turn is over, and the next one runs.
        stop("ses_a", "i0").unwrap();
        assert!(!stopped() && requests.lock().unwrap().iter().all(|line| line.starts_with("GET ")));
        assert!(stop("ses_b", "i1").unwrap_err().contains("not on this computer") && stop("ses_a", "a\nb").is_err());
        stop("ses_a", "i1").unwrap();
        assert!(stopped() && requests.lock().unwrap().last().unwrap().starts_with("POST "));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_state_that_nobody_gives_is_unknown_and_not_idle() {
        let dir = serve("active", |line, _| Some(if line.contains("/active") { (500, json!({})) } else { (200, one("ses_a")) }));
        assert_eq!(sessions(&dir, &[]).unwrap()[0].busy, None);
        std::fs::remove_dir_all(&dir).unwrap();
        // A helper runs, and whether it waits for its user is not known.
        let dir = serve("asks", |line, _| match () {
            _ if line.contains("/active") => Some((200, json!({ "data": { "ses_child": {} } }))),
            _ if line.contains("ses_child") => None,
            _ => Some((200, json!({ "data": [{ "id": "ses_a", "time": { "updated": now() } }, { "id": "ses_child", "parentID": "ses_a" }] }))),
        });
        assert_eq!(sessions(&dir, &[]).unwrap()[0].busy, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_finished_session_goes_on_after_the_server_was_started() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("start", move |line, _| {
            log.lock().unwrap().push(line.to_string());
            Some((200, json!({})))
        });
        let (file, away) = (dir.join("service.json"), dir.join("away.json"));
        std::fs::rename(&file, &away).unwrap();
        let finished = [("ses_old".to_string(), "/o".to_string())];
        let ready = || sessions(&dir, &finished).unwrap().iter().map(|s| s.busy).collect::<Vec<_>>();
        assert_eq!(ready(), [Some(false)], "no server runs");
        std::fs::write(&file, json!({ "url": "http://127.0.0.1:1", "password": "quokka-77" }).to_string()).unwrap();
        assert_eq!(ready(), [Some(false)], "it left its address behind");
        assert!(post(&dir, "/api/session/ses_old/prompt", json!({}), || Err("no such command".into())).is_err(), "nothing was sent");
        post(&dir, "/api/session/ses_old/prompt", json!({}), || Ok(std::fs::rename(&away, &file)?)).unwrap().unwrap();
        assert_eq!(requests.lock().unwrap().len(), 1);
        post(&dir, "/api/session/ses_old/prompt", json!({}), || panic!("one runs already")).unwrap().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_server_that_does_not_answer_is_not_one_that_has_quit() {
        let dir = serve("silent", |_, _| None);
        assert!(sessions(&dir, &[]).is_err());
        std::fs::write(dir.join("service.json"), json!({ "url": "http://127.0.0.1:1", "password": "quokka-77" }).to_string()).unwrap();
        assert_eq!(sessions(&dir, &[]).unwrap(), [], "it left its address behind");
        std::fs::remove_file(dir.join("service.json")).unwrap();
        assert_eq!(sessions(&dir, &[]).unwrap(), []);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_answer_that_never_ends_is_given_up() {
        let dir = serve("flood", |_, _| Some((200, "x".repeat(LARGEST as usize + 1).into())));
        let error = server(&dir).unwrap().get("/").unwrap_err().to_string();
        assert!(error.contains("too large"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_id_that_was_refused_is_not_used_again() {
        let ids = Arc::new(Mutex::new(Vec::new()));
        let log = ids.clone();
        let dir = serve("taken", move |line, body| match () {
            _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
            _ if line.starts_with("POST") => {
                let mut ids = log.lock().unwrap();
                ids.push(serde_json::from_str::<Value>(body).unwrap()["id"].clone());
                Some((if ids.len() > 1 { 200 } else { 409 }, json!({})))
            }
            _ => Some((200, one("ses_a"))),
        });
        let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
        let homes = crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
        let id = crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
        let deliver = || crate::deliver(&store, &homes, Agent::OpenCode).unwrap();
        assert_eq!(deliver(), 0);
        crate::send_again(&store, "ses_a", id).unwrap();
        assert_eq!(deliver(), 1);
        let ids = ids.lock().unwrap();
        assert!(ids.len() == 2 && ids[0] != ids[1], "{ids:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_follow_up_whose_answer_was_lost_keeps_its_id_when_it_is_sent_again() {
        let ids = Arc::new(Mutex::new(Vec::new()));
        let log = ids.clone();
        let dir = serve("lost", move |line, body| match () {
            _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
            _ if line.starts_with("POST") => {
                let mut ids = log.lock().unwrap();
                ids.push(serde_json::from_str::<Value>(body).unwrap()["id"].clone());
                (ids.len() > 1).then(|| (200, json!({}))) // It took the first, but nobody hears so.
            }
            _ => Some((200, one("ses_a"))),
        });
        let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
        let homes = crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
        let id = crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
        let deliver = || crate::deliver(&store, &homes, Agent::OpenCode).unwrap();
        assert_eq!(deliver(), 0);
        let status = crate::queued(&store, "ses_a").unwrap()[0].status.clone();
        assert!(status.starts_with("failed: OpenCode did not answer") && status.contains("does not arrive twice") && crate::unsure(&status), "{status}");
        crate::send_again(&store, "ses_a", id).unwrap();
        assert_eq!(deliver(), 1);
        crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
        assert_eq!(deliver(), 0, "nothing shows yet that it started on the first");
        crate::tests::arrive(&store, "ses_a", "add a coupon");
        assert_eq!(deliver(), 1);
        let ids = ids.lock().unwrap();
        assert!(ids[0].as_str().unwrap().starts_with("msg_") && ids[0] == ids[1] && ids[1] != ids[2], "{ids:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stop_that_the_reader_has_not_seen_yet_holds_the_follow_up_back() {
        let ids = ["ses_done", "ses_stopped", "ses_failed", "ses_credit", "ses_spoke"];
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = sent.clone();
        let dir = serve("behind", move |line, _| match () {
            _ if line.contains("/active") => Some((200, json!({ "data": {} }))),
            _ if line.starts_with("POST") => {
                log.lock().unwrap().push(line.split('/').nth(3).unwrap().to_string());
                Some((200, json!({})))
            }
            _ => Some((200, json!({ "data": ids.map(|id| one(id)["data"][0].clone()) }))),
        });
        let theirs = dir.join("opencode.db");
        let db = rusqlite::Connection::open(&theirs).unwrap();
        db.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
             CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        let row = |id: &str, seq: i64, kind: &str, data: Value| {
            // The last one stopped long before the follow-ups were written, the others after it.
            let at = seq + if id == "ses_spoke" { 1700000000000 } else { 4102444800000 };
            db.execute("INSERT INTO session_message VALUES (?1 || ?2, ?1, ?3, ?2, ?4, ?4, ?5)", rusqlite::params![id, seq, kind, at, data.to_string()]).unwrap();
            db.execute("INSERT OR REPLACE INTO session_v2 VALUES (?1, NULL, '/w', 'Coupons', 1, ?2)", rusqlite::params![id, at]).unwrap();
        };
        let mut store = agentmind::store::Store::open(&dir.join("graph.db")).unwrap();
        for id in ids {
            row(id, 1, "user", json!({ "text": "Add coupons" }));
        }
        agentmind::opencode::read(&mut agentmind::ingest::Ingester::new(), &mut store, &theirs).unwrap();
        for id in ids {
            crate::enqueue(&store, id, "and expiry dates").unwrap();
        }
        // AgentMind is closed, and the turns end.
        row("ses_done", 2, "idle", json!({ "outcome": "succeeded" }));
        row("ses_stopped", 2, "idle", json!({ "outcome": "interrupted" }));
        row("ses_failed", 2, "idle", json!({ "outcome": "failed", "error": { "type": "provider.transport", "message": "made up" } }));
        row("ses_credit", 2, "idle", json!({ "outcome": "failed", "error": { "type": "provider.quota", "message": "made up" } }));
        row("ses_spoke", 2, "idle", json!({ "outcome": "interrupted" }));
        let homes = crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.clone(), vscode: dir.join("no") };
        assert_eq!(crate::deliver(&store, &homes, Agent::OpenCode).unwrap(), 2);
        assert_eq!(*sent.lock().unwrap(), ["ses_done", "ses_spoke"]);
        assert_eq!(agentmind::turns::paused(&store.conn).unwrap().values().filter(|pause| !pause.over).count(), 3);
        drop((store, db));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
