//! OpenCode's background server: it says which sessions run or wait, and queues follow-ups for them.
//! Everything goes over plain HTTP to the address in its service file, with the password from that file.

mod live;

pub use live::listen;

use crate::local::{LIMIT, Timed, connect};
use crate::{Agent, LiveSession, Res};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long ago a session may have changed to still count as open. OpenCode has no "closed" session: the
/// server can continue any of them, so the board shows the ones a person is likely still working with.
const RECENT: Duration = Duration::from_secs(24 * 3600);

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

/// What the server knows: every session changed lately, whether it runs, and whether it waits for a person.
pub fn sessions(state: &Path) -> Vec<LiveSession> {
    let Some(server) = server(state) else { return Vec::new() };
    let Ok(listed) = server.get("/api/session?limit=50&archived=false") else { return Vec::new() };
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
    rows()
        .filter_map(|s| {
            let id = s["id"].as_str()?;
            let busy = !running["data"][id].is_null();
            let needs_you = waiting.get(id).map(|what| what.to_string());
            let recent = s["time"]["updated"].as_f64().is_some_and(|ms| now - ms < RECENT.as_millis() as f64);
            if !(recent || busy || needs_you.is_some()) || s["parentID"].is_string() {
                return None;
            }
            Some(LiveSession {
                agent: Agent::OpenCode,
                session: id.to_string(),
                cwd: s["location"]["directory"].as_str().unwrap_or_default().to_string(),
                // Without an answer it is unknown, and nothing is sent.
                busy: (busy || running["data"].is_object() && !unsure.contains(id)).then_some(busy),
                started_at: None,
                needs_you,
                can_send: true,
                blocked: None,
            })
        })
        .collect()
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
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    let found = server.get(&format!("/api/session/{session}"))?;
    let folder = found["data"]["location"]["directory"].as_str().ok_or("OpenCode does not say where this session is")?;
    let folder: String = folder.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    let listed = server.get(&format!("/api/command?location%5Bdirectory%5D={folder}"))?;
    let command = |row: &Value| Some(crate::Command { name: row["name"].as_str()?.into(), about: row["description"].as_str().unwrap_or_default().into() });
    Ok(listed["data"].as_array().into_iter().flatten().filter_map(command).collect())
}

/// Runs a command as a turn of its own. OpenCode takes no id with one, so it could arrive twice.
fn run(server: &Server, session: &str, name: &str, args: &str) -> Res<()> {
    let body = json!({ "name": name, "text": args, "delivery": "queue" });
    let answer = server.request("POST", &format!("/api/session/{session}/command"), Some(&body.to_string()));
    let (status, answer) = answer.map_err(|e| format!("OpenCode did not answer: {e}. This may have arrived. Check the session before you send it again."))?;
    match status {
        200..=299 => Ok(()),
        _ => Err(format!("OpenCode refused the command ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
    }
}

/// Queues a follow-up. `delivery: queue` is always set, because the default joins the running turn. OpenCode takes one
/// message id only once, so the same `key` never arrives twice.
pub fn send(state: &Path, session: &str, key: &str, text: &str) -> Res<()> {
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    // Here a command is a request of its own: in a prompt it would be plain text.
    if let Some((name, args)) = crate::command(text) {
        return run(&server, session, name, args);
    }
    let body = json!({ "id": format!("msg_{key}"), "text": text, "delivery": "queue" });
    let (status, answer) = server
        .request("POST", &format!("/api/session/{session}/prompt"), Some(&body.to_string()))
        .map_err(|e| format!("OpenCode did not answer: {e}. You can send this again, it does not arrive twice."))?;
    match status {
        200 => Ok(()),
        409 => Err(IdTaken.into()),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(format!("OpenCode refused the follow-up ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
    }
}

/// Copies a session with all it holds and returns the copy's id. No model is asked.
pub fn fork(state: &Path, session: &str) -> Res<String> {
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    let (status, answer) = server
        .request("POST", &format!("/api/session/{session}/fork"), Some("{}"))
        .map_err(|e| format!("OpenCode did not answer: {e}. It may have made the copy all the same, without your text."))?;
    match status {
        200 => Ok(answer["data"]["id"].as_str().filter(|id| crate::is_id(id)).ok_or("OpenCode did not say which session the copy is.")?.into()),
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
    use std::sync::{Arc, Mutex};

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
        assert!(sessions(&dir).is_empty(), "a refused list is no list");
        let error = send(&dir, "ses_a", "k", "hi").unwrap_err().to_string();
        assert!(error.contains("401") && !error.contains("wrong"), "{error}");

        std::fs::write(dir.join("service.json"), service).unwrap();
        let mut got: Vec<_> = sessions(&dir).into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you)).collect();
        got.sort();
        assert_eq!(got, [
            ("ses_a".into(), "/w".into(), Some(false), Some("It needs your permission to continue.".into())),
            ("ses_asks".into(), "/q".into(), Some(true), Some("It asked you a question.".into())),
            ("ses_busy".into(), "/b".into(), Some(true), None),
        ]);
        send(&dir, "ses_a", "k1", "do this next").unwrap();
        assert!(send(&dir, "ses_gone", "k2", "hi").unwrap_err().to_string().contains("does not know this session"));
        std::fs::remove_dir_all(&dir).unwrap();

        let requests = requests.lock().unwrap();
        let sent = requests.iter().rfind(|r| r.starts_with("POST /api/session/ses_a/prompt")).unwrap();
        let body: Value = serde_json::from_str(sent.splitn(4, ' ').nth(3).unwrap()).unwrap();
        assert_eq!(body, json!({ "id": "msg_k1", "text": "do this next", "delivery": "queue" }));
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
        send(&dir, "ses_a", "k", "/review the cart").unwrap();
        assert!(send(&dir, "ses_a", "k", "/gone").unwrap_err().to_string().contains("(404): Command not found"));
        let lost = send(&dir, "ses_a", "k", "/lost").unwrap_err().to_string();
        assert!(lost.contains("may have arrived") && !lost.contains("twice"), "{lost}");
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        assert!(requests[1].starts_with("GET /api/command?location%5Bdirectory%5D=%2Fmy%20shop%2F%C3%A9 "), "{}", requests[1]);
        let body: Value = serde_json::from_str(requests[2].strip_prefix("POST /api/session/ses_a/command HTTP/1.1\r\n ").unwrap()).unwrap();
        assert_eq!(body, json!({ "name": "review", "text": "the cart", "delivery": "queue" }));
    }

    #[test]
    fn a_fork_is_a_copy_and_its_first_message_waits_in_the_queue() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let dir = serve("fork", move |line, body| {
            log.lock().unwrap().push(format!("{line} {body}"));
            Some(match () {
                _ if line.starts_with("POST /api/session/ses_a/fork ") => (200, json!({ "data": { "id": "ses_copy" } })),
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
        std::fs::remove_dir_all(&dir).unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0], "POST /api/session/ses_a/fork HTTP/1.1 {}");
        assert_eq!(requests.len(), 3, "nothing is asked without text, for an unknown session or a strange id");
    }

    #[test]
    fn a_state_that_nobody_gives_is_unknown_and_not_idle() {
        let dir = serve("active", |line, _| Some(if line.contains("/active") { (500, json!({})) } else { (200, one("ses_a")) }));
        assert_eq!(sessions(&dir)[0].busy, None);
        std::fs::remove_dir_all(&dir).unwrap();
        // A helper runs, and whether it waits for its user is not known.
        let dir = serve("asks", |line, _| match () {
            _ if line.contains("/active") => Some((200, json!({ "data": { "ses_child": {} } }))),
            _ if line.contains("ses_child") => None,
            _ => Some((200, json!({ "data": [{ "id": "ses_a", "time": { "updated": now() } }, { "id": "ses_child", "parentID": "ses_a" }] }))),
        });
        assert_eq!(sessions(&dir)[0].busy, None);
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
        assert_eq!(crate::deliver(&store, &homes).unwrap(), 0);
        crate::send_again(&store, "ses_a", id).unwrap();
        assert_eq!(crate::deliver(&store, &homes).unwrap(), 1);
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
        assert_eq!(crate::deliver(&store, &homes).unwrap(), 0);
        let status = crate::queued(&store, "ses_a").unwrap()[0].status.clone();
        assert!(status.starts_with("failed: OpenCode did not answer") && status.contains("does not arrive twice"), "{status}");
        crate::send_again(&store, "ses_a", id).unwrap();
        assert_eq!(crate::deliver(&store, &homes).unwrap(), 1);
        crate::enqueue(&store, "ses_a", "add a coupon").unwrap();
        assert_eq!(crate::deliver(&store, &homes).unwrap(), 1);
        let ids = ids.lock().unwrap();
        assert!(ids[0].as_str().unwrap().starts_with("msg_") && ids[0] == ids[1] && ids[1] != ids[2], "{ids:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
