//! What an OpenCode session does at this moment, from the stream of events its server gives to everybody.

use super::{LARGEST, Server, server};
use crate::local::{LIMIT, Timed, wait};
use crate::{Res, Tell};
use agentmind::live::{Did, Permission, now, permission, uses};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// The server says at least every 15 seconds that it is still there.
const SILENCE: Duration = Duration::from_secs(40);

pub fn listen(state: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    let Some(mut server) = server(state) else { return Ok(false) };
    let mut events = Events::open(&server)?;
    // First the stream and then what runs already, so nothing is missed in between. The first event is the server's own.
    while events.next()?.is_none() {}
    let mut told = Session { id: session.into(), ..Session::default() };
    let mut new = told.joined(&server)?;
    let mut read = Instant::now();
    loop {
        // Events of other sessions can come without a pause, so it asks after these too.
        let on = if new.is_empty() { tell(None) } else { new.drain(..).all(|did| tell(Some(did))) };
        if !on || !events.ready(&mut || tell(None))? {
            return Ok(true);
        }
        let Some(event) = events.next()? else { continue };
        new = told.event(&event);
        if new.first().is_some_and(|(did, _)| *did == Did::Began) {
            server.ends = Instant::now() + LIMIT;
            new.extend(told.named(&server));
        }
        if told.behind && read.elapsed() >= Duration::from_secs(1) {
            (server.ends, read) = (Instant::now() + LIMIT, Instant::now());
            new.extend(told.words(&server)?);
        }
    }
}

#[derive(Default)]
struct Session {
    id: String,
    /// The name and the input of each tool that runs.
    tools: HashMap<String, (String, Value)>,
    /// The texts whose beginning was before the stream. Their pieces have no place, so the server is asked for all of
    /// them again: at most once a second for words, and when it ends for a thought, which is empty there until then.
    joined: HashSet<String>,
    /// There is a new piece of such words.
    behind: bool,
}

impl Session {
    fn joined(&mut self, server: &Server) -> Res<Vec<(Did, i64)>> {
        let mut out = vec![(Did::Rested, now())];
        let running = server.get("/api/session/active")?;
        if running["data"][&self.id].is_null() {
            return Ok(out);
        }
        // Newest first, and `idle` ends the turn before.
        let messages = server.get(&format!("/api/session/{}/message?limit=50&order=desc", self.id))?;
        let turn: Vec<&Value> =
            messages["data"].as_array().into_iter().flatten().take_while(|message| message["type"] != "idle").collect();
        let began = turn
            .iter()
            .rfind(|message| message["type"] == "user")
            .and_then(|message| message["time"]["created"].as_i64());
        out.push((Did::Began, began.map_or_else(now, |ms| ms / 1000)));
        out.extend(self.named(server));
        for (id, part) in turn.into_iter().find_map(unfinished).unwrap_or_default() {
            let text = part["text"].as_str().unwrap_or_default().to_string();
            match part["type"].as_str() {
                Some("text") => out.push((Did::Says { id: id.clone(), text, more: false }, now())),
                Some("reasoning") if part["time"]["completed"].is_null() => {
                    out.push((Did::Thinks { id: id.clone(), text, more: false }, now()))
                }
                Some("tool") if matches!(part["state"]["status"].as_str(), Some("streaming" | "running")) => {
                    let name = part["name"].as_str().unwrap_or_default();
                    self.tools.insert(id.clone(), (name.into(), part["state"]["input"].clone()));
                    out.push((uses(&id, name, &part["state"]["input"]), now()));
                    continue;
                }
                _ => continue,
            }
            self.joined.insert(id);
        }
        let asks = |what: &str| server.get(&format!("/api/session/{}/{what}", self.id));
        out.extend(
            asks("permission")?["data"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|ask| (Did::Wants(self.wants(ask)), now())),
        );
        out.extend(
            asks("form")?["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|ask| Some((Did::Asks(ask["id"].as_str()?.into()), now()))),
        );
        Ok(out)
    }

    /// Nothing from an OpenCode that does not say it: then the turn cannot be stopped here.
    fn named(&self, server: &Server) -> Option<(Did, i64)> {
        Some((Did::Turn(server.turn(&self.id).ok()?), now()))
    }

    /// What it asks before it uses a tool. That can reach further than the input of the tool says, such as into another folder.
    fn wants(&self, ask: &Value) -> Permission {
        let text = |name: &str| ask[name].as_str().unwrap_or_default();
        let (id, action, more) = (text("id"), text("action"), &ask["metadata"]);
        let tool =
            self.tools.get(ask["source"]["id"].as_str().unwrap_or_default()).filter(|(_, input)| input.is_object());
        let mut asked = tool.map_or_else(|| permission(id, action, more), |(name, input)| permission(id, name, input));
        // Without the input nobody sees all of it.
        asked.open &= tool.is_some() || ask["source"].is_null();
        let on: Vec<&str> = ask["resources"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let said = |on: &&str| !on.contains('*') && asked.text.contains(on);
        if !tool.is_some_and(|(name, _)| name == action || !on.is_empty() && on.iter().all(said)) {
            asked.text += &format!("\n{action}: {}", on.join(", "));
            let more = more.as_object().filter(|_| tool.is_some()).into_iter().flatten();
            asked.text.extend(more.map(|(name, value)| {
                format!("\n{name}: {}", value.as_str().map_or_else(|| value.to_string(), String::from))
            }));
        }
        asked.text = [asked.text.trim(), text("message")].join("\n").trim().into();
        asked
    }

    /// All of the words whose beginning was missed.
    fn words(&mut self, server: &Server) -> Res<Vec<(Did, i64)>> {
        self.behind = false;
        let messages = server.get(&format!("/api/session/{}/message?limit=1&order=desc&type=assistant", self.id))?;
        let parts = messages["data"].as_array().into_iter().flatten().find_map(unfinished).unwrap_or_default();
        let known = parts.into_iter().filter(|(id, part)| part["type"] == "text" && self.joined.contains(id));
        Ok(known
            .map(|(id, part)| {
                (Did::Says { id, text: part["text"].as_str().unwrap_or_default().into(), more: false }, now())
            })
            .collect())
    }

    fn event(&mut self, event: &Value) -> Vec<(Did, i64)> {
        let data = &event["data"];
        if data["sessionID"] != self.id.as_str() && data["form"]["sessionID"] != self.id.as_str() {
            return Vec::new();
        }
        let text = |name: &str| data[name].as_str().unwrap_or_default().to_string();
        let part = |kind: &str| {
            format!("{kind}/{}/{}", text("assistantMessageID"), data["ordinal"].as_u64().unwrap_or_default())
        };
        let id = text("id");
        let kind = event["type"].as_str().unwrap_or_default();
        let did = match kind {
            "session.execution.started" => vec![Did::Began],
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                *self = Self { id: std::mem::take(&mut self.id), ..Self::default() };
                vec![Did::Over]
            }
            "session.reasoning.started" => {
                self.joined.remove(&part("reasoning"));
                vec![Did::Thinks { id: part("reasoning"), text: String::new(), more: false }]
            }
            "session.reasoning.delta" if !self.joined.contains(&part("reasoning")) => {
                vec![Did::Thinks { id: part("reasoning"), text: text("delta"), more: true }]
            }
            "session.reasoning.ended" if self.joined.remove(&part("reasoning")) => {
                vec![
                    Did::Thinks { id: part("reasoning"), text: text("text"), more: false },
                    Did::Ends(part("reasoning")),
                ]
            }
            "session.reasoning.ended" => vec![Did::Ends(part("reasoning"))],
            "session.text.started" => {
                self.joined.remove(&part("text"));
                vec![Did::Says { id: part("text"), text: String::new(), more: false }]
            }
            "session.text.delta" if self.joined.contains(&part("text")) => {
                self.behind = true;
                Vec::new()
            }
            "session.text.delta" => vec![Did::Says { id: part("text"), text: text("delta"), more: true }],
            "session.text.ended" => {
                self.joined.remove(&part("text"));
                vec![Did::Says { id: part("text"), text: text("text"), more: false }, Did::Ends(part("text"))]
            }
            "session.tool.input.started" => {
                self.tools.insert(id.clone(), (text("name"), Value::Null));
                vec![uses(&id, &text("name"), &Value::Null)]
            }
            "session.tool.called" => {
                let called = self.tools.get_mut(&id).map(|(name, input)| {
                    *input = data["input"].clone();
                    uses(&id, name, input)
                });
                called.into_iter().collect()
            }
            "session.tool.success" | "session.tool.failed" => {
                self.tools.remove(&id);
                let output = data["error"]["message"].as_str().unwrap_or_default().into();
                vec![if kind.ends_with("failed") { Did::Fails { id, output } } else { Did::Ends(id) }]
            }
            "permission.asked" => vec![Did::Wants(self.wants(data))],
            "permission.replied" => vec![Did::Ends(text("requestID"))],
            "form.created" => vec![Did::Asks(data["form"]["id"].as_str().unwrap_or_default().into())],
            "form.replied" | "form.cancelled" => vec![Did::Ends(id)],
            _ => Vec::new(),
        };
        let at = event["created"].as_i64().map_or_else(now, |ms| ms / 1000);
        did.into_iter().map(|did| (did, at)).collect()
    }
}

/// The parts of an answer that is still being written, with the ids they have in the events.
fn unfinished(message: &Value) -> Option<Vec<(String, &Value)>> {
    let mut counts = HashMap::new();
    let parts = message["content"]
        .as_array()
        .filter(|_| message["type"] == "assistant" && message["time"]["completed"].is_null())?;
    let parts = parts.iter().map(|part| {
        let kind = part["type"].as_str().unwrap_or_default();
        let count = counts.entry(kind).or_insert(0);
        *count += 1;
        let id = if kind == "tool" {
            part["id"].as_str().unwrap_or_default().into()
        } else {
            format!("{kind}/{}/{}", message["id"].as_str().unwrap_or_default(), *count - 1)
        };
        (id, part)
    });
    Some(parts.collect())
}

/// Server-sent events over HTTP, mostly in chunks.
struct Events {
    stream: BufReader<Timed<TcpStream>>,
    chunked: bool,
    /// What came and was not used yet.
    rest: Vec<u8>,
}

impl Events {
    fn open(server: &Server) -> Res<Self> {
        let mut stream = BufReader::new(server.open("GET", "/api/event", None)?);
        let (mut head, mut limited) = (String::new(), stream.by_ref().take(1 << 16));
        while !head.ends_with("\r\n\r\n") {
            if limited.read_line(&mut head)? == 0 {
                return Err("the connection ended too early".into());
            }
        }
        let head = head.to_lowercase();
        let status = head.split_whitespace().nth(1).unwrap_or_default();
        if status != "200" {
            return Err(format!("OpenCode answered {status}").into());
        }
        let chunked = head.lines().any(|line| line.starts_with("transfer-encoding:") && line.contains("chunked"));
        Ok(Self { stream, chunked, rest: Vec::new() })
    }

    /// Waits until something can be read, or gives false when `go_on` does.
    fn ready(&mut self, go_on: &mut dyn FnMut() -> bool) -> Res<bool> {
        Ok(self.rest.contains(&b'\n') || wait(&mut self.stream, SILENCE, go_on)?)
    }

    /// The next event, or None for a line that holds none.
    fn next(&mut self) -> Res<Option<Value>> {
        while !self.rest.contains(&b'\n') {
            self.more()?;
        }
        let end = self.rest.iter().position(|byte| *byte == b'\n').unwrap_or_default();
        let line: Vec<u8> = self.rest.drain(..=end).collect();
        Ok(line.strip_prefix(b"data:").map(serde_json::from_slice).transpose()?)
    }

    fn more(&mut self) -> Res<()> {
        let largest = LARGEST - self.rest.len() as u64;
        if !self.chunked {
            if self.stream.by_ref().take(largest).read_until(b'\n', &mut self.rest)? == 0 {
                return Err("the stream ended".into());
            }
            return Ok(());
        }
        let mut size = String::new();
        self.stream.by_ref().take(1 << 10).read_line(&mut size)?;
        let size = u64::from_str_radix(size.trim().split(';').next().unwrap_or_default(), 16)?;
        if size == 0 || size > largest {
            return Err("the stream ended, or sent too much".into());
        }
        let mut chunk = vec![0; size as usize + 2]; // With the line end behind it.
        self.stream.read_exact(&mut chunk)?;
        self.rest.extend_from_slice(&chunk[..size as usize]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::live::{Doing, Turn};
    use agentmind::steps::Kind;
    use serde_json::json;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn event(kind: &str, mut data: Value) -> Value {
        data["sessionID"] = data["sessionID"].as_str().unwrap_or("ses_a").into();
        json!({ "type": kind, "created": now() * 1000, "data": data })
    }

    /// A stand-in server. A turn runs there already: a thought and words whose beginnings nobody heard.
    fn serve(name: &str, events: Vec<Value>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("agentmind-opencode-live-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(dir.join("service.json"), json!({ "url": url, "password": "quokka-77" }).to_string()).unwrap();
        let asked = Arc::new(AtomicU32::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (events, asked) = (events.clone(), asked.clone());
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream);
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        stream.read_line(&mut head).unwrap();
                    }
                    let stream = stream.get_mut();
                    if head.starts_with("GET /api/event ") {
                        write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
                        let first = json!({ "type": "server.connected", "data": {} });
                        let all = [first]
                            .iter()
                            .chain(&events)
                            .map(|event| format!("data: {event}\n\n: heartbeat\n\n"))
                            .collect::<String>();
                        // A piece can end anywhere, also in the middle of an event.
                        for piece in all.as_bytes().chunks(100) {
                            write!(stream, "{:x}\r\n{}\r\n", piece.len(), String::from_utf8_lossy(piece)).unwrap();
                        }
                        // It stays open and silent.
                        return std::mem::forget(stream.try_clone().unwrap());
                    }
                    let words = ["I", "I looked"][(asked.load(Ordering::Relaxed) as usize).min(1)];
                    let answer = match () {
                        _ if head.contains("/active ") => json!({ "data": { "ses_a": {} } }),
                        _ if head.contains("&type=idle ") => json!({ "data": [{ "type": "idle", "id": "i0" }] }),
                        _ if head.contains("/message?") => {
                            asked.fetch_add(1, Ordering::Relaxed);
                            json!({ "data": [
                                { "type": "assistant", "id": "m1", "time": { "created": 6000 }, "content": [
                                    { "type": "reasoning", "text": "", "time": { "created": 6000 } }, { "type": "text", "text": words },
                                    { "type": "tool", "id": "c1", "name": "read", "state": { "status": "running", "input": { "filePath": "/shop/cart.rs" } } } ] },
                                { "type": "user", "id": "m0", "time": { "created": 5000 } },
                                { "type": "idle", "time": { "created": 4000 } },
                                { "type": "user", "time": { "created": 3000 } },
                            ] })
                        }
                        _ => json!({ "data": [] }),
                    }
                    .to_string();
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
                });
            }
        });
        dir
    }

    #[test]
    fn a_page_joins_in_the_middle_of_a_turn_and_misses_nothing() {
        let part = |ordinal: u32, name: &str, text: &str| json!({ "assistantMessageID": "m1", "ordinal": ordinal, name: text });
        let dir = serve(
            "joins",
            vec![
                // The rest of a thought and of words: neither can be shown without its beginning.
                event("session.reasoning.delta", part(0, "delta", "a1B2a1B2 is the key")),
                event("session.text.delta", part(0, "delta", "ked")),
                event(
                    "session.text.delta",
                    json!({ "sessionID": "ses_b", "assistantMessageID": "m1", "ordinal": 0, "delta": "of another session" }),
                ),
            ],
        );
        assert!(!listen(&dir.join("no"), "ses_a", &mut |_| true).unwrap(), "without a server there is no stream");
        let (mut turn, mut all, mut silent) = (Turn::default(), Vec::new(), 0);
        let left = listen(&dir, "ses_a", &mut |did| {
            match did {
                Some((did, at)) => {
                    all.push(did.clone());
                    turn.take(did, at);
                }
                None => silent += 1,
            }
            silent < 4
        });
        assert!(left.unwrap());
        let live = turn.live(now());
        assert_eq!(
            (&all[0], live.since, live.doing),
            (&Did::Rested, Some(5), Some(Doing::Uses(Kind::Read, "cart.rs".into())))
        );
        assert_eq!(live.turn.as_deref(), Some("i0"), "the turn after that one");
        assert!(!format!("{all:?}").contains("a1B2") && !format!("{all:?}").contains("another"), "{all:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn events_make_the_picture() {
        let part = |name: &str, text: &str| json!({ "assistantMessageID": "m2", "ordinal": 0, name: text });
        let mut told = Session { id: "ses_a".into(), ..Session::default() };
        let mut turn = Turn::default();
        let thinks = |title: &str| Some(Doing::Thinks(title.into()));
        let steps = [
            (event("session.execution.started", json!({})), Some(Doing::Works), ""),
            (event("session.reasoning.started", part("x", "")), thinks(""), ""),
            (event("session.reasoning.delta", part("delta", "**Counting apples**\n\n")), thinks("Counting apples"), ""),
            (event("session.text.started", part("x", "")), Some(Doing::Works), ""),
            (event("session.text.delta", part("delta", "There are three")), Some(Doing::Works), "There are"),
            (event("session.reasoning.ended", part("text", "**Counting apples**")), Some(Doing::Works), "There are"),
            (event("session.text.ended", part("text", "There are three.")), Some(Doing::Works), "There are three."),
            (
                event("session.tool.input.started", json!({ "id": "c", "name": "bash" })),
                Some(Doing::Uses(Kind::Ran, String::new())),
                "There are three.",
            ),
            (
                event("session.tool.called", json!({ "id": "c", "input": { "command": "ls" } })),
                Some(Doing::Uses(Kind::Ran, "ls".into())),
                "There are three.",
            ),
            (
                event(
                    "permission.asked",
                    json!({ "id": "p", "action": "external_directory", "resources": ["/other/*"], "source": { "type": "tool", "id": "c" } }),
                ),
                Some(Doing::Asks),
                "There are three.",
            ),
            (
                event("permission.replied", json!({ "requestID": "p" })),
                Some(Doing::Uses(Kind::Ran, "ls".into())),
                "There are three.",
            ),
            (event("session.tool.success", json!({ "id": "c" })), Some(Doing::Works), "There are three."),
            (
                event("form.created", json!({ "form": { "id": "f", "sessionID": "ses_a" } })),
                Some(Doing::Asks),
                "There are three.",
            ),
            (event("form.cancelled", json!({ "id": "f" })), Some(Doing::Works), "There are three."),
            (event("session.execution.interrupted", json!({})), None, "There are three."),
        ];
        for (event, doing, words) in steps {
            told.event(&event).into_iter().for_each(|(did, at)| turn.take(did, at));
            let live = turn.live(now());
            assert_eq!((live.doing, live.words.concat().as_str()), (doing, words), "{event}");
            let wants = live.permission.map(|asked| (asked.open, asked.kind, asked.text));
            assert_eq!(
                wants,
                (event["type"] == "permission.asked").then(|| (
                    true,
                    Kind::Ran,
                    "ls\nexternal_directory: /other/*".into()
                )),
                "all that it may do then"
            );
        }
    }
}
