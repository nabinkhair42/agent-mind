//! With which account a program of an agent runs (ADR 0029). For the one that the agent has anyway nothing is set. For one that
//! the person added its folder is named, and what would beat the login in there is left out.

mod who;

use crate::agents::{Output, QUICK, agent as state_of, ask_claude, ask_codex, older, run_set};
use crate::{Agent, AgentState, Homes, Res, acp};
pub use agentmind::accounts::{Account, Removed, Who, add, all, note_who, of, remove, variable};
pub(crate) use agentmind::accounts::{go_on_with, home, went_on};
use agentmind::store::Store;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
pub use who::who;

/// Why a session does not get another account now.
pub(crate) const WORKS: &str = "It is still working. Stop it first, or wait until it is done.";

/// None is the account that the agent has anyway.
pub type Own<'a> = Option<&'a Path>;

/// The account that works on a session, and the one in whose folder it lies. They differ after the person let it go on
/// with another one.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Whose<'a> {
    pub own: Own<'a>,
    pub home: Own<'a>,
}

impl<'a> Whose<'a> {
    pub fn new(own: Own<'a>) -> Self {
        Self { own, home: own }
    }
}

/// Each of these beats the login of every folder. Claude Code: <https://code.claude.com/docs/en/authentication>, Codex:
/// <https://learn.chatgpt.com/docs/config-file/environment-variables>, Copilot: `copilot help environment`, Grok Build: its
/// guide in `docs/user-guide/02-authentication.md` of its folder.
fn tokens(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"],
        Agent::Codex => &["CODEX_ACCESS_TOKEN", "CODEX_API_KEY", "OPENAI_API_KEY"],
        Agent::Copilot => &["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"],
        Agent::Grok => {
            &["GROK_AUTH", "XAI_API_KEY", "GROK_CODE_XAI_API_KEY", "CURSOR_AUTH_TOKEN", "CURSOR_API_KEY", GROK_LOGIN]
        }
        _ => &[],
    }
}

/// The place of its login file alone.
const GROK_LOGIN: &str = "GROK_AUTH_PATH";

pub(crate) fn enter(command: &mut Command, agent: Agent, own: Own) {
    if agent == Agent::Claude
        && let (Some(own), Some(usual)) = (own, usual(agent))
    {
        share(own, &usual);
    }
    if let Some((folder, variable)) = own.zip(variable(agent)) {
        command.env(variable, folder);
        for token in tokens(agent) {
            command.env_remove(token);
        }
    }
}

/// For a session that began with another account than `whose` (ADR 0040). Codex has a way of its own.
pub(crate) fn enter_for(command: &mut Command, agent: Agent, Whose { own, home }: Whose) {
    enter(command, agent, own);
    // The session stays in its folder, and only the login file is the one of the other account.
    if agent == Agent::Grok
        && own != home
        && let Some(usual) = usual(agent)
    {
        command.env("GROK_HOME", home.unwrap_or(&usual));
        if own.is_some() || std::env::var_os(GROK_LOGIN).is_none() {
            command.env(GROK_LOGIN, own.unwrap_or(&usual).join("auth.json"));
        }
    }
}

/// Copilot finds a session by its folder, so that one is in both homes: the same files, with what Copilot notes there about
/// who has it open.
pub(crate) fn lend(agent: Agent, Whose { own, home }: Whose, session: &str) -> Res<()> {
    let Some(usual) = usual(agent).filter(|_| agent == Agent::Copilot && own != home) else { return Ok(()) };
    let [from, to] = [home, own].map(|folder| folder.unwrap_or(&usual).join("session-state").join(session));
    if to.canonicalize().is_ok_and(|to| from.canonicalize().is_ok_and(|from| from == to)) {
        return Ok(());
    }
    // What is there can only be a link to a folder that is gone: `create` fails for anything else.
    let _ = std::fs::remove_file(&to).or_else(|_| std::fs::remove_dir(&to));
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    link(&from, &to)
}

/// A folder that is in two places. On Windows only a junction needs no rights of an administrator, and Rust cannot make
/// one yet.
pub(crate) fn link(to: &Path, at: &Path) -> Res<()> {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Stdio;
        let mut make = Command::new("cmd");
        make.raw_arg(format!("/d /c mklink /J \"{}\" \"{}\"", at.display(), to.display()));
        make.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if !make.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?.success() {
            return Err("Windows could not link the folders of the two accounts.".into());
        }
    }
    Ok(())
}

/// Folders of Claude Code in which the person keeps skills, commands, agents, output styles and rules for
/// themselves. Each entry of the usual folder is linked into the folder of an added account, which would else lack
/// them (issue 98). Claude Code fills `skills/synced` itself.
const SHARED: [&str; 5] = ["skills", "commands", "agents", "output-styles", "rules"];
const INSTRUCTIONS: &str = "CLAUDE.md";

/// Never over what stands there, and nothing is written in `usual`. A link of ours whose entry is gone goes. Where the
/// system allows no link, the entry is left out: on Windows a file needs a right that few people have.
fn share(own: &Path, usual: &Path) {
    if own.canonicalize().ok() == usual.canonicalize().ok() {
        return;
    }
    let pairs = SHARED.iter().flat_map(|kind| {
        let (from, to) = (usual.join(kind), own.join(kind));
        let gone = std::fs::read_dir(&to).into_iter().flatten().flatten().map(|entry| entry.path());
        gone.filter(|path| std::fs::read_link(path).is_ok_and(|target| target.starts_with(&from)) && !path.exists())
            .for_each(|dead| drop(std::fs::remove_file(&dead).or_else(|_| std::fs::remove_dir(&dead))));
        let entries = std::fs::read_dir(&from).into_iter().flatten().flatten();
        let mine = entries.filter(move |entry| !(*kind == "skills" && entry.file_name() == "synced"));
        mine.map(move |entry| (entry.path(), to.join(entry.file_name())))
    });
    let instructions = (usual.join(INSTRUCTIONS), own.join(INSTRUCTIONS));
    if std::fs::read_link(&instructions.1).is_ok_and(|target| target == instructions.0) && !instructions.1.exists() {
        let _ = std::fs::remove_file(&instructions.1);
    }
    for (from, at) in pairs.chain([instructions]) {
        if at.symlink_metadata().is_ok() || !from.exists() {
            continue;
        }
        if let Some(folder) = at.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = if from.is_dir() { link(&from, &at) } else { link_file(&from, &at) };
    }
}

fn link_file(to: &Path, at: &Path) -> Res<()> {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(to, at)?;
    Ok(())
}

/// Whether another account can go on with the session of this transcript itself. Those of Copilot in VS Code belong to the
/// editor and its login.
pub fn same_session(transcript: &str) -> bool {
    let agent = Agent::of_source(transcript);
    variable(agent).is_some() && (matches!(agent, Agent::Claude | Agent::Codex) || acp::takes(transcript))
}

/// Otherwise offer a new session with a quote. Grok Build 2 can only reopen sessions we began.
pub fn keeps_session(data: &Path, session: &str, transcript: &str) -> bool {
    same_session(transcript)
        && (Agent::of_source(transcript) != Agent::Grok
            || Path::new(transcript).ends_with("updates.jsonl")
            || acp::began_grok(data, session))
}

/// The folder that the agent has anyway.
fn usual(agent: Agent) -> Option<PathBuf> {
    let set = std::env::var_os(variable(agent)?).filter(|folder| !folder.is_empty()).map(PathBuf::from);
    set.or_else(|| Some(std::env::home_dir()?.join(format!(".{}", agent.name()))))
}

/// For a terminal, whose shell can only be given more.
pub fn environment(agent: Agent, folder: &Path) -> Vec<(String, String)> {
    let set = |name: &&&str| std::env::var_os(name).is_some();
    let login = folder.join("auth.json").to_string_lossy().into_owned();
    let instead = |token: &str| if token == GROK_LOGIN { login.clone() } else { String::new() };
    let none = tokens(agent).iter().filter(set).map(|token| (token.to_string(), instead(token)));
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
    match agent {
        Agent::Claude | Agent::Codex => Ok(status(agent, own)?.ok),
        _ => Ok(who(&Homes::default(), agent, own)?.is_some()),
    }
}

fn status(agent: Agent, own: Own) -> Res<Output> {
    let args: &[&str] = if agent == Agent::Codex { &["login", "status"] } else { &["auth", "status", "--json"] };
    run_as(agent, own, args, QUICK)
}

/// The others say nowhere what is left of an account without a session.
pub fn says_usage(agent: Agent) -> bool {
    matches!(agent, Agent::Claude | Agent::Codex)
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

/// Whose login a session has in the program that has it open and is none of ours. None while nobody knows it. Asks nobody.
pub(crate) fn there(data: &Path, session: &str, transcript: &str) -> Option<Option<PathBuf>> {
    match Agent::of_source(transcript) {
        _ if crate::line::has(session) => None,
        Agent::Claude => crate::claude::listed_by(session),
        // It finds a session only in its own home.
        Agent::Codex => {
            crate::codex::is_open_by(Path::new(transcript), session).then(|| home(data, Path::new(transcript)))
        }
        _ => None,
    }
}

/// The id of that account, None inside for the usual one.
pub fn login_there(store: &Store, data: &Path, session: &str) -> Res<Option<Option<String>>> {
    let Some((path, _)) = crate::source(store, session)? else { return Ok(None) };
    let id = |folder: PathBuf| all(data).into_iter().find(|account| account.folder == folder).map(|account| account.id);
    Ok(there(data, session, &path).map(|folder| folder.and_then(id)))
}

/// How Claude Code finds a session with the login of `own`: its id is only known in the folder where its transcript lies.
/// Named by the transcript it goes on in that same file (<https://code.claude.com/docs/en/sessions#resume-a-session>).
pub(crate) fn named<'a>(data: &Path, own: Own, transcript: &'a str, session: &'a str) -> &'a str {
    if home(data, Path::new(transcript)).as_deref() == own { session } else { transcript }
}

/// Whether an agent reads instructions of the person in its `usual` folder, and has none in the one of this account. Codex
/// has them in the conversation, and Grok Build goes on in the folder of the session. From this version on Claude Code looks
/// only there (<https://code.claude.com/docs/en/memory>). Can take ten seconds.
pub fn lacks_instructions(agent: Agent, usual: &Path, own: &Path) -> bool {
    let names = match agent {
        Agent::Claude => ["CLAUDE.md", "rules"],
        Agent::Copilot => ["copilot-instructions.md", "instructions"],
        _ => return false,
    };
    let has = |folder: &Path, name: &str| {
        let path = folder.join(name);
        let file = || path.metadata().is_ok_and(|file| file.len() > 0);
        std::fs::read_dir(&path).map_or_else(|_| file(), |mut rules| rules.next().is_some())
    };
    let old =
        || matches!(state_of(Agent::Claude, false), AgentState::Found { version, .. } if older(&version, "2.1.347"));
    names.iter().any(|name| has(usual, name) && !has(own, name)) && (agent != Agent::Claude || !old())
}

/// None is the usual one.
pub fn chosen(data: &Path, agent: Agent, id: Option<&str>) -> Result<Option<Account>, Removed> {
    let Some(id) = id else { return Ok(None) };
    all(data).into_iter().find(|account| account.id == id && account.agent == agent).map(Some).ok_or(Removed)
}

/// Codex is asked by its folder, which is only named to it where it would take another one.
pub(crate) fn codex(home: &Path) -> Own<'_> {
    (usual(Agent::Codex).as_deref() != Some(home)).then_some(home)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_added_account_has_the_skills_of_the_usual_one_and_keeps_its_own() {
        let root = std::env::temp_dir().join(format!("agentmind-share-{}", std::process::id()));
        let (usual, own) = (root.join("usual"), root.join("added"));
        for dir in ["skills/review", "skills/mine", "skills/synced/theirs", "rules"] {
            fs::create_dir_all(usual.join(dir)).unwrap();
        }
        fs::create_dir_all(own.join("skills/mine")).unwrap();
        fs::create_dir_all(own.join("skills/synced")).unwrap();
        fs::write(usual.join("skills/review/SKILL.md"), "made up").unwrap();
        fs::write(usual.join("CLAUDE.md"), "made up").unwrap();
        fs::write(usual.join("rules/style.md"), "made up").unwrap();
        fs::write(own.join("skills/mine/SKILL.md"), "of the account").unwrap();
        std::os::unix::fs::symlink(usual.join("skills/removed"), own.join("skills/removed")).unwrap();
        let listing = |folder: &Path| {
            let mut all: Vec<_> = walk(folder);
            all.sort();
            all
        };
        let before = listing(&usual);
        share(&own, &usual);
        assert_eq!(fs::read_to_string(own.join("skills/review/SKILL.md")).unwrap(), "made up");
        assert_eq!(fs::read_to_string(own.join("skills/mine/SKILL.md")).unwrap(), "of the account", "its own wins");
        assert!(!own.join("skills/synced/theirs").exists(), "Claude Code's own");
        assert!(own.join("skills/removed").symlink_metadata().is_err(), "a dead link goes");
        assert!(own.join("CLAUDE.md").exists() && own.join("rules/style.md").exists());
        assert_eq!(listing(&usual), before, "nothing was written there");
        share(&own, &usual);
        fs::remove_dir_all(&root).unwrap();
    }

    fn walk(folder: &Path) -> Vec<(PathBuf, u64)> {
        let mut all = Vec::new();
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else { continue };
            all.push((entry.path(), meta.len()));
            if meta.is_dir() {
                all.extend(walk(&entry.path()));
            }
        }
        all
    }
}
