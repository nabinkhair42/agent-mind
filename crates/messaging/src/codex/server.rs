//! Codex's shared server, in which most terminals run their sessions: what such a session does at this moment, and the way
//! into its running turn. It speaks JSON-RPC over a WebSocket, and `codex app-server proxy` leads there on every system.
//! AgentMind never starts this server, and asks only for sessions that are open in it.

use crate::agents::{launch, read};
use crate::local::{LIMIT, Until, wait};
use crate::vscode::Host;
use crate::{LiveSession, Res, Tell};
use agentmind::live::{Did, Permission, now, permission, uses};
use agentmind::models::Choice;
use agentmind::steps::Kind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// What the proxy prints comes through a channel, because a pipe alone cannot stop waiting.
struct Proxy {
    child: Child,
    stdin: ChildStdin,
    out: Receiver<Vec<u8>>,
    rest: Vec<u8>,
    ends: Instant,
}

impl Read for Proxy {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.rest.is_empty() {
            match self.out.recv_timeout(self.ends.saturating_duration_since(Instant::now())) {
                Ok(bytes) => self.rest = bytes,
                Err(RecvTimeoutError::Timeout) => return Err(ErrorKind::TimedOut.into()),
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let count = buffer.len().min(self.rest.len());
        buffer[..count].copy_from_slice(&self.rest[..count]);
        self.rest.drain(..count);
        Ok(count)
    }
}

impl Write for Proxy {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.stdin.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdin.flush()
    }
}

impl Until for Proxy {
    fn until(&mut self, ends: Instant) {
        self.ends = ends;
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// None where no such server runs.
fn connect(home: &Path) -> Res<Option<Host>> {
    let socket = home.join("app-server-control").join("app-server-control.sock");
    // Not `exists`, because Windows cannot open a socket as a file.
    if socket.symlink_metadata().is_err() {
        return Ok(None);
    }
    let mut child = launch("codex", &|command| {
        command.args(["app-server", "proxy", "--sock"]).arg(&socket);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        Ok(())
    })?;
    let (out, stdin) = (read(child.stdout.take()), child.stdin.take().ok_or("codex app-server proxy takes no input")?);
    let proxy = Proxy { child, stdin, out, rest: Vec::new(), ends: Instant::now() + LIMIT };
    // A crash leaves the socket behind, and then the proxy ends at once.
    let Ok(mut host) = Host::open("Codex", String::new(), Box::new(proxy), "/") else { return Ok(None) };
    let client = json!({ "name": "agentmind", "title": "AgentMind", "version": env!("CARGO_PKG_VERSION") });
    host.call("initialize", json!({ "clientInfo": client, "capabilities": { "experimentalApi": true } }))?;
    host.write(&json!({ "method": "initialized" }).to_string())?;
    Ok(Some(host))
}

/// A connection to the server that has the session open. To resume another one would open it there.
pub(super) fn with(home: &Path, session: &str) -> Res<Option<Host>> {
    let Some(mut host) = connect(home)? else { return Ok(None) };
    let read = host.call("thread/read", json!({ "threadId": session, "includeTurns": false }));
    let open =
        |read: Value| matches!(read["thread"]["status"]["type"].as_str(), Some("idle" | "active" | "systemError"));
    Ok(read.is_ok_and(open).then_some(host))
}

pub const ELSEWHERE: &str = "This session is open in a program that keeps its model and its mode. Change them there.";

pub fn has(home: &Path, session: &str) -> Res<()> {
    with(home, session)?.map(drop).ok_or(ELSEWHERE.into())
}

/// Changes the model, the effort and the mode of an open session for its next turns. Codex answers after it accepted that,
/// and what is not named stays.
pub fn switch(home: &Path, session: &str, choice: &Choice) -> Res<()> {
    let mut host = with(home, session)?.ok_or(ELSEWHERE)?;
    let mut settings = json!({ "threadId": session });
    for (name, id) in [("model", &choice.model), ("effort", &choice.effort)] {
        if let Some(id) = id {
            settings[name] = id.as_str().into();
        }
    }
    if let Some(mode) = &choice.mode {
        let [_, profile, asks, reviewer] = super::settings(mode)?;
        (settings["permissions"], settings["approvalPolicy"], settings["approvalsReviewer"]) =
            (profile.into(), asks.into(), reviewer.into());
    }
    host.call("thread/settings/update", settings).map(drop)
}

/// Notes which open sessions are in this server, and so take words into a running turn.
pub fn note_joins(home: &Path, live: &mut [LiveSession]) {
    static LAST: Mutex<(Option<Instant>, Vec<String>)> = Mutex::new((None, Vec::new()));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    last.1.retain(|known| live.iter().any(|session| session.session == *known));
    // A session stays where it was opened. Each question starts a program, so one that is elsewhere is not asked for all the time.
    let new = live.iter().any(|session| session.busy == Some(true) && !last.1.contains(&session.session));
    if new && last.0.is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
        let listed = connect(home)
            .ok()
            .flatten()
            .and_then(|mut host| host.call("thread/loaded/list", json!({})).ok())
            .unwrap_or_default();
        *last = (
            Some(Instant::now()),
            listed["data"].as_array().into_iter().flatten().filter_map(|id| Some(id.as_str()?.into())).collect(),
        );
    }
    live.iter_mut().for_each(|session| session.joins = last.1.contains(&session.session));
}

/// Sends words into the turn that runs: the model reads them after its present step. A command
/// runs to its end, but what the model is writing it begins again. False means that nothing was sent,
/// because no turn runs in this server or it takes none.
pub fn join(home: &Path, session: &str, key: &str, text: &str) -> Res<bool> {
    // Until the words leave, every fault means that they go the normal way.
    let Ok(Some(mut host)) = with(home, session) else { return Ok(false) };
    let last = host.call(
        "thread/turns/list",
        json!({ "threadId": session, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }),
    );
    let last = last.unwrap_or_default();
    let turn = &last["data"][0];
    if turn["status"] != "inProgress" {
        return Ok(false);
    }
    // Codex refuses when another turn runs by then, so the words cannot get into a turn they were not meant for.
    let words = json!({
        "threadId": session, "expectedTurnId": turn["id"], "clientUserMessageId": format!("agentmind-{key}"),
        "input": [{ "type": "text", "text": text }]
    });
    let answer = host.ask("turn/steer", words);
    let answer =
        answer.map_err(|_| "Codex did not answer in time, so this may have arrived. Check before you try again.")?;
    Ok(answer.get("error").is_none())
}

/// Ends the turn with this name. Codex refuses when another one runs, and answers when the turn is over. False when it was
/// over before.
pub fn stop(home: &Path, session: &str, turn: &str) -> Res<bool> {
    let mut host =
        with(home, session)?.ok_or("This session is open in a program that AgentMind cannot reach. Stop it there.")?;
    let answer = host.ask("turn/interrupt", json!({ "threadId": session, "turnId": turn }));
    let answer = answer.map_err(|_| "Codex did not say that it stopped. Look at the session.")?;
    if answer.get("error").is_none() {
        return Ok(true);
    }
    let last = host.call(
        "thread/turns/list",
        json!({ "threadId": session, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }),
    )?;
    let last = &last["data"][0];
    if last["id"] == turn && last["status"] == "inProgress" {
        host.result("turn/interrupt", answer).map(|_| true)
    } else {
        Ok(false)
    }
}

/// Joins the session on this connection, and gives what is known of it with its last turn.
fn joins(host: &mut Host, session: &str) -> Res<(Told, Value)> {
    let turns = json!({ "limit": 1, "sortDirection": "desc", "itemsView": "full" });
    let mut got =
        host.call("thread/resume", json!({ "threadId": session, "excludeTurns": true, "initialTurnsPage": turns }))?;
    let told = Told { cwd: got["cwd"].as_str().unwrap_or_default().into(), ..Told::default() };
    Ok((told, got["initialTurnsPage"]["data"][0].take()))
}

/// Answers what the session asks, only this once. Codex sends an open question to every client that joins the session, and
/// takes the first answer (`replay_requests_to_connection` and `notify_client_response` of its app server).
pub fn permit(home: &Path, session: &str, id: &str, yes: bool) -> Res<()> {
    let mut host =
        with(home, session)?.ok_or("This session is open in a program that AgentMind cannot reach. Answer there.")?;
    let (mut told, last) = joins(&mut host, session)?;
    told.joined(&last);
    let mut answered = None;
    // It does not say that nothing waits, so the end of the time says it.
    host.stream.get_mut().until(Instant::now() + Duration::from_secs(3));
    let done = loop {
        let Ok(message) = host.read() else { break answered.is_some() };
        if message["params"]["threadId"] != session {
            continue;
        }
        if answered.is_some()
            && message["method"] == "serverRequest/resolved"
            && answered.as_ref() == Some(&message["params"]["requestId"])
        {
            break true;
        }
        let asks = |(did, _): &(Did, i64)| matches!(did, Did::Wants(asked) if asked.id == id && asked.open);
        if answered.is_none() && told.message(&message).iter().any(asks) {
            host.write(
                &json!({ "id": message["id"], "result": { "decision": if yes { "accept" } else { "decline" } } })
                    .to_string(),
            )?;
            answered = Some(message["id"].clone());
        }
    };
    host.stream.get_mut().until(Instant::now() + LIMIT);
    let _ = host.call("thread/unsubscribe", json!({ "threadId": session }));
    if done { Ok(()) } else { Err(crate::ANSWERED.into()) }
}

/// Only the page on screen may listen: for as long as somebody does, the server keeps the session open, and no other program
/// can go on with it.
pub fn listen(home: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    let Some(mut host) = with(home, session)? else { return Ok(false) };
    let (mut told, last) = joins(&mut host, session)?;
    let (mut new, mut text) = (told.joined(&last), Vec::new());
    loop {
        // Not all that comes tells something, so it asks after that too.
        let on = if new.is_empty() { tell(None) } else { new.drain(..).all(|did| tell(Some(did))) };
        // The server has nothing to say while the session rests, so silence is no fault.
        if !on || !wait(&mut host.stream, Duration::MAX, || tell(None))? {
            let _ = host.call("thread/unsubscribe", json!({ "threadId": session }));
            return Ok(true);
        }
        // A ping wakes it too, and after that there can be silence again.
        let Some(message) = host.next(&mut text)? else { continue };
        if message["params"]["threadId"] == session {
            if message["method"] == "thread/closed" {
                return Err("Codex closed the session".into());
            }
            new = told.message(&message);
        }
    }
}

#[derive(Default)]
struct Told {
    /// The thought or the words it writes. When a follow-up joins, Codex cuts them off and does not say so: the next thing
    /// ends them.
    writes: Option<String>,
    /// What each change of files would do, by its id. The question about one only names it.
    changes: HashMap<String, Value>,
    /// The questions that are open, by the id of the request.
    asks: HashMap<String, String>,
    /// The folder of the session.
    cwd: String,
}

impl Told {
    /// The last turn so far. What it said to its end is in its transcript.
    fn joined(&mut self, turn: &Value) -> Vec<(Did, i64)> {
        let mut out = vec![(Did::Rested, now())];
        if turn["status"] == "inProgress" {
            out.push((Did::Began, turn["startedAt"].as_i64().unwrap_or_else(now)));
            out.extend(at(named(turn), &Value::Null));
            let said = |item: &&Value| item["type"] == "agentMessage" && !item["completedAtMs"].is_null();
            for item in turn["items"].as_array().into_iter().flatten().filter(|item| !said(item)) {
                out.extend(at(self.began(item), &item["startedAtMs"]));
                if !item["completedAtMs"].is_null() {
                    out.extend(at(self.ended(item), &item["completedAtMs"]));
                }
            }
        }
        out
    }

    fn message(&mut self, message: &Value) -> Vec<(Did, i64)> {
        let params = &message["params"];
        let text = |name: &str| params[name].as_str().unwrap_or_default().to_string();
        let (id, part) = (text("itemId"), format!("{}/{}", text("itemId"), params["summaryIndex"]));
        let did = match message["method"].as_str().unwrap_or_default() {
            "turn/started" => [vec![Did::Began], named(&params["turn"])].concat(),
            "turn/completed" => {
                *self = Self { cwd: std::mem::take(&mut self.cwd), ..Self::default() };
                vec![Did::Over]
            }
            "item/started" => self.began(&params["item"]),
            "item/completed" => self.ended(&params["item"]),
            "item/agentMessage/delta" => vec![Did::Says { id, text: text("delta"), more: true }],
            "item/reasoning/summaryPartAdded" => {
                // The part before it is whole.
                let mut out: Vec<Did> = self
                    .writes
                    .take_if(|writes| writes.starts_with(&format!("{id}/")))
                    .map(Did::Ends)
                    .into_iter()
                    .collect();
                out.extend(self.writes(Did::Thinks { id: part.clone(), text: String::new(), more: false }, part));
                out
            }
            "item/reasoning/summaryTextDelta" => vec![Did::Thinks { id: part, text: text("delta"), more: true }],
            "serverRequest/resolved" => {
                let id = params["requestId"].to_string();
                vec![Did::Ends(self.asks.remove(&id).unwrap_or(format!("ask/{id}")))]
            }
            "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/tool/requestUserInput" => {
                // The server counts its requests anew when it starts, so the name holds the item too.
                let asked = self.wants(
                    format!("ask/{}/{id}", message["id"]),
                    params,
                    message["method"] == "item/commandExecution/requestApproval",
                );
                self.asks.insert(message["id"].to_string(), asked.id.clone());
                vec![Did::Wants(asked)]
            }
            // The terminal answers these. Somebody who joins later gets them again.
            method
                if ["/requestApproval", "/requestUserInput", "/elicitation/request"]
                    .iter()
                    .any(|end| method.ends_with(end)) =>
            {
                vec![Did::Asks(format!("ask/{}", message["id"]))]
            }
            _ => Vec::new(),
        };
        at(did, &message["emittedAtMs"])
    }

    /// What it asks, with all that would happen after a yes. No answer from here where a yes would hold for longer.
    fn wants(&self, id: String, params: &Value, command: bool) -> Permission {
        if params["questions"].is_array() {
            return permission(&id, "request_user_input", params);
        }
        const KNOWN: [&str; 13] = [
            "threadId",
            "turnId",
            "itemId",
            "startedAtMs",
            "approvalId",
            "environmentId",
            "kind",
            "command",
            "commandActions",
            "proposedExecpolicyAmendment",
            "proposedNetworkPolicyAmendments",
            "availableDecisions",
            "cwd",
        ];
        let line = params["command"].as_str();
        let rest = params
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, value)| !value.is_null() && !KNOWN.contains(&name.as_str()));
        let rest = rest
            .map(|(name, value)| format!("{name}: {}", value.as_str().map_or_else(|| value.to_string(), String::from)));
        if command {
            let text = line
                .map(String::from)
                .into_iter()
                .chain(rest)
                .chain(params["cwd"].as_str().filter(|cwd| *cwd != self.cwd).map(|cwd| format!("cwd: {cwd}")))
                .collect::<Vec<_>>()
                .join("\n");
            let once = params["availableDecisions"].as_array().is_none_or(|all| all.iter().any(|one| one == "accept"));
            let plain = matches!(params["kind"].as_str(), None | Some("command"))
                && (line.is_some() || !params["networkApprovalContext"].is_null());
            return Permission {
                id,
                open: once && plain,
                question: false,
                kind: Kind::Ran,
                about: line.unwrap_or_default().into(),
                text,
            };
        }
        let files = self
            .changes
            .get(params["itemId"].as_str().unwrap_or_default())
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let paths: Vec<&str> = files.iter().filter_map(|file| file["path"].as_str()).collect();
        let shown = files.iter().map(|file| {
            let to = file["kind"]["move_path"]
                .as_str()
                .or(file["kind"]["movePath"].as_str())
                .map_or(String::new(), |to| format!(" to {to}"));
            format!(
                "{} {}{to}\n{}",
                file["kind"]["type"].as_str().unwrap_or_default(),
                file["path"].as_str().unwrap_or_default(),
                file["diff"].as_str().unwrap_or_default()
            )
        });
        let text = shown.chain(rest).collect::<Vec<_>>().join("\n");
        Permission {
            id,
            open: !files.is_empty() && params["grantRoot"].is_null(),
            question: false,
            kind: Kind::Changed,
            about: paths.join(", "),
            text,
        }
    }

    fn began(&mut self, item: &Value) -> Vec<Did> {
        let text = |name: &str| item[name].as_str().unwrap_or_default();
        let id = text("id");
        let used = match text("type") {
            "agentMessage" => {
                return self.writes(Did::Says { id: id.into(), text: text("text").into(), more: false }, id.into());
            }
            // Each part of the summary gets a text of its own. Before the first one there is nothing to show.
            "reasoning" => return thought(item).map_or_else(Vec::new, |(id, thinks)| self.writes(thinks, id)),
            "commandExecution" => {
                // The command itself, without the shell that runs it.
                let parts: Vec<&str> = item["commandActions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["command"].as_str())
                    .collect();
                Some((
                    "exec_command".into(),
                    json!({ "cmd": if parts.is_empty() { text("command").into() } else { parts.join(" && ") } }),
                ))
            }
            "fileChange" => {
                self.changes.insert(id.into(), item["changes"].clone());
                Some(("edit_file".into(), json!({ "path": item["changes"][0]["path"] })))
            }
            "mcpToolCall" => Some((format!("mcp__{}__{}", text("server"), text("tool")), item["arguments"].clone())),
            "dynamicToolCall" => Some((text("tool").into(), item["arguments"].clone())),
            "collabAgentToolCall" => Some((text("tool").into(), json!({ "message": item["prompt"] }))),
            "webSearch" => Some(("web_search".into(), json!({ "query": item["query"] }))),
            "imageView" => Some(("view".into(), json!({ "path": item["path"] }))),
            _ => None,
        };
        let mut out = self.cut();
        out.extend(used.map(|(name, input): (String, Value)| uses(id, &name, &input)));
        out
    }

    /// The end of an item holds all of it, also what came before AgentMind joined.
    fn ended(&mut self, item: &Value) -> Vec<Did> {
        let text = |name: &str| item[name].as_str().unwrap_or_default().to_string();
        let (id, whole) = match item["type"].as_str() {
            Some("agentMessage") => (text("id"), Some(Did::Says { id: text("id"), text: text("text"), more: false })),
            Some("reasoning") => thought(item).map_or((text("id"), None), |(id, thinks)| (id, Some(thinks))),
            _ => (text("id"), None),
        };
        self.writes.take_if(|writes| *writes == id);
        // The same words as in a transcript, see `steps::codex_item`.
        let failed = matches!(item["status"].as_str(), Some("failed" | "declined"))
            || item["exitCode"].as_i64().is_some_and(|code| code != 0);
        let output = ["aggregatedOutput", "error"]
            .iter()
            .find_map(|name| item[name].as_str().or(item[name]["message"].as_str()))
            .unwrap_or_default();
        whole
            .into_iter()
            .chain([if failed { Did::Fails { id, output: output.into() } } else { Did::Ends(id) }])
            .collect()
    }

    fn writes(&mut self, did: Did, id: String) -> Vec<Did> {
        let mut out = self.cut();
        self.writes = Some(id);
        out.push(did);
        out
    }

    /// The model writes it again, so it goes. Its last word could also be a piece of a secret.
    fn cut(&mut self) -> Vec<Did> {
        let Some(id) = self.writes.take() else { return Vec::new() };
        vec![Did::Says { id: id.clone(), text: String::new(), more: false }, Did::Ends(id)]
    }
}

fn named(turn: &Value) -> Vec<Did> {
    turn["id"].as_str().map(|id| Did::Turn(id.into())).into_iter().collect()
}

/// The last part of a summary, with an id of its own.
fn thought(item: &Value) -> Option<(String, Did)> {
    let parts = item["summary"].as_array()?;
    let id = format!("{}/{}", item["id"].as_str()?, parts.len().checked_sub(1)?);
    Some((id.clone(), Did::Thinks { id, text: parts.last()?.as_str()?.into(), more: false }))
}

fn at(did: Vec<Did>, ms: &Value) -> Vec<(Did, i64)> {
    let at = ms.as_i64().map_or_else(now, |ms| ms / 1000);
    did.into_iter().map(|did| (did, at)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::live::{Doing, Turn};

    fn event(method: &str, params: Value) -> Value {
        json!({ "method": method, "params": params, "emittedAtMs": 20_000 })
    }

    #[test]
    fn the_running_turn_and_all_that_follows() {
        let (mut told, mut turn) = (Told::default(), Turn::default());
        let command = json!({ "type": "commandExecution", "id": "c", "command": "/bin/sh -lc 'ls'", "commandActions": [{ "type": "listFiles", "command": "ls" }] });
        let items = json!([
            { "type": "agentMessage", "id": "a", "text": "Said long ago", "startedAtMs": 1000, "completedAtMs": 2000 },
            { "type": "agentMessage", "id": "b", "text": "Cut off", "startedAtMs": 3000, "completedAtMs": null },
            { "type": "reasoning", "id": "r", "summary": ["**One**", "**Counting apples**\n\nI look"], "startedAtMs": 10000, "completedAtMs": null }
        ]);
        told.joined(&json!({ "status": "inProgress", "startedAt": 1, "items": items }))
            .into_iter()
            .for_each(|(did, at)| turn.take(did, at));
        let live = turn.live(20);
        assert_eq!(
            (live.doing, live.since, live.words),
            (Some(Doing::Thinks("Counting apples".into())), Some(1), vec![])
        );

        let mut after = |method: &str, params: Value| {
            told.message(&event(method, params)).into_iter().for_each(|(did, at)| turn.take(did, at));
            turn.live(20)
        };
        assert_eq!(
            after(
                "item/reasoning/summaryTextDelta",
                json!({ "itemId": "r", "summaryIndex": 1, "delta": " closely. " })
            )
            .thought,
            "I look closely."
        );
        let next = after("item/reasoning/summaryPartAdded", json!({ "itemId": "r", "summaryIndex": 2 }));
        assert_eq!((next.doing, next.thought), (Some(Doing::Thinks(String::new())), String::new()));
        assert_eq!(after("item/started", json!({ "item": command })).doing, Some(Doing::Uses(Kind::Ran, "ls".into())));
        assert_eq!(after("item/completed", json!({ "item": command })).doing, Some(Doing::Works));
        after("item/started", json!({ "item": { "type": "agentMessage", "id": "m", "text": "" } }));
        assert_eq!(
            after("item/agentMessage/delta", json!({ "itemId": "m", "delta": "Three apples so far, " })).words,
            ["Three apples so far,"]
        );
        let whole = json!({ "type": "agentMessage", "id": "m", "text": "Three apples so far, all red." });
        assert_eq!(after("item/completed", json!({ "item": whole })).words, ["Three apples so far, all red."]);
        // A follow-up joins. What it was writing it writes again, and it could end in a piece of a secret.
        after("item/started", json!({ "item": { "type": "agentMessage", "id": "n", "text": "" } }));
        assert_eq!(
            after("item/agentMessage/delta", json!({ "itemId": "n", "delta": "The key ghp_a1B2" })).words[1..],
            ["The key"]
        );
        assert_eq!(
            after("item/started", json!({ "item": { "type": "userMessage", "id": "u" } })).words,
            ["Three apples so far, all red."]
        );
        assert_eq!(after("turn/completed", json!({})).doing, None);
        assert_eq!(told.joined(&json!({ "status": "completed" })).len(), 1);
    }

    #[test]
    fn a_question_waits_until_the_terminal_answered_it() {
        let (mut told, mut turn) = (Told::default(), Turn::default());
        let ask = |params: Value| json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": params, "emittedAtMs": 20_000 });
        let command = ask(
            json!({ "itemId": "c", "command": "/bin/zsh -lc 'rm cart.rs'", "cwd": "/shop", "reason": "It is old", "availableDecisions": ["accept", "cancel"] }),
        );
        for (message, doing) in [
            (event("turn/started", json!({})), Doing::Works),
            (command, Doing::Asks),
            (event("serverRequest/resolved", json!({ "requestId": 0 })), Doing::Works),
        ] {
            told.message(&message).into_iter().for_each(|(did, at)| turn.take(did, at));
            assert_eq!(turn.live(20).doing, Some(doing));
        }
        let mut asks = |method: &str, params: Value| {
            let told = told.message(&json!({ "id": 7, "method": method, "params": params })).pop().unwrap().0;
            let Did::Wants(asked) = told else { panic!("{told:?}") };
            (asked.id, asked.open, asked.text)
        };
        let run = "item/commandExecution/requestApproval";
        let all = json!({ "itemId": "c", "command": "rm cart.rs", "cwd": "/shop", "additionalPermissions": { "network": { "enabled": true } } });
        assert_eq!(
            asks(run, all),
            (
                "ask/7/c".into(),
                true,
                "rm cart.rs\nadditionalPermissions: {\"network\":{\"enabled\":true}}\ncwd: /shop".into()
            )
        );
        assert!(
            !asks(run, json!({ "command": "ls", "availableDecisions": ["acceptForSession"] })).1,
            "a yes would hold for longer"
        );
        assert!(!asks(run, json!({ "command": "ls", "kind": "writeStdin" })).1);
        let change = "item/fileChange/requestApproval";
        assert!(!asks(change, json!({ "itemId": "f" })).1, "nobody knows what it changes");
        let file = json!([{ "path": "cart.rs", "kind": { "type": "update" }, "diff": "-one\n+two" }]);
        told.began(&json!({ "type": "fileChange", "id": "f", "changes": file }));
        let Did::Wants(asked) =
            told.message(&json!({ "id": 8, "method": change, "params": { "itemId": "f" } })).pop().unwrap().0
        else {
            panic!()
        };
        assert_eq!(
            (asked.open, asked.about, asked.text),
            (true, "cart.rs".into(), "update cart.rs\n-one\n+two".into())
        );
    }
}
