//! Starts a new session of OpenCode or Codex, and asks Claude Code who is signed in.

use super::run::launch;
use super::run::{Output, run};
use super::{OPENCODE_OFF, QUICK, SLOW};
use crate::accounts::{self, Own, run_as};
use crate::{Agent, Res, claude, codex};
use agentmind::models::Choice;
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

/// In the reason for a missing session id when the task runs all the same, so nobody starts it twice.
pub const RUNNING: &str = "The task is running, so do not start it again.";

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

/// Runs a command of Claude Code that is over soon.
pub(crate) fn claude(own: Own, args: &[&str], limit: Duration) -> Res<Output> {
    run_as(Agent::Claude, own, args, limit)
}

/// What a person gets when nobody is signed in to one of the accounts that they added.
const SIGNED_OUT: &str = "This account is not signed in. Sign in to it in Settings > Providers.";

/// An error when nobody is signed in to Claude Code. Else the organization of the account, when it has one.
pub(crate) fn signed_in(own: Own) -> Res<Option<String>> {
    let said = claude(own, &["auth", "status", "--json"], QUICK)?;
    if !said.ok && own.is_some() {
        return Err(SIGNED_OUT.into());
    }
    if !said.ok {
        return Err("Claude Code is not signed in on this computer. Run claude there and sign in.".into());
    }
    let said: Value = serde_json::from_str(&said.out).unwrap_or_default();
    Ok(said["orgId"].as_str().map(String::from))
}

/// Codex never asks for a permission in this mode: what the sandbox does not allow fails and the agent carries on.
// shortcut: Codex's default here is a read-only sandbox unless the user's config.toml says otherwise, offer
// workspace-write when the user can choose it on that computer.
/// `own` is the folder of an account that the person added.
pub fn start_codex(own: Own, folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    codex_exec(own, from.map(|session| ("fork", session)), folder, text, choice)
}

/// Starts a new session, or does what `with` says to one that is there: `fork` or `resume`. Returns once Codex says which
/// session it is. It runs to its end without AgentMind, also when AgentMind closes.
pub fn codex_exec(own: Own, with: Option<(&str, &str)>, folder: &Path, text: &str, choice: &Choice) -> Res<String> {
    if !accounts::signed_in(Agent::Codex, own)? {
        return Err(if own.is_some() {
            SIGNED_OUT
        } else {
            "Codex is not signed in on this computer. Run codex login there."
        }
        .into());
    }
    // A file and not a pipe, because Codex keeps printing after AgentMind has closed.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let log = std::env::temp_dir().join(format!("agentmind-{}-{nanos}.log", std::process::id()));
    let mut options = OpenOptions::new();
    options.append(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let id = options
        .open(&log)
        .map_err(Into::into)
        .and_then(|file| codex_thread(own, with, folder, text, choice, (&log, file)));
    let _ = std::fs::remove_file(&log); // It holds the agent's answers; Codex can still write to it once removed.
    id
}

fn codex_thread(
    own: Own,
    with: Option<(&str, &str)>,
    folder: &Path,
    text: &str,
    choice: &Choice,
    (log, file): (&Path, File),
) -> Res<String> {
    let (out, err, mode) = (file.try_clone()?, file, choice.mode.as_deref().map(codex::settings).transpose()?);
    let mut child = launch("codex", &|command| {
        accounts::enter(command, Agent::Codex, own);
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
