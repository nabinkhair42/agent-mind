//! Starts a new session of Claude Code, OpenCode or Codex.

use super::run::launch;
use super::run::run;
use super::{OPENCODE_OFF, QUICK, SLOW, claude_rows};
use crate::Res;
use crate::claude::{self, MODE};
use crate::{codex, free};
use agentmind::models::Choice;
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

/// In the reason for a missing session id when the task runs all the same, so nobody starts it twice.
pub const RUNNING: &str = "The task is running, so do not start it again.";

/// Uses a background session: Claude Code itself keeps it running after AgentMind closes. When it needs a
/// permission it waits, and `claude attach` answers it.
/// `from` is the session that the new one goes on from, as a copy, and `sender` the teammate who starts it.
pub fn start_claude(
    data: &Path,
    folder: &Path,
    from: Option<&str>,
    sender: Option<&str>,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    signed_in()?;
    // The add-on comes along, so that this session takes follow-ups whether it is installed or not.
    let with_mod = crate::claude::with_mod(data, sender)?;
    let mut args = vec!["--bg"];
    args.extend(with_mod.iter().map(String::as_str));
    if let Some(session) = from {
        args.extend(["--resume", session, "--fork-session"]);
    }
    if let Some(mode) = &choice.mode {
        args.extend([MODE, mode]);
    }
    let chosen = claude_choice(choice);
    args.extend(chosen.iter().map(String::as_str));
    // Everything after `--` is the prompt, even if it looks like an option.
    args.extend(["--", text]);
    let printed = run("claude", &args, Some(folder), SLOW)?.checked()?;
    let short = short(&printed);
    if free::frees(choice) && !short.is_empty() {
        free::note(data, short, true)?; // The rest of its id can stay unknown.
    }
    let deadline = Instant::now() + SLOW;
    while !short.is_empty() && Instant::now() < deadline {
        let rows = claude_rows(&["--all"]).unwrap_or_default();
        if let Some(id) = rows.iter().find(|row| row["id"] == short).and_then(|row| row["sessionId"].as_str()) {
            return Ok(id.into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!(
        "{RUNNING} Claude Code did not say which session it is; run claude agents on that computer to find it."
    )
    .into())
}

/// The options with which Claude Code starts a session, new or not, with a chosen model.
pub(crate) fn claude_choice(choice: &Choice) -> Vec<String> {
    [("model", &choice.model), ("effort", &choice.effort)]
        .iter()
        .filter_map(|(option, id)| Some(format!("--{option}={}", id.as_ref()?)))
        .collect()
}

/// OpenCode's window starts the same server, and uses this one when it is opened later.
pub fn start_opencode() -> Res<()> {
    if run("opencode", &["service", "start"], None, QUICK)?.ok { Ok(()) } else { Err(OPENCODE_OFF.into()) }
}

pub(crate) fn signed_in() -> Res<()> {
    if run("claude", &["auth", "status"], None, QUICK)?.ok {
        Ok(())
    } else {
        Err("Claude Code is not signed in on this computer. Run claude there and sign in.".into())
    }
}

/// The first part of the id of a session that Claude Code just started in the background. Empty when it did not say it.
pub(crate) fn short(printed: &str) -> &str {
    printed.split("backgrounded · ").nth(1).and_then(|rest| rest.split_whitespace().next()).unwrap_or_default()
}

/// Codex never asks for a permission in this mode: what the sandbox does not allow fails and the agent carries on.
// shortcut: Codex's default here is a read-only sandbox unless the user's config.toml says otherwise, offer
// workspace-write when the user can choose it on that computer.
pub fn start_codex(folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    codex_exec(from.map(|session| ("fork", session)), folder, text, choice)
}

/// Starts a new session, or does what `with` says to one that is there: `fork` or `resume`. Returns once Codex says which
/// session it is. It runs to its end without AgentMind, also when AgentMind closes.
pub fn codex_exec(with: Option<(&str, &str)>, folder: &Path, text: &str, choice: &Choice) -> Res<String> {
    if !run("codex", &["login", "status"], None, QUICK)?.ok {
        return Err("Codex is not signed in on this computer. Run codex login there.".into());
    }
    // A file and not a pipe, because Codex keeps printing after AgentMind has closed.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let log = std::env::temp_dir().join(format!("agentmind-{}-{nanos}.log", std::process::id()));
    let mut options = OpenOptions::new();
    options.append(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let id =
        options.open(&log).map_err(Into::into).and_then(|file| codex_thread(with, folder, text, choice, &log, file));
    let _ = std::fs::remove_file(&log); // It holds the agent's answers; Codex can still write to it once removed.
    id
}

fn codex_thread(
    with: Option<(&str, &str)>,
    folder: &Path,
    text: &str,
    choice: &Choice,
    log: &Path,
    file: File,
) -> Res<String> {
    let (out, err, mode) = (file.try_clone()?, file, choice.mode.as_deref().map(codex::settings).transpose()?);
    let mut child = launch("codex", &|command| {
        command.arg("exec");
        if let Some(("resume", session)) = with {
            // It goes on also where no repository is, as the session did.
            command.args(["resume", "--skip-git-repo-check", session]);
        }
        command.arg("--json");
        if let Some(model) = &choice.model {
            command.arg(format!("--model={model}"));
        }
        if let Some(effort) = &choice.effort {
            // Codex has no option for it. In quotes it stays a text, and an id has none of its own.
            command.args(["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
        }
        if let Some([sandbox, _, asks, reviewer]) = mode {
            // `codex exec resume` has no options for them either, and one that is left out would stay as it was.
            for setting in [
                format!("sandbox_mode=\"{sandbox}\""),
                format!("approval_policy=\"{asks}\""),
                format!("approvals_reviewer=\"{reviewer}\""),
            ] {
                command.args(["-c", &setting]);
            }
        }
        // Only for this run: nothing in the person's settings changes. A string of JSON is one of TOML too.
        if let Some(program) = claude::server() {
            command.args([
                "-c",
                &format!("mcp_servers.agentmind.command={}", json!(program)),
                "-c",
                "mcp_servers.agentmind.args=[\"mcp\"]",
            ]);
            if let Ok(home) = std::env::var("AGENTMIND_HOME") {
                command.args(["-c", &format!("mcp_servers.agentmind.env.AGENTMIND_HOME={}", json!(home))]);
            }
        }
        if let Some(("fork", session)) = with {
            command.args(["fork", session]);
        }
        command.arg("-").current_dir(folder).stdin(Stdio::piped());
        command.stdout(out.try_clone()?).stderr(err.try_clone()?);
        Ok(())
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let text = text.to_string();
        std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    }
    let deadline = Instant::now() + SLOW;
    loop {
        let ended = child.try_wait()?.is_some();
        // Lossy, because a message from Windows itself is not UTF-8.
        let printed = String::from_utf8_lossy(&std::fs::read(log)?).into_owned();
        if let Some(id) = thread_id(&printed) {
            let running = id.clone();
            codex::began(&running, child.id());
            std::thread::spawn(move || {
                // Collects the process when it ends.
                codex::ended(&running, child.wait().ok().and_then(|how| how.code()));
            });
            return Ok(id);
        }
        if ended {
            let what =
                if with.is_some_and(|(what, _)| what == "resume") { "continue this session" } else { "start the task" };
            return Err(format!("Codex could not {what}: {}", printed.trim()).into());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            // What npm installs is a script, and the program behind it can live on.
            return Err("Codex did not start in time, so this may have arrived. Check before you try again.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn thread_id(printed: &str) -> Option<String> {
    printed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| row["type"] == "thread.started")
        .and_then(|row| Some(row["thread_id"].as_str()?.to_string()))
}
