//! Codex's shared server, in which most terminals run their sessions: what such a session does at this moment, and the way
//! into its running turn. It speaks JSON-RPC over a WebSocket, and `codex app-server proxy` leads there on every system.
//! AgentMind never starts this server, and asks only for sessions that are open in it.

use super::told::{Told, answers};
use crate::accounts::{codex, enter};
use crate::agents::{launch, read};
use crate::local::{LIMIT, Until, wait};
use crate::vscode::Host;
use crate::{Agent, LiveSession, Res, Tell};
use agentmind::live::{Answer, Did};
use agentmind::models::Choice;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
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
        enter(command, Agent::Codex, codex(home));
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
    /// When each account's server was asked, and what it had open.
    type Asked = BTreeMap<PathBuf, (Option<Instant>, Vec<String>)>;
    static LAST: Mutex<Asked> = Mutex::new(BTreeMap::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let last = last.entry(home.into()).or_default();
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
    if last_runs(&mut host, session, turn)? { host.result("turn/interrupt", answer).map(|_| true) } else { Ok(false) }
}

/// Whether the turn with this name still runs. False when the session is no longer open there.
pub fn runs(home: &Path, session: &str, turn: &str) -> Res<bool> {
    with(home, session)?.map_or(Ok(false), |mut host| last_runs(&mut host, session, turn))
}

fn last_runs(host: &mut Host, session: &str, turn: &str) -> Res<bool> {
    let last = host.call(
        "thread/turns/list",
        json!({ "threadId": session, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }),
    )?;
    let last = &last["data"][0];
    Ok(last["id"] == turn && last["status"] == "inProgress")
}

/// Joins the session on this connection, and gives what is known of it with its last turn.
fn joins(host: &mut Host, session: &str) -> Res<(Told, Value)> {
    let turns = json!({ "limit": 1, "sortDirection": "desc", "itemsView": "full" });
    let mut got =
        host.call("thread/resume", json!({ "threadId": session, "excludeTurns": true, "initialTurnsPage": turns }))?;
    let told = Told::new(got["cwd"].as_str().unwrap_or_default());
    Ok((told, got["initialTurnsPage"]["data"][0].take()))
}

/// Answers what the session asks. Codex sends an open question to every client that joins the session, and
/// takes the first answer (`replay_requests_to_connection` and `notify_client_response` of its app server).
pub fn permit(home: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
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
        let gives = |(did, _): (Did, i64)| match did {
            Did::Wants(asked) if asked.id == id && asked.takes(answer) => match answer {
                Answer::Allow => Some(json!({ "decision": "accept" })),
                Answer::AllowSession => Some(json!({ "decision": "acceptForSession" })),
                Answer::Deny => Some(json!({ "decision": "decline" })),
                Answer::Says(all) => answers(&asked, all),
            },
            _ => None,
        };
        if answered.is_none()
            && let Some(result) = told.message(&message).into_iter().find_map(gives)
        {
            host.write(&json!({ "id": message["id"], "result": result }).to_string())?;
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
