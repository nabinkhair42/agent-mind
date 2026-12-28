//! With which account a program of an agent runs (ADR 0029). For the one that the agent has anyway nothing is set. For one that
//! the person added its folder is named, and what would beat the login in there is left out.

mod who;

use crate::agents::{Output, QUICK, agent as state_of, ask_claude, ask_codex, older, run_set};
use crate::{Agent, AgentState, Homes, Res, acp};
pub use agentmind::accounts::{Account, Removed, USUAL, Who, add, all, note_who, of, remove, rename, variable};
pub(crate) use agentmind::accounts::{WentOn, go_on_with, home, went_on};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
pub use who::who;

/// None is the account that the agent has anyway.
pub type Own<'a> = Option<&'a Path>;

/// Each of these beats the login of every folder. Claude Code: <https://code.claude.com/docs/en/authentication>, Codex:
/// <https://learn.chatgpt.com/docs/config-file/environment-variables>.
fn tokens(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"],
        Agent::Codex => &["CODEX_ACCESS_TOKEN", "CODEX_API_KEY", "OPENAI_API_KEY"],
        _ => &[],
    }
}

pub(crate) fn enter(command: &mut Command, agent: Agent, own: Own) {
    if let Some((folder, variable)) = own.zip(variable(agent)) {
        command.env(variable, folder);
        for token in tokens(agent) {
            command.env_remove(token);
        }
    }
}

/// For a terminal, whose shell can only be given more.
pub fn environment(agent: Agent, folder: &Path) -> Vec<(String, String)> {
    let set = |name: &&&str| std::env::var_os(name).is_some();
    let none = tokens(agent).iter().filter(set).map(|token| (token.to_string(), String::new()));
    variable(agent).map(|name| (name.into(), folder.to_string_lossy().into_owned())).into_iter().chain(none).collect()
}

/// It counts for the usual account in place of the login in its folder.
pub fn token(agent: Agent) -> Option<&'static str> {
    tokens(agent).iter().copied().find(|token| std::env::var_os(token).is_some_and(|value| !value.is_empty()))
}

/// The program itself asks for the login and keeps it.
pub fn sign_in(agent: Agent) -> &'static str {
    match agent {
        Agent::Codex => "codex login",
        Agent::OpenCode => "opencode auth login",
        _ => acp::sign_in(agent).unwrap_or("claude auth login"),
    }
}

/// Only when the person looks: asking often can end a login.
pub fn signed_in(agent: Agent, own: Own) -> Res<bool> {
    Ok(status(agent, own)?.ok)
}

fn status(agent: Agent, own: Own) -> Res<Output> {
    let args: &[&str] = if agent == Agent::Codex { &["login", "status"] } else { &["auth", "status", "--json"] };
    run_as(agent, own, args, QUICK)
}

/// In the words of the agent's program, for `agentmind::usage::answered`. No model answers, so it costs nothing.
pub fn usage(agent: Agent, own: Own) -> Res<Value> {
    if agent == Agent::Claude {
        return ask_claude(own, "get_usage");
    }
    ask_codex(own, "account/rateLimits/read", None, QUICK).map(|mut row| row["result"].take())
}

pub(crate) fn run_as(agent: Agent, own: Own, args: &[&str], limit: Duration) -> Res<Output> {
    run_set(agent.name(), args, &|command| enter(command, agent, own), limit)
}

/// The usual one first.
pub(crate) fn owns(data: &Path, agent: Agent) -> Vec<Option<PathBuf>> {
    let added = all(data).into_iter().filter(|account| account.agent == agent).map(|account| Some(account.folder));
    std::iter::once(None).chain(added).collect()
}

pub(crate) fn own(data: &Path, transcript: &Path) -> Result<Option<PathBuf>, Removed> {
    Ok(of(data, transcript)?.map(|account| account.folder))
}

/// How Claude Code finds a session with the login of `own`: its id is only known in the folder where its transcript lies.
/// Named by the transcript it goes on in that same file (<https://code.claude.com/docs/en/sessions#resume-a-session>).
pub(crate) fn named<'a>(data: &Path, own: Own, transcript: &'a str, session: &'a str) -> &'a str {
    if home(data, Path::new(transcript)).as_deref() == own { session } else { transcript }
}

/// Whether Claude Code reads instructions of the person in its `usual` folder, and has none in the one of this account.
/// From this version on it looks only there (<https://code.claude.com/docs/en/memory>). Can take ten seconds.
pub fn lacks_instructions(usual: &Path, own: &Path) -> bool {
    let has = |folder: &Path, name: &str| {
        let path = folder.join(name);
        let file = || path.metadata().is_ok_and(|file| file.len() > 0);
        std::fs::read_dir(&path).map_or_else(|_| file(), |mut rules| rules.next().is_some())
    };
    ["CLAUDE.md", "rules"].iter().any(|name| has(usual, name) && !has(own, name))
        && !matches!(state_of(Agent::Claude, false), AgentState::Found { version, .. } if older(&version, "2.1.347"))
}

/// None is the usual one.
pub fn chosen(data: &Path, agent: Agent, id: Option<&str>) -> Result<Option<Account>, Removed> {
    let Some(id) = id else { return Ok(None) };
    all(data).into_iter().find(|account| account.id == id && account.agent == agent).map(Some).ok_or(Removed)
}

/// Codex is asked by its folder, which is only named to it where it would take another one.
pub(crate) fn codex(home: &Path) -> Own<'_> {
    let usual = std::env::var_os("CODEX_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    let usual = usual.or_else(|| Some(std::env::home_dir()?.join(".codex")));
    (usual.as_deref() != Some(home)).then_some(home)
}

impl Homes {
    pub(crate) fn codex_of(&self, transcript: &str) -> Res<PathBuf> {
        Ok(own(&self.data, Path::new(transcript))?.unwrap_or_else(|| self.codex.clone()))
    }

    /// The usual one first.
    pub(crate) fn codexes(&self) -> Vec<PathBuf> {
        owns(&self.data, Agent::Codex).into_iter().map(|own| own.unwrap_or_else(|| self.codex.clone())).collect()
    }
}
