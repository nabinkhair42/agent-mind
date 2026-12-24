//! OpenCode's background server: it says which sessions run or wait, and queues follow-ups for them.
//! Everything goes over plain HTTP to the address in its service file, with the password from that file.

use crate::{Agent, LiveSession, Res};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

/// How long ago a session may have changed to still count as open. OpenCode has no "closed" session: the
/// server can continue any of them, so the board shows the ones a person is likely still working with.
const RECENT: Duration = Duration::from_secs(24 * 3600);

struct Server {
    url: String,
    password: String,
}

/// The server's address and password, or None when it is not running. The password is a secret: it never
/// leaves this module, not even in an error.
fn server(state: &Path) -> Option<Server> {
    let file: Value = serde_json::from_slice(&std::fs::read(state.join("service.json")).ok()?).ok()?;
    let url = file["url"].as_str()?.to_string();
    let password = file["password"].as_str()?.to_string();
    Some(Server { url, password })
}

/// What the server knows: every session changed lately, whether it runs, and whether it waits for a person.
pub fn sessions(state: &Path) -> Vec<LiveSession> {
    let Some(server) = server(state) else { return Vec::new() };
    let Ok(listed) = server.get("/api/session?limit=50&archived=false") else { return Vec::new() };
    let running = server.get("/api/session/active").unwrap_or_default();
    let asks = |id: &str, what: &str| {
        let answer = server.get(&format!("/api/session/{id}/{what}")).unwrap_or_default();
        answer["data"].as_array().is_some_and(|open| !open.is_empty())
    };
    // Only a running session can wait. What a helper agent asks counts for the session that started it.
    let mut waiting = HashMap::new();
    for s in listed["data"].as_array().into_iter().flatten() {
        let Some(id) = s["id"].as_str().filter(|id| !running["data"][id].is_null()) else { continue };
        let what = match () {
            _ if asks(id, "permission") => "It needs your permission to continue.",
            _ if asks(id, "form") => "It asked you a question.",
            _ => continue,
        };
        waiting.insert(s["parentID"].as_str().unwrap_or(id), what);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.);
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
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
                busy: Some(busy),
                started_at: None,
                needs_you,
                can_send: true,
                blocked: None,
            })
        })
        .collect()
}

/// Queues a follow-up. `delivery: queue` is always set, because the default joins the running turn.
pub fn send(state: &Path, session: &str, text: &str) -> Res<()> {
    let server = server(state).ok_or("OpenCode's background server is not running on this computer.")?;
    let body = json!({ "text": text, "delivery": "queue" });
    let (status, answer) = server.request("POST", &format!("/api/session/{session}/prompt"), Some(&body.to_string()))?;
    match status {
        200 => Ok(()),
        404 => Err("OpenCode does not know this session on this computer. Open it in OpenCode first.".into()),
        _ => Err(format!("OpenCode refused the follow-up ({status}): {}", answer["message"].as_str().unwrap_or_default()).into()),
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
        let address = self.url.strip_prefix("http://").ok_or("OpenCode's service file names no local address")?;
        let socket = std::net::ToSocketAddrs::to_socket_addrs(address)?.next().ok_or("OpenCode's service file names no local address")?;
        let mut stream = TcpStream::connect_timeout(&socket, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let auth = data_encoding::BASE64.encode(format!("opencode:{}", self.password).as_bytes());
        let body = body.unwrap_or_default();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Basic {auth}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer)?;
        let (status, body) = parse(&answer).ok_or("OpenCode sent an answer that is not HTTP")?;
        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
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
            if size == 0 || rest.len() < end + 2 + size {
                break;
            }
            joined.extend_from_slice(&rest[end + 2..end + 2 + size]);
            rest = rest.get(end + 2 + size + 2..).unwrap_or_default();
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
    }

    /// A stand-in server with the same answers as OpenCode's. It records every request it gets.
    fn server(requests: Arc<Mutex<Vec<String>>>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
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
                let line = head.lines().next().unwrap().to_string();
                requests.lock().unwrap().push(format!("{line} {}", String::from_utf8_lossy(&body)));
                let expected = format!("Authorization: Basic {}", data_encoding::BASE64.encode(b"opencode:quokka-77"));
                let (status, answer) = match () {
                    _ if !head.contains(&expected) => ("401 Unauthorized", json!({ "message": "no" }).to_string()),
                    _ if line.starts_with("GET /api/session?") => ("200 OK", json!({ "data": [
                        { "id": "ses_a", "time": { "updated": now }, "location": { "directory": "/w" } },
                        { "id": "ses_old", "time": { "updated": 1 }, "location": { "directory": "/o" } },
                        { "id": "ses_child", "parentID": "ses_a", "time": { "updated": now } },
                        { "id": "ses_asks", "time": { "updated": now }, "location": { "directory": "/q" } },
                        { "id": "ses_busy", "time": { "updated": 1 }, "location": { "directory": "/b" } } ] }).to_string()),
                    _ if line.starts_with("GET /api/session/active") => ("200 OK", json!({ "data": { "ses_busy": { "type": "running" }, "ses_child": { "type": "running" }, "ses_asks": { "type": "running" } } }).to_string()),
                    _ if line.starts_with("GET /api/session/ses_child/permission ") => ("200 OK", json!({ "data": [{ "id": "per_1" }] }).to_string()),
                    _ if line.starts_with("GET /api/session/ses_asks/form ") => ("200 OK", json!({ "data": [{ "id": "frm_1" }] }).to_string()),
                    _ if line.contains("/permission ") || line.contains("/form ") => ("200 OK", json!({ "data": [] }).to_string()),
                    _ if line.starts_with("POST /api/session/ses_a/prompt") => ("200 OK", "{}".into()),
                    _ => ("404 Not Found", json!({ "name": "SessionNotFoundError" }).to_string()),
                };
                let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
                stream.get_mut().write_all(reply.as_bytes()).unwrap();
            }
        });
        port
    }

    #[test]
    fn sessions_come_from_the_server_and_follow_ups_are_queued_there() {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let port = server(requests.clone());
        let service = |password: &str| json!({ "url": format!("http://127.0.0.1:{port}"), "password": password }).to_string();
        std::fs::write(dir.join("service.json"), service("wrong")).unwrap();
        assert!(sessions(&dir).is_empty(), "a refused list is no list");
        let error = send(&dir, "ses_a", "hi").unwrap_err().to_string();
        assert!(error.contains("401") && !error.contains("wrong"), "{error}");

        std::fs::write(dir.join("service.json"), service("quokka-77")).unwrap();
        let mut got: Vec<_> = sessions(&dir).into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you)).collect();
        got.sort();
        assert_eq!(got, [
            ("ses_a".into(), "/w".into(), Some(false), Some("It needs your permission to continue.".into())),
            ("ses_asks".into(), "/q".into(), Some(true), Some("It asked you a question.".into())),
            ("ses_busy".into(), "/b".into(), Some(true), None),
        ]);
        send(&dir, "ses_a", "do this next").unwrap();
        assert!(send(&dir, "ses_gone", "hi").unwrap_err().to_string().contains("does not know this session"));
        std::fs::remove_dir_all(&dir).unwrap();

        let requests = requests.lock().unwrap();
        let sent = requests.iter().rfind(|r| r.starts_with("POST /api/session/ses_a/prompt")).unwrap();
        let body: Value = serde_json::from_str(sent.splitn(4, ' ').nth(3).unwrap()).unwrap();
        assert_eq!(body, json!({ "text": "do this next", "delivery": "queue" }));
        assert!(requests.iter().all(|r| !r.contains("quokka-77")), "the password is only in the header, never in a path");
    }
}
