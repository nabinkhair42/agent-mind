//! Plays Anthropic's server on this computer. What it answers depends on the words that the person wrote last.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What the made-up model runs. Its seconds are only for telling it from others.
pub const COMMAND: &str = "sleep 37";

/// Returns its address, and goes on until the program ends.
pub fn start() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            std::thread::spawn(|| answers(stream));
        }
    });
    address
}

fn answers(stream: TcpStream) -> Option<()> {
    let mut stream = BufReader::new(stream);
    let (mut line, mut size) = (String::new(), 0);
    while stream.read_line(&mut line).ok()? > 2 {
        let (name, value) = line.split_once(':').unwrap_or_default();
        size = if name.eq_ignore_ascii_case("content-length") { value.trim().parse().ok()? } else { size };
        line.clear();
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).ok()?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let mut out = stream.into_inner();
    if asked["stream"] != true {
        return write!(out, "HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}").ok();
    }
    let last = asked["messages"].as_array()?.iter().rfind(|one| one["role"] == "user")?;
    let mut texts = last["content"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str());
    let said = last["content"].as_str().or(texts.rfind(|text| !text.starts_with("<system-reminder>")));
    let main = asked["tools"].as_array().is_some_and(|tools| tools.len() > 5);
    let has = |word: &str| main && said.is_some_and(|said| said.contains(word));
    // As for a subscription whose five hours are used up. It has credit again in a moment.
    static UNTIL: OnceLock<u64> = OnceLock::new();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    if has("LIMIT") && now < *UNTIL.get_or_init(|| now + 10) {
        let (until, body) =
            (UNTIL.get()?, json!({ "type": "error", "error": { "type": "rate_limit_error", "message": "made up" } }));
        let limit = "anthropic-ratelimit-unified";
        return write!(
            out,
            "HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\
             {limit}-status: rejected\r\n{limit}-reset: {until}\r\n{limit}-representative-claim: five_hour\r\n\
             {limit}-5h-status: rejected\r\n{limit}-5h-reset: {until}\r\n{limit}-5h-utilization: 1.0\r\n\r\n{body}",
            body.to_string().len()
        )
        .ok();
    }
    let uses = match () {
        _ if has("COMMAND") => vec![("Bash", json!({ "command": format!("touch made && {COMMAND}") }))],
        _ if has("BEHIND") => vec![("Bash", json!({ "command": COMMAND, "run_in_background": true }))],
        _ if has("ASKS") => vec![("Bash", json!({ "command": "touch one" }))],
        _ if has("COLOR") => {
            let options =
                json!([{ "label": "Red", "description": "Warm" }, { "label": "Blue", "description": "Cold" }]);
            let one =
                json!({ "question": "Which color?", "header": "Color", "multiSelect": false, "options": options });
            vec![("AskUserQuestion", json!({ "questions": [one] }))]
        }
        _ => Vec::new(),
    };
    write!(out, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n").ok()?;
    let mut say = |row: Value| {
        write!(out, "event: {}\ndata: {row}\n\n", row["type"].as_str().unwrap()).and_then(|()| out.flush()).ok()
    };
    // Claude Code hangs when a name comes twice.
    static ANSWERS: AtomicUsize = AtomicUsize::new(0);
    let id = ANSWERS.fetch_add(1, Ordering::Relaxed);
    let message = json!({
        "id": format!("msg_{id}"), "type": "message", "role": "assistant", "model": asked["model"], "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 5, "output_tokens": 1 }
    });
    say(json!({ "type": "message_start", "message": message }))?;
    let text = ("text_delta", "text", if has("SLOW") { vec!["made up "; 100] } else { vec!["made up "] });
    let text = (json!({ "type": "text", "text": "" }), text);
    let inputs: Vec<String> = uses.iter().map(|(_, input)| input.to_string()).collect();
    let tools = uses.iter().zip(&inputs).enumerate().map(|(at, ((name, _), input))| {
        let begins = json!({ "type": "tool_use", "id": format!("toolu_{id}_{at}"), "name": name, "input": {} });
        (begins, ("input_json_delta", "partial_json", vec![input.as_str()]))
    });
    for (at, (begins, (kind, name, pieces))) in std::iter::once(text).chain(tools).enumerate() {
        say(json!({ "type": "content_block_start", "index": at, "content_block": begins }))?;
        for piece in pieces {
            say(json!({ "type": "content_block_delta", "index": at, "delta": { "type": kind, name: piece } }))?;
            std::thread::sleep(Duration::from_millis(200));
        }
        say(json!({ "type": "content_block_stop", "index": at }))?;
    }
    let why = json!({ "stop_reason": if uses.is_empty() { "end_turn" } else { "tool_use" }, "stop_sequence": null });
    say(json!({ "type": "message_delta", "delta": why, "usage": { "output_tokens": 4 } }))?;
    say(json!({ "type": "message_stop" }))
}
