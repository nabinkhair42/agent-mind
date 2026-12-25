//! What a chat in VS Code does at this moment: the actions its agent host sends to everybody who shows that chat.

use super::find;
use crate::local::wait;
use crate::{Res, Tell};
use agentmind::live::{Did, now, seconds, uses};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// Only the page on screen may listen: for as long as somebody does, the host keeps the session loaded and warns whoever
/// opens it in a terminal.
pub fn listen(user_data: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    let Some((mut host, chat)) = find(user_data, session) else { return Ok(false) };
    let mut told = Chat::default();
    let got = host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } }))?;
    let (mut new, mut text) = (told.joined(&got["snapshot"]["state"]["activeTurn"]), Vec::new());
    loop {
        let on = if new.is_empty() { tell(None) } else { new.drain(..).all(|did| tell(Some(did))) };
        // The host has nothing to say while the chat rests, so silence is no fault.
        if !on || !wait(&mut host.stream, Duration::MAX, || tell(None))? {
            let _ = host.write(&json!({ "jsonrpc": "2.0", "method": "unsubscribe", "params": { "channel": chat } }).to_string());
            return Ok(true);
        }
        // A ping wakes it too, and after that there can be silence again.
        let Some(message) = host.next(&mut text)? else { continue };
        if message["method"] == "action" && message["params"]["channel"] == chat.as_str() {
            new = told.action(&message["params"]["action"]);
        }
    }
}

#[derive(Default)]
struct Chat {
    /// The names of the tools that run, by the id of the call: only its start holds it.
    tools: HashMap<String, String>,
    /// The part it writes. The host does not say when one ends: the next thing it does ends it.
    writes: Option<String>,
}

impl Chat {
    /// The running turn so far. What it said to its end is in its transcript.
    fn joined(&mut self, turn: &Value) -> Vec<(Did, i64)> {
        let mut out = at(vec![Did::Rested], None);
        if !turn.is_null() {
            out.extend(at(began(&turn["id"]), turn["startedAt"].as_str()));
            let mut parts = Vec::new();
            turn["responseParts"].as_array().into_iter().flatten().for_each(|part| self.part(part, &mut parts));
            let over: Vec<String> = parts.iter().filter_map(|did| if let Did::Ends(id) = did { Some(id.clone()) } else { None }).collect();
            parts.retain(|did| !matches!(did, Did::Says { id, .. } | Did::Thinks { id, .. } if over.contains(id)));
            out.extend(at(parts, None));
        }
        out
    }

    fn action(&mut self, action: &Value) -> Vec<(Did, i64)> {
        let text = |name: &str| action[name].as_str().unwrap_or_default().to_string();
        let (id, ask) = (text("toolCallId"), format!("ask/{}", text("toolCallId")));
        let mut out = Vec::new();
        match action["type"].as_str().unwrap_or_default() {
            "chat/turnStarted" => return at(began(&action["turnId"]), action["startedAt"].as_str()),
            "chat/responsePart" => self.part(&action["part"], &mut out),
            "chat/delta" => out.push(Did::Says { id: text("partId"), text: text("content"), more: true }),
            "chat/reasoning" => {
                out.push(Did::Thinks { id: text("partId"), text: text("content"), more: true });
                out.extend((!action["duration"].is_null()).then(|| Did::Ends(text("partId"))));
            }
            "chat/toolCallStart" => {
                self.wrote(&mut out);
                self.tools.insert(id.clone(), text("toolName"));
                out.push(uses(&id, &text("toolName"), &Value::Null));
            }
            // Without `confirmed` it waits for the person to allow it.
            "chat/toolCallReady" => self.tool(&id, &action["toolInput"], action["confirmed"].is_null(), &mut out),
            "chat/toolCallAuthRequired" => out.push(Did::Asks(ask)),
            "chat/toolCallAuthResolved" | "chat/toolCallResultConfirmed" => out.push(Did::Ends(ask)),
            "chat/toolCallConfirmed" => {
                out.push(Did::Ends(ask));
                out.extend((action["approved"] == false).then_some(Did::Ends(id)));
            }
            "chat/toolCallComplete" => {
                self.tools.remove(&id);
                let output = action["result"]["error"]["message"].as_str().unwrap_or_default().into();
                let over = if action["result"]["success"] == false { Did::Fails { id, output } } else { Did::Ends(id) };
                out.extend([over, if action["requiresResultConfirmation"] == true { Did::Asks(ask) } else { Did::Ends(ask) }]);
            }
            "chat/inputRequested" => out.push(Did::Asks(action["request"]["id"].as_str().unwrap_or_default().into())),
            "chat/inputCompleted" => out.push(Did::Ends(text("requestId"))),
            kind @ ("chat/turnComplete" | "chat/turnCancelled" | "chat/error") => {
                if kind == "chat/turnComplete" {
                    self.wrote(&mut out);
                }
                *self = Self::default();
                out.push(Did::Over);
            }
            _ => {}
        }
        at(out, None)
    }

    fn part(&mut self, part: &Value, out: &mut Vec<Did>) {
        self.wrote(out);
        let text = |name: &str| part[name].as_str().unwrap_or_default().to_string();
        let id = text("id");
        match part["kind"].as_str().unwrap_or_default() {
            "markdown" => {
                out.push(Did::Says { id: id.clone(), text: text("content"), more: false });
                self.writes = Some(id);
            }
            "reasoning" => {
                out.push(Did::Thinks { id: id.clone(), text: text("content"), more: false });
                out.extend((!part["duration"].is_null()).then_some(Did::Ends(id)));
            }
            "toolCall" => {
                let call = &part["toolCall"];
                let status = call["status"].as_str().unwrap_or_default();
                let id = call["toolCallId"].as_str().unwrap_or_default();
                if matches!(status, "streaming" | "running" | "pending-confirmation" | "auth-required") {
                    self.tools.insert(id.into(), call["toolName"].as_str().unwrap_or_default().into());
                    // Half of an input could show the beginning of a secret.
                    let input = if status == "streaming" { &Value::Null } else { &call["toolInput"] };
                    self.tool(id, input, matches!(status, "pending-confirmation" | "auth-required"), out);
                } else if status == "pending-result-confirmation" {
                    out.push(Did::Asks(format!("ask/{id}")));
                }
            }
            "inputRequest" if part["response"].is_null() => out.push(Did::Asks(part["request"]["id"].as_str().unwrap_or_default().into())),
            _ => {}
        }
    }

    /// A shell command comes as it is, and every other input as a text with JSON in it.
    fn tool(&mut self, id: &str, input: &Value, asks: bool, out: &mut Vec<Did>) {
        let Some(name) = self.tools.get(id) else { return };
        let text = input.as_str().unwrap_or_default();
        let fields = serde_json::from_str(text).ok().filter(Value::is_object).unwrap_or_else(|| json!({ "command": text }));
        out.push(uses(id, name, &fields));
        out.extend(asks.then(|| Did::Asks(format!("ask/{id}"))));
    }

    fn wrote(&mut self, out: &mut Vec<Did>) {
        out.extend(self.writes.take().map(Did::Ends));
    }
}

fn began(turn: &Value) -> Vec<Did> {
    [Did::Began].into_iter().chain(turn.as_str().map(|id| Did::Turn(id.into()))).collect()
}

fn at(did: Vec<Did>, time: Option<&str>) -> Vec<(Did, i64)> {
    let at = time.and_then(seconds).unwrap_or_else(now);
    did.into_iter().map(|did| (did, at)).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use agentmind::live::{Doing, Turn};
    use agentmind::steps::Kind;

    /// A running turn as the stand-in host gives it, and what follows.
    pub fn turn() -> Value {
        let message = json!({ "text": "Count the apples", "agent": { "uri": "made-up:/reviewer" } });
        json!({ "id": "t", "startedAt": "2026-01-02T03:04:05.000Z", "message": message, "responseParts": [
            { "kind": "markdown", "id": "m1", "content": "I look." },
            { "kind": "toolCall", "toolCall": { "toolCallId": "c1", "toolName": "view", "status": "running", "toolInput": "{\"path\":\"/shop/cart.rs\"}" } },
        ] })
    }

    pub fn actions() -> Vec<Value> {
        vec![
            json!({ "type": "chat/toolCallComplete", "toolCallId": "c1", "result": {} }),
            json!({ "type": "chat/responsePart", "part": { "kind": "reasoning", "id": "r1", "content": "**Counting " } }),
            json!({ "type": "chat/reasoning", "partId": "r1", "content": "apples**\n\nThree so" }),
            json!({ "type": "chat/reasoning", "partId": "r1", "content": "", "duration": 1500 }),
        ]
    }

    #[test]
    fn every_action_of_a_chat_changes_the_picture() {
        let mut told = Chat::default();
        let mut turn = Turn::default();
        let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
        let steps = [
            (json!({ "type": "chat/turnStarted", "startedAt": "2026-01-02T03:04:05.000Z" }), Some(Doing::Works), ""),
            (json!({ "type": "chat/toolCallStart", "toolCallId": "a", "toolName": "bash" }), Some(Doing::Uses(Kind::Ran, String::new())), ""),
            (json!({ "type": "chat/toolCallReady", "toolCallId": "a", "toolInput": "ls -l" }), Some(Doing::Asks), ""),
            (json!({ "type": "chat/toolCallConfirmed", "toolCallId": "a", "approved": true }), ran("ls -l"), ""),
            (json!({ "type": "chat/toolCallComplete", "toolCallId": "a" }), Some(Doing::Works), ""),
            (json!({ "type": "chat/inputRequested", "request": { "id": "q" } }), Some(Doing::Asks), ""),
            (json!({ "type": "chat/inputCompleted", "requestId": "q" }), Some(Doing::Works), ""),
            (json!({ "type": "chat/responsePart", "part": { "kind": "markdown", "id": "m", "content": "There " } }), Some(Doing::Works), "There"),
            (json!({ "type": "chat/delta", "partId": "m", "content": "are three" }), Some(Doing::Works), "There are"),
            (json!({ "type": "chat/toolCallStart", "toolCallId": "b", "toolName": "bash" }), Some(Doing::Uses(Kind::Ran, String::new())), "There are three"),
            (json!({ "type": "chat/toolCallReady", "toolCallId": "b", "toolInput": "pwd", "confirmed": "setting" }), ran("pwd"), "There are three"),
            (json!({ "type": "chat/responsePart", "part": { "kind": "markdown", "id": "n", "content": ", all done" } }), ran("pwd"), "There are three, all"),
            (json!({ "type": "chat/turnComplete", "duration": 9 }), None, "There are three, all done"),
        ];
        for (action, doing, words) in steps {
            told.action(&action).into_iter().for_each(|(did, at)| turn.take(did, at));
            let live = turn.live(now());
            assert_eq!((live.doing, live.words.concat().as_str()), (doing, words), "{action}");
        }
        assert_eq!(seconds("2026-01-02T03:04:05.000Z"), Some(1767323045));

        // A page that opens while the input of a tool is still being written.
        let half = json!({ "toolCallId": "k", "toolName": "bash", "status": "streaming", "toolInput": "export GITHUB_TOKEN=ghp_a1B2a1" });
        let mut turn = Turn::default();
        told.joined(&json!({ "responseParts": [{ "kind": "toolCall", "toolCall": half }] })).into_iter().for_each(|(did, at)| turn.take(did, at));
        assert_eq!(turn.live(now()).doing, Some(Doing::Uses(Kind::Ran, String::new())));
    }
}
