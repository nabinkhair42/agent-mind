//! With which account a program of an agent runs (ADR 0029). For the one that the agent has anyway nothing is set. For one that
//! the person added its folder is named, and what would beat the login in there is left out.

use crate::agents::{Output, QUICK, ask, client, run_set};
use crate::{Agent, Homes, Res};
pub use agentmind::accounts::{Account, Removed, USUAL, Who, add, all, note_who, of, remove, rename, variable};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The folder of an account that the person added. None is the one that the agent has anyway.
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

/// Has a program run with an account.
pub(crate) fn enter(command: &mut Command, agent: Agent, own: Own) {
    if let Some((folder, variable)) = own.zip(variable(agent)) {
        command.env(variable, folder);
        for token in tokens(agent) {
            command.env_remove(token);
        }
    }
}

/// The same for a terminal, whose shell can only be given more.
pub fn environment(agent: Agent, folder: &Path) -> Vec<(String, String)> {
    let set = |name: &&&str| std::env::var_os(name).is_some();
    let none = tokens(agent).iter().filter(set).map(|token| (token.to_string(), String::new()));
    variable(agent).map(|name| (name.into(), folder.to_string_lossy().into_owned())).into_iter().chain(none).collect()
}

/// The variable with a login of its own that the usual account of an agent works with in place of the one in its folder.
pub fn token(agent: Agent) -> Option<&'static str> {
    tokens(agent).iter().copied().find(|token| std::env::var_os(token).is_some_and(|value| !value.is_empty()))
}

/// What a person types to sign in. The program itself asks for the login and keeps it.
pub fn sign_in(agent: Agent) -> &'static str {
    if agent == Agent::Codex { "codex login" } else { "claude auth login" }
}

/// Asks the agent's program whether somebody is signed in. Only when the person looks: asking often can end a login.
pub fn signed_in(agent: Agent, own: Own) -> Res<bool> {
    Ok(status(agent, own)?.ok)
}

fn status(agent: Agent, own: Own) -> Res<Output> {
    let args: &[&str] = if agent == Agent::Codex { &["login", "status"] } else { &["auth", "status", "--json"] };
    run_as(agent, own, args, QUICK)
}

/// The same, and whose login it is. None when nobody is signed in. A login by a key belongs to nobody.
pub fn who(agent: Agent, own: Own) -> Res<Option<Who>> {
    let said = status(agent, own)?;
    if !said.ok {
        return Ok(None);
    }
    let answer = if agent == Agent::Codex {
        let [begin, begun] = client();
        let asks = [begin, begun, json!({ "id": 1, "method": "account/read", "params": { "refreshToken": false } })];
        let row = ask((agent, own), &["app-server"], &asks, QUICK, |row| row["id"] == 1 && row["method"].is_null());
        row.map(|mut row| row["result"]["account"].take()).unwrap_or_default()
    } else {
        serde_json::from_str::<Value>(&said.out).unwrap_or_default()
    };
    let email = answer["email"].as_str().filter(|email| email.contains('@') && email.len() < 255).unwrap_or_default();
    let name = if agent == Agent::Claude { crate::claude::person(own, email) } else { String::new() };
    Ok(Some(Who { name, email: email.into() }))
}

/// Runs a command of an agent that is over soon.
pub(crate) fn run_as(agent: Agent, own: Own, args: &[&str], limit: Duration) -> Res<Output> {
    run_set(agent.name(), args, &|command| enter(command, agent, own), limit)
}

/// The folders of all accounts of an agent, the usual one first.
pub(crate) fn owns(data: &Path, agent: Agent) -> Vec<Option<PathBuf>> {
    let added = all(data).into_iter().filter(|account| account.agent == agent).map(|account| Some(account.folder));
    std::iter::once(None).chain(added).collect()
}

/// The folder of the account whose session wrote this transcript.
pub(crate) fn own(data: &Path, transcript: &Path) -> Result<Option<PathBuf>, Removed> {
    Ok(of(data, transcript)?.map(|account| account.folder))
}

/// The account with this id. None is the usual one.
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
    /// Codex's folder for the session with this transcript.
    pub(crate) fn codex_of(&self, transcript: &str) -> Res<PathBuf> {
        Ok(own(&self.data, Path::new(transcript))?.unwrap_or_else(|| self.codex.clone()))
    }

    /// All of them, the usual one first.
    pub(crate) fn codexes(&self) -> Vec<PathBuf> {
        owns(&self.data, Agent::Codex).into_iter().map(|own| own.unwrap_or_else(|| self.codex.clone())).collect()
    }
}
