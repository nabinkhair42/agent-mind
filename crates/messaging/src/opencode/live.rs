//! What an OpenCode session does at this moment, from the stream of events its server gives to everybody.

use super::{LARGEST, Server, server};
use crate::local::{LIMIT, Timed, wait};
use crate::{Res, Tell};
use agentmind::live::{AskedQuestion, Choice, Did, Permission, now, permission, uses};
use agentmind::steps::Kind;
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
    /// It tries again to reach its model.
    retries: bool,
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
        out.extend(asks("form")?["data"].as_array().into_iter().flatten().map(|ask| (Did::Wants(form(ask)), now())));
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
            // Without a connection it goes on so for an hour.
            "session.retry.scheduled" => {
                self.retries = true;
                vec![Did::Word(format!("No answer from the model, try {}", data["attempt"]))]
            }
            "session.step.first-token" if std::mem::take(&mut self.retries) => vec![Did::Word(String::new())],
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
            "form.created" => vec![Did::Wants(form(&data["form"]))],
            "form.replied" | "form.cancelled" => vec![Did::Ends(id)],
            _ => Vec::new(),
        };
        let at = event["created"].as_i64().map_or_else(now, |ms| ms / 1000);
        did.into_iter().map(|did| (did, at)).collect()
    }
}

/// A question of its tool, or a form of a plugin. Only one with nothing but texts and choices is answered from here: a field can
/// also depend on another one, or lead to a page of the web.
pub(super) fn form(form: &Value) -> Permission {
    let fields = form["fields"].as_array().map(Vec::as_slice).unwrap_or_default();
    let text = |from: &Value, name: &str| from[name].as_str().unwrap_or_default().to_string();
    let question = |field: &Value| {
        let many = field["type"] == "multiselect";
        let plain = (many || field["type"] == "string") && field["when"].is_null() && field["hidden"] != true;
        let choice = |one: &Value| Choice {
            value: text(one, "value"),
            name: text(one, "label"),
            about: text(one, "description"),
        };
        let choices: Vec<Choice> = field["options"].as_array().into_iter().flatten().map(choice).collect();
        let words = [text(field, "description"), text(field, "title"), text(form, "title")];
        plain.then(|| AskedQuestion {
            key: text(field, "key"),
            text: words.into_iter().find(|words| !words.trim().is_empty()).unwrap_or("What is the answer?".into()),
            many,
            own: field["custom"] == true || choices.is_empty(),
            optional: field["required"] == false,
            choices,
        })
    };
    let asks: Option<Vec<AskedQuestion>> = fields.iter().map(question).collect();
    let shown = fields.iter().flat_map(|field| {
        let options = field["options"].as_array().into_iter().flatten().map(|one| format!("- {}", text(one, "label")));
        [text(field, "title"), text(field, "description")].into_iter().filter(|text| !text.is_empty()).chain(options)
    });
    Permission {
        id: text(form, "id"),
        open: false,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: text(form, "title"),
        text: shown.collect::<Vec<_>>().join("\n"),
        asks: asks.unwrap_or_default(),
        reads: Vec::new(),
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
mod tests;
