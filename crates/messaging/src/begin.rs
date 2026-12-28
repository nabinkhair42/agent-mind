//! Tasks that start, and sessions that go on in a copy.

use super::claude::Begins;
use super::delivery::with_pictures;
use super::modes::NOT_YOURS;
use super::queue::{check, check_command, command, enqueue, may_choose, named};
use super::{
    Account, Agent, AgentState, Blocked, Command, Homes, Res, What, accounts, acp, agents, claude, codex, free, is_id,
    note_of, opencode, runs_itself, vscode,
};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Mode};
use agentmind::steps;
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind::turns;
use agentmind::turns::Rights;
use rusqlite::OptionalExtension;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What a teammate gets for a finished session that only its person may start again.
pub use agentmind::store::REFUSED;

/// Whether a teammate's follow-up may start a finished session again: only where it is known that the session then has no
/// full access, because nobody is beside it. An open session takes what teammates write.
pub(super) fn may_start(store: &Store, agent: Agent, session: &str) -> Res<bool> {
    Ok(match agent {
        // It goes on in a mode that AgentMind chose or knows, see `claude::go_on`.
        Agent::Claude => true,
        Agent::Codex => held_back(turns::rights(&store.conn)?.get(session)),
        _ => false,
    })
}

fn held_back(rights: Option<&Rights>) -> bool {
    rights.is_some_and(|rights| *rights != Rights::Full)
}

/// The sessions of Codex that no teammate starts again, the newest first, so that nobody writes to one in vain.
// shortcut: only 200, because every teammate asks every few seconds. An older one refuses after the sending.
pub fn refuses(store: &Store) -> Res<Vec<String>> {
    let rights = turns::rights(&store.conn)?;
    let mut stmt = store.conn.prepare_cached("SELECT session, path FROM source ORDER BY modified DESC")?;
    let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
    let refused = all
        .into_iter()
        .filter(|(session, path)| Agent::of_source(path) == Agent::Codex && !held_back(rights.get(session)));
    Ok(refused.map(|(session, _)| session).take(200).collect())
}

/// The sessions of Claude Code and Codex that cannot go on, under the sentence that says why.
// shortcut: only the newest 200, for the same reason as in `refuses`.
pub fn stuck(store: &Store) -> Res<BTreeMap<String, Vec<String>>> {
    let mut stmt =
        store.conn.prepare_cached("SELECT session, path, cwd FROM source WHERE cwd <> '' ORDER BY modified DESC")?;
    let all = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(String, String, String)>, _>>()?;
    let (mut there, mut found, mut stuck) = (HashMap::new(), HashSet::new(), BTreeMap::<_, Vec<_>>::new());
    for (session, path, cwd) in all {
        let agent = Agent::of_source(&path);
        // The transcripts of helpers lie in folders of their own. Of two of one session the newest counts.
        if !matches!(agent, Agent::Claude | Agent::Codex)
            || Path::new(&path).components().any(|part| part.as_os_str() == "subagents")
            || !found.insert(session.clone())
        {
            continue;
        }
        let why = if !*there.entry(cwd).or_insert_with_key(|cwd| Path::new(cwd).is_dir()) {
            Blocked::FolderGone
        } else if agent == Agent::Claude && !Path::new(&path).exists() {
            Blocked::TranscriptGone
        } else {
            continue;
        };
        stuck.entry(why.to_string()).or_default().push(session);
        if stuck.values().map(Vec::len).sum::<usize>() == 200 {
            break;
        }
    }
    Ok(stuck)
}

/// Starts a new session on this computer and returns its id. `cwd` must be a project the graph already
/// knows, because another device can ask for this. It can also make up the `choice`.
pub fn start(store: &Store, homes: &Homes, agent: Agent, cwd: &str, text: &str, choice: &Choice) -> Res<String> {
    start_in(store, homes, agent, &known_project(store, cwd)?, None, text, choice)
}

/// Starts a new session in any folder, and with an account that the person added or None for the usual one. Never with a
/// folder or an account that another device names.
pub fn start_in(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    folder: &Path,
    account: Option<&Account>,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    let begins = Begins { own: account.map(|account| &*account.folder), ..Begins::default() };
    noted(store, agent, check(text).and_then(|()| starts(homes, agent, folder, begins, text, choice)))
}

/// The same with what the person typed at this computer. Only that can begin with a command, one of `task_commands`.
pub fn start_typed(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    folder: &Path,
    account: Option<&Account>,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    let known = |name: &str| {
        let listed = task_commands(store, homes, agent, account, folder).unwrap_or_default();
        listed.iter().any(|command| command.name == name)
    };
    match command(text).filter(|(name, _)| known(name)) {
        Some((name, rest)) if agent == Agent::Codex => {
            start_in(store, homes, agent, folder, account, &codex::skill(name, rest), choice)
        }
        Some(_) => {
            let begins = Begins { own: account.map(|account| &*account.folder), ..Begins::default() };
            let started = check_command(text).and_then(|()| starts(homes, agent, folder, begins, text.trim(), choice));
            noted(store, agent, started)
        }
        None => start_in(store, homes, agent, folder, account, text, choice),
    }
}

/// The commands and skills that the text of a new task can name. Can take ten seconds for Codex.
pub fn task_commands(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    account: Option<&Account>,
    folder: &Path,
) -> Res<Vec<Command>> {
    match agent {
        Agent::Claude => agents::last_commands(store, &homes.data, folder),
        Agent::Codex => Ok(codex::skills(account.map_or(&homes.codex, |account| &account.folder), folder)),
        _ => Ok(Vec::new()),
    }
}

fn noted(store: &Store, agent: Agent, started: Res<String>) -> Res<String> {
    match &started {
        Ok(session) => note_of(&store.conn, Some(agent), session, What::Started, ""),
        Err(why) => note_of(&store.conn, Some(agent), "", What::NotStarted, &why.to_string()),
    }
    started
}

/// The caller has looked at the text, see `check`.
fn starts(homes: &Homes, agent: Agent, folder: &Path, begins: Begins, text: &str, choice: &Choice) -> Res<String> {
    let sender = begins.sender;
    choice.check()?;
    // The modes of OpenCode are the person's own, so its server knows them.
    if agent != Agent::OpenCode {
        modes::check(agent, choice.mode.as_deref())?;
    }
    let taken = || with_pictures(&homes.data, text, sender);
    let session = match agent {
        Agent::Claude => claude::start(&homes.data, folder, begins, text, choice),
        Agent::Codex => codex::start(homes, folder, begins, text, choice),
        // A teammate's task would run with nobody beside it who can answer what the agent asks.
        _ if sender.is_some() => Err("Only the person at that computer can start this agent.".into()),
        Agent::OpenCode => {
            taken().and_then(|(text, pictures)| opencode::start(&homes.opencode, folder, &text, &pictures, choice))
        }
        Agent::Copilot if in_vscode(homes, agent) => {
            taken().and_then(|(text, pictures)| vscode::start(&homes.vscode, folder, &text, &pictures, choice))
        }
        Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => {
            acp::start(&homes.data, agent, folder, None, text, choice)
        }
        Agent::Cline => Err("AgentMind cannot start a task with Cline.".into()),
    }?;
    if agent != Agent::OpenCode && free::frees(choice) {
        free::note(&homes.data, &session, true)?;
    }
    Ok(session)
}

/// Whether a new task can start with an agent on this computer. Can take ten seconds.
pub fn can_start(homes: &Homes, agent: Agent) -> bool {
    match agent {
        Agent::Claude | Agent::Codex => agents::agent(agent, false) != AgentState::NotFound,
        Agent::Cline => false,
        _ => agents::is_here(agent) || in_vscode(homes, agent),
    }
}

/// Copilot starts with its own program, which needs no other window, and in VS Code only where that is missing. What a task
/// can choose has to come from the same one. VS Code leaves this folder when its agents have run once.
fn in_vscode(homes: &Homes, agent: Agent) -> bool {
    agent == Agent::Copilot && !agents::is_here(agent) && homes.vscode.join("agent-host").is_dir()
}

/// The models that an agent here offers for a new task. Empty when it offers none. Can take ten seconds, and longer for one of
/// ADR 0022.
pub fn task_models(homes: &Homes, agent: Agent, account: Option<&Account>) -> Res<Vec<Model>> {
    match agent {
        Agent::OpenCode => opencode::models_here(&homes.opencode),
        _ if in_vscode(homes, agent) => vscode::models_here(&homes.vscode),
        _ => agents::models(homes, agent, account.map(|account| &*account.folder)),
    }
}

/// The modes that a new task can begin in. Can take ten seconds for an agent that is asked for them.
pub fn task_modes(homes: &Homes, agent: Agent) -> Res<Vec<Mode>> {
    match agent {
        Agent::OpenCode => opencode::modes_here(&homes.opencode),
        _ if in_vscode(homes, agent) => Ok(modes::offered(agent)),
        _ => Ok(start_modes(agent)),
    }
}

/// Those that are known without asking. Of Copilot they are the ones that both of its ways have.
pub fn start_modes(agent: Agent) -> Vec<Mode> {
    if acp::speaks(agent) { acp::modes(agent) } else { modes::offered(agent) }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Again {
    pub agent: Agent,
    /// VS Code has to run for it.
    pub vscode: bool,
    pub session: String,
}

/// The finished sessions of the agents other than Claude Code and Codex that can go on with a follow-up, the newest first.
// shortcut: only 200, for the same reason as in `refuses`. An older one goes on from this computer.
pub fn again(store: &Store) -> Res<Vec<Again>> {
    let mut stmt = store.conn.prepare_cached("SELECT session, path FROM source ORDER BY modified DESC")?;
    let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
    let goes = |(session, path): (String, String)| match Agent::of_source(&path) {
        Agent::Claude | Agent::Codex => None,
        agent if agent == Agent::OpenCode || acp::takes(&path) => Some(Again { agent, vscode: false, session }),
        agent => (agent == Agent::Copilot).then_some(Again { agent, vscode: true, session }),
    };
    Ok(all.into_iter().filter_map(goes).take(200).collect())
}

/// Like `start`, for another computer in the team. The agent is told who sent the task.
pub fn start_from(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    cwd: &str,
    sender: &Peer,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    may_choose(store, sender, choice)?;
    let (text, told) = named(store, "Task", sender, text)?;
    if told && choice.mode.is_some() {
        return Err(NOT_YOURS.into());
    }
    // What the person sent from another computer of theirs may read what one typed here may.
    let sender = if store.is_mine(&sender.id)? && !told { None } else { Some(&*sender.id) };
    // A teammate gets the usual account, and never hears of another one.
    let begins = Begins { sender, ..Begins::default() };
    let folder = known_project(store, cwd)?;
    noted(store, agent, check(&text).and_then(|()| starts(homes, agent, &folder, begins, &text, choice)))
}

/// Goes on from a session of this computer in a new one, which begins with `text`, and returns its id. The old one stays.
pub fn fork(store: &Store, homes: &Homes, agent: Agent, session: &str, text: &str) -> Res<String> {
    noted(store, agent, forked(store, homes, agent, session, text))
}

fn forked(store: &Store, homes: &Homes, agent: Agent, session: &str, text: &str) -> Res<String> {
    check(text)?;
    let mut stmt = store.conn.prepare("SELECT cwd FROM source WHERE session = ?1 AND cwd <> ''")?;
    let cwd = stmt.query_row([session], |r| r.get::<_, String>(0)).optional()?;
    let cwd = &cwd.filter(|_| is_id(session)).ok_or("That session is not on this computer.")?;
    let path = super::source(store, session)?.unwrap_or_default().0;
    let choice = free::copied(&homes.data, agent, session, Path::new(&path), &Choice::default());
    // The task would begin without it.
    if agent == Agent::Claude && !has_transcript(store, session)? {
        return Err(Blocked::TranscriptGone.into());
    }
    let own = accounts::own(&homes.data, Path::new(&path))?;
    let own = own.as_deref();
    match agent {
        Agent::Claude => {
            let begins = Begins { from: Some(session), sender: None, own };
            claude::start(&homes.data, &known_project(store, cwd)?, begins, text, &choice)
        }
        Agent::Codex => {
            let begins = Begins { from: Some(session), sender: None, own };
            codex::start(homes, &known_project(store, cwd)?, begins, text, &choice)
        }
        Agent::OpenCode => {
            let copy = opencode::fork(&homes.opencode, session, None)?;
            // Through the queue, so an answer that gets lost makes no second copy.
            enqueue(store, &copy, text)?;
            Ok(copy)
        }
        Agent::Copilot if !runs_itself(store, session)? => {
            let (text, pictures) = with_pictures(&homes.data, text, None)?;
            vscode::fork(
                &homes.vscode,
                session,
                &known_project(store, cwd)?,
                vscode::Keep::All,
                &text,
                &pictures,
                &Choice::default(),
            )
        }
        _ if !runs_itself(store, session)? => Err("This agent cannot copy this session.".into()),
        Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => {
            acp::start(&homes.data, agent, &known_project(store, cwd)?, Some(session), text, &Choice::default())
        }
        Agent::Cline => Err("This agent cannot copy this session.".into()),
    }
}

/// Goes on with a session of Claude Code in a copy that belongs to another account, and returns its id. None is the usual
/// account. Only after a click: the other account gets the whole conversation.
pub fn copy_to(store: &Store, homes: &Homes, session: &str, account: Option<&Account>, text: &str) -> Res<String> {
    let copied = || {
        check(text)?;
        let cwd = super::source(store, session)?.ok_or("That session is not on this computer.")?.1;
        // Not that of a helper, which can carry the id of the session.
        let path = steps::transcript(&store.conn, &format!("session:{session}"))?.0.ok_or(Blocked::TranscriptGone)?;
        let own = account.map(|account| &*account.folder);
        if Agent::of_source(&path) != Agent::Claude || accounts::own(&homes.data, Path::new(&path))?.as_deref() == own {
            return Err("This session cannot go on with that account.".into());
        }
        if !has_transcript(store, session)? {
            return Err(Blocked::TranscriptGone.into());
        }
        let folder = known_project(store, &cwd)?;
        let begins = Begins { from: Some(&path), sender: None, own };
        // It goes on in the mode of the session, but without checks only after a new yes.
        let mode = claude::present(Path::new(&path)).filter(|mode| !modes::unchecked(mode));
        claude::start(&homes.data, &folder, begins, text, &Choice { mode, ..Choice::default() })
    };
    noted(store, Agent::Claude, copied())
}

pub fn copies(store: &Store, homes: &Homes, agent: Agent, session: &str, open: bool) -> Res<bool> {
    if let Some(copies) = crate::facts::copies_there(agent, open) {
        return Ok(copies);
    }
    if runs_itself(store, session)? { Ok(acp::copies(&homes.data, agent)) } else { Ok(open && agent == Agent::Copilot) }
}

/// Whether Claude Code still has the transcript of a session. Those of its helpers carry its id too.
pub fn has_transcript(store: &Store, session: &str) -> Res<bool> {
    let mut stmt = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1")?;
    let paths = stmt.query_map([session], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(paths.iter().map(Path::new).any(|path| path.file_stem().is_some_and(|name| name == session) && path.exists()))
}

pub(super) fn known_project(store: &Store, cwd: &str) -> Res<PathBuf> {
    let folder = Path::new(cwd);
    let real =
        folder.canonicalize().ok().filter(|p| p.is_dir()).ok_or("That folder does not exist on this computer.")?;
    let mut stmt = store.conn.prepare("SELECT DISTINCT cwd FROM source")?;
    for known in stmt.query_map([], |r| r.get::<_, String>(0))? {
        if Path::new(&known?).canonicalize().is_ok_and(|p| p == real) {
            return Ok(folder.to_path_buf());
        }
    }
    Err("No agent has worked in that folder yet, so AgentMind will not start one there.".into())
}
