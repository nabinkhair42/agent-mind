//! The model that OpenCode asks: one on this computer that needs no login.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// The stand-in for the model. The last words of the person say what it does.
pub fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let (mut head, mut reader) = (String::new(), BufReader::new(stream.try_clone()?));
    while !head.ends_with("\r\n\r\n") && reader.read_line(&mut head)? > 0 {}
    let length = head.to_lowercase().lines().find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let said =
        |message: &Value| message["content"].as_str().map_or_else(|| message["content"].to_string(), String::from);
    let messages: Vec<&Value> = body["messages"].as_array().into_iter().flatten().collect();
    let words = messages.iter().rfind(|message| message["role"] == "user").map(|last| said(last)).unwrap_or_default();
    let fresh = messages.last().is_some_and(|last| last["role"] == "user") && body["tools"].is_array();
    let refuse = |stream: &mut TcpStream, status: &str, error: Value| {
        let error = json!({ "error": error }).to_string();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",
            error.len()
        )
    };
    if fresh && words.contains("no credit") {
        let error = json!({ "message": "You exceeded your current quota.", "type": "insufficient_quota", "code": "insufficient_quota" });
        return refuse(&mut stream, "429 Too Many Requests", error);
    } else if fresh && words.contains("break") {
        return refuse(&mut stream, "400 Bad Request", json!({ "message": "The made-up model broke." }));
    }
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")?;
    let mut piece = |delta: Value, end: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": end });
        write!(
            stream,
            "data: {}\n\n",
            json!({ "id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [choice] })
        )
    };
    let mut calls = |name: &str, input: Value| {
        let call = json!({ "index": 0, "id": format!("call_{}", messages.len()), "type": "function", "function": { "name": name, "arguments": input.to_string() } });
        piece(json!({ "role": "assistant", "tool_calls": [call] }), Value::Null)?;
        piece(json!({}), "tool_calls".into())
    };
    if let Some((_, command)) = words.split_once("run: ").filter(|_| fresh) {
        let has = |name: &str| body["tools"].as_array().unwrap().iter().any(|tool| tool["function"]["name"] == name);
        let command = command.lines().next().unwrap_or_default().trim_end_matches('"');
        calls(if has("shell") { "shell" } else { "bash" }, json!({ "command": command, "description": "Made up" }))?;
    } else if fresh && words.contains("question") {
        let options =
            json!([{ "label": "Cents", "description": "Whole" }, { "label": "Euros", "description": "Parts" }]);
        calls(
            "question",
            json!({ "questions": [{ "question": "Which unit?", "header": "Unit", "options": options }] }),
        )?;
    } else {
        for number in 0..if fresh && words.contains("count") { 600 } else { 1 } {
            piece(json!({ "role": "assistant", "content": format!("ready {number} ") }), Value::Null)?;
            std::thread::sleep(Duration::from_millis(50));
        }
        piece(json!({}), "stop".into())?;
    }
    write!(stream, "data: [DONE]\n\n")
}
