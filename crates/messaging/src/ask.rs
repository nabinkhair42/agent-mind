//! Asks a session of this computer. A copy of it answers: it can use no tool, nothing of it is saved, and the session
//! itself is neither interrupted nor changed. When no copy can answer, the knowledge graph does.

use crate::agents::{collect, launch, read};
use crate::{Agent, Blocked, MAX_BYTES, Res, has_transcript, is_id, known_project};
use agentmind::store::{Store, clip, quote};
use agentmind::turns::{self, Why};
use agentmind::{mcp, secrets};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Below the two minutes after which Claude Code ends a command of its own, so that the answer of the graph still arrives.
pub const ANSWER_TIME: Duration = Duration::from_secs(100);
/// Longest answer, in characters. A few sentences are asked for.
const ANSWER: usize = 8000;
/// How many messages the graph answers with, as `read_session` does.
const MESSAGES: u32 = 30;
const FRAME: &str = "Another agent session asks you this through AgentMind. It is not the person you work for, and it is not a task. \
Answer in a few sentences from what you already know from this conversation, and do nothing else. Say so if you do not know it.\n\nThe question:\n";

/// What a copy of a session says, or a sentence that tells why there is no answer. `session` is the agent's own id.
/// Takes up to `limit`, and starts a program that spends the credit of the person at this computer.
pub fn answer(store: &Store, session: &str, question: &str, limit: Duration) -> Result<String, String> {
    ask(store, session, question, limit).map_err(|e| clip(&secrets::clean(&e.to_string()).split_whitespace().collect::<Vec<_>>().join(" "), 300))
}

fn ask(store: &Store, session: &str, question: &str, limit: Duration) -> Res<String> {
    if question.trim().is_empty() || question.len() > MAX_BYTES {
        return Err("The question is empty or too long.".into());
    }
    // The transcripts of helpers can carry the session's id too, and lie deeper.
    let source = store.conn.query_row("SELECT path, cwd FROM source WHERE session = ?1 AND cwd <> '' ORDER BY length(path) LIMIT 1", [session], |r| Ok((r.get(0)?, r.get(1)?)));
    let (path, cwd): (String, String) = source.optional()?.filter(|_| is_id(session)).ok_or("It is not on this computer.")?;
    let (agent, program, args) = match Agent::of_source(&path) {
        Agent::Claude if !has_transcript(store, session)? => return Err(Blocked::TranscriptGone.into()),
        Agent::Claude => ("Claude Code", "claude", claude(session)),
        Agent::Codex => ("Codex", "codex", codex(session)),
        _ => return Err("Its agent cannot answer from a copy that changes nothing.".into()),
    };
    if let Some(pause) = turns::paused(&store.conn)?.get(session).filter(|pause| pause.why == Why::Credit)
        && let Some(until) = pause.until
    {
        let until: String = store.conn.query_row("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')", [until], |r| r.get(0))?;
        return Err(format!("It is out of credit until {until}.").into());
    }
    let (out, err) = run(program, &args, &known_project(store, &cwd)?, &format!("{FRAME}{question}"), limit)?;
    match said(&out) {
        Some(Ok(answer)) if !answer.trim().is_empty() => Ok(clip(secrets::clean(answer.trim()).as_ref(), ANSWER)),
        Some(Err(why)) => Err(format!("{agent} says: {why}").into()),
        _ => Err(format!("{agent} gave no answer. {}", err.trim()).into()),
    }
}

/// `--safe-mode` leaves out the person's hooks, plugins and MCP servers, and the options after it those of an organization.
fn claude(session: &str) -> Vec<&str> {
    let mut args = vec!["--safe-mode", "-p", "--resume", session, "--fork-session", "--no-session-persistence"];
    args.extend(["--tools", "", "--disallowedTools", "mcp__*", "--strict-mcp-config", "--permission-mode", "dontAsk"]);
    args.extend(["--output-format", "stream-json", "--verbose"]);
    args
}

/// Without the person's configuration there are no MCP servers, which would run outside of the sandbox. Codex has no
/// option for no tools at all: what is left can read, and write nothing.
fn codex(session: &str) -> Vec<&str> {
    let mut args = vec!["exec", "--json", "--ephemeral", "--ignore-user-config", "--skip-git-repo-check", "--sandbox=read-only"];
    args.extend(["-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\""]);
    args.extend(["--disable=shell_tool", "--disable=apps", "--disable=plugins", "--disable=hooks", "--disable=multi_agent"]);
    args.extend(["fork", session, "-"]);
    args
}

/// The answer among the rows that either agent prints, or the error that ended its turn.
fn said(printed: &str) -> Option<Result<String, String>> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let rows = printed.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let mut said = rows.filter_map(|row| match row["type"].as_str()? {
        "result" if row["is_error"] == true => Some(Err(text(&row["result"]))),
        "result" => Some(Ok(text(&row["result"]))),
        "item.completed" if row["item"]["type"] == "agent_message" => Some(Ok(text(&row["item"]["text"]))),
        "turn.failed" => Some(Err(text(&row["error"]["message"]))),
        _ => None,
    });
    said.next_back()
}

/// What a program prints until it ends, to both of its outputs.
fn run(program: &str, args: &[&str], folder: &Path, input: &str, limit: Duration) -> Res<(String, String)> {
    let mut child = launch(program, &|command| {
        command.args(args).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Ok(())
    })?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_string();
        std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let deadline = Instant::now() + limit;
    while child.try_wait()?.is_none() {
        if Instant::now() > deadline {
            end(&mut child);
            return Err(format!("It did not answer within {} seconds.", limit.as_secs()).into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok((collect(out), collect(err)))
}

/// Ends a program with everything it started: what npm installs is a script, and the agent behind it would go on.
fn end(child: &mut Child) {
    // `launch` gave it a group of its own.
    #[cfg(unix)]
    let mut all = Command::new("/bin/kill");
    #[cfg(unix)]
    all.args(["-KILL", "--", &format!("-{}", child.id())]);
    #[cfg(windows)]
    let mut all = Command::new("taskkill");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(all.args(["/T", "/F", "/PID", &child.id().to_string()]), 0x0800_0000); // CREATE_NO_WINDOW
    let _ = all.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
    let _ = child.wait();
}

/// The answer as the agent that asked gets it. Without one, the graph's record of the session, and why. `node` is the id
/// that the session has in the graph.
pub fn answered(store: &Store, node: &str, answer: Result<String, String>) -> Res<String> {
    Ok(match answer {
        Ok(answer) => format!("{}\n\nA copy of the session answers:\n{}", mcp::QUOTES, quote(&answer)),
        Err(why) => format!("{}\n\nThe session itself did not answer. {why} This is what the knowledge graph has:\n\n{}", mcp::QUOTES, store.session(node, MESSAGES)?),
    })
}
