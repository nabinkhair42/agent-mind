//! Tasks that start, and sessions that go on in a copy.

use super::accounts::Whose;
use super::claude::Begins;
use super::delivery::with_pictures;
use super::queue::{check, check_command, command, enqueue, enqueue_as, go_on, may_choose, named};
use super::{
    Account, Agent, AgentState, Blocked, Command, Homes, Res, What, accounts, acp, agents, claude, codex, cut, cut_off,
    free, is_id, note_of, opencode, runs_itself, source, vscode,
};
use crate::exchange::runs_here;
use crate::started::began_here;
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

pub use agentmind::store::REFUSED;

/// Only where it is known that the session then has no full access, because nobody is beside it.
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

/// The sessions of Claude Code and Codex that cannot go on, under the sentence that says why.
// shortcut: only the newest 200, because every device asks every few seconds.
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

/// `cwd` must be a project the graph already knows, because another device can ask for this and make up the `choice`.
pub fn start(store: &Store, homes: &Homes, agent: Agent, cwd: &str, text: &str, choice: &Choice) -> Res<String> {
    start_in(store, homes, agent, &known_project(store, cwd)?, None, text, choice)
}

/// Never with a folder that another device made up.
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

/// Only what the person typed can begin with a command, one of `task_commands`.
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

/// Can take ten seconds for Codex.
pub fn task_commands(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    account: Option<&Account>,
    folder: &Path,
) -> Res<Vec<Command>> {
    match agent {
        Agent::Claude => {
            agents::last_commands(store, &homes.data, folder, Some(account.map(|account| account.folder.as_path())))
        }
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

/// See `check` for the text.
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
        Agent::Copilot if begins.own.is_none() && in_vscode(homes, agent) => {
            taken().and_then(|(text, pictures)| vscode::start(&homes.vscode, folder, &text, &pictures, choice))
        }
        Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => {
            acp::start(&homes.data, agent, folder, Whose::new(begins.own), None, text, choice)
        }
        Agent::Cline => Err("AgentMind cannot start a task with Cline.".into()),
    }?;
    if agent == Agent::OpenCode {
        cut_off::runs(&homes.data, agent, &session, false);
    } else if free::frees(choice) {
        free::note(&homes.data, &session, true)?;
    }
    Ok(session)
}

/// Can take ten seconds.
pub fn can_start(homes: &Homes, agent: Agent) -> bool {
    match agent {
        Agent::Claude | Agent::Codex => agents::agent(agent, false) != AgentState::NotFound,
        Agent::Cline => false,
        _ => agents::is_here(agent) || in_vscode(homes, agent),
    }
}

/// Copilot starts with its own program, which needs no other window, and in VS Code only where that is missing. VS Code
/// leaves this folder when its agents have run once.
fn in_vscode(homes: &Homes, agent: Agent) -> bool {
    agent == Agent::Copilot && !agents::is_here(agent) && homes.vscode.join("agent-host").is_dir()
}

/// Can take ten seconds, and longer for one of ADR 0022.
pub fn task_models(homes: &Homes, agent: Agent, account: Option<&Account>) -> Res<Vec<Model>> {
    match agent {
        Agent::OpenCode => opencode::models_here(&homes.opencode),
        _ if account.is_none() && in_vscode(homes, agent) => vscode::models_here(&homes.vscode),
        _ => agents::models(homes, agent, account.map(|account| &*account.folder)),
    }
}

/// Can take ten seconds for an agent that is asked for them.
pub fn task_modes(homes: &Homes, agent: Agent) -> Res<Vec<Mode>> {
    match agent {
        Agent::OpenCode => opencode::modes_here(&homes.opencode),
        Agent::Grok => {
            let offers = match agents::agent(agent, false) {
                AgentState::Found { version, .. } if !version.is_empty() => !agents::older(&version, "2"),
                _ => acp::grok_modes(&homes.data),
            };
            Ok(if offers { acp::modes(agent) } else { Vec::new() })
        }
        _ if in_vscode(homes, agent) => Ok(modes::offered(agent)),
        _ => Ok(start_modes(agent)),
    }
}

/// Without asking. Of Copilot the ones that both of its ways have.
pub fn start_modes(agent: Agent) -> Vec<Mode> {
    match agent {
        // Until its device has answered, it could be Grok Build 1.
        Agent::Grok => Vec::new(),
        _ if acp::speaks(agent) => acp::modes(agent),
        _ => modes::offered(agent),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Again {
    pub agent: Agent,
    pub vscode: bool,
    pub session: String,
}

/// Not those of Claude Code and Codex. The newest first.
// shortcut: only 200, for the same reason as in `stuck`. An older one goes on from this computer.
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

/// For another device. `account` is one of this one.
pub fn start_from(
    store: &Store,
    homes: &Homes,
    (agent, account): (Agent, Option<&Account>),
    cwd: &str,
    sender: &Peer,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    may_choose(store, sender, choice)?;
    let (text, told) = named(store, "Task", sender, text)?;
    // That device sends the task of an agent only after a click of the person, or for their control room (ADR 0039). So it
    // starts like one that the person typed there.
    let text = if told { runs_here(text) } else { text };
    let own = store.is_connected(&sender.id)?;
    let begins = Begins {
        sender: (!own).then_some(&*sender.id),
        own: account.map(|account| &*account.folder),
        ..Begins::default()
    };
    let folder = known_project(store, cwd)?;
    if own && !told {
        return start_typed(store, homes, agent, &folder, account, &text, choice);
    }
    let started = check(&text).and_then(|()| starts(homes, agent, &folder, begins, &text, choice));
    let started = noted(store, agent, started)?;
    if told && let Err(e) = began_here(store, &started, sender, &text) {
        eprintln!("agentmind: who began a session was not noted: {e}"); // It runs all the same.
    }
    Ok(started)
}

pub fn fork(store: &Store, homes: &Homes, agent: Agent, session: &str, text: &str) -> Res<String> {
    noted(store, agent, forked(store, homes, agent, session, text))
}

fn forked(store: &Store, homes: &Homes, agent: Agent, session: &str, text: &str) -> Res<String> {
    check(text)?;
    let mut stmt = store.conn.prepare("SELECT cwd FROM source WHERE session = ?1 AND cwd <> ''")?;
    let cwd = stmt.query_row([session], |r| r.get::<_, String>(0)).optional()?;
    let cwd = &cwd.filter(|_| is_id(session)).ok_or("That session is not on this computer.")?;
    let path = source(store, session)?.unwrap_or_default().0;
    let choice = free::copied(&homes.data, agent, session, Path::new(&path), &Choice::default());
    if agent == Agent::Claude && !has_transcript(store, session)? {
        return Err(Blocked::TranscriptGone.into());
    }
    let own = accounts::own(&homes.data, Path::new(&path))?;
    let home = accounts::home(&homes.data, Path::new(&path));
    let (own, home) = (own.as_deref(), home.as_deref());
    match agent {
        // In its own account the copy would lie where the app of the first one never looks.
        Agent::Claude | Agent::Codex if home != own => {
            cut::whole(store, homes, agent, session, &path, &known_project(store, cwd)?, text, &choice)
        }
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
            let (folder, whose) = (known_project(store, cwd)?, Whose { own, home });
            acp::start(&homes.data, agent, &folder, whose, Some(session), text, &Choice::default())
        }
        Agent::Cline => Err("This agent cannot copy this session.".into()),
    }
}

/// The same session goes on with the login of another account (ADR 0033, 0040), first with what waits for it and then with
/// `text`. None is the usual one. Only after a click: that account gets the whole conversation. An empty field of
/// `choice` stays as the session has it, but it goes on without checks only when the person chose that now. Can take
/// half a minute.
pub fn go_on_as(
    store: &Store,
    homes: &Homes,
    session: &str,
    account: Option<&Account>,
    text: &str,
    choice: &Choice,
) -> Res<()> {
    let (path, cwd) = source(store, session)?.ok_or("That session is not on this computer.")?;
    let agent = Agent::of_source(&path);
    let went = || {
        check(text)?;
        choice.check()?;
        let own = accounts::own(&homes.data, Path::new(&path))?;
        let folder = account.map(|account| account.folder.clone());
        // It can have that account, and be open under another one: then `moves` says so.
        let has = own == folder && accounts::there(&homes.data, session, &path).is_none_or(|there| there == folder);
        if !accounts::same_session(&path) || has {
            return Err("This session cannot go on with that account.".into());
        }
        if steps::file(&path).is_none() {
            return Err(Blocked::TranscriptGone.into());
        }
        let (folder, choice) = (known_project(store, &cwd)?, keeps(store, session, &path, choice)?);
        moves(homes, session, &path, &folder, account)?;
        enqueue_as(store, session, text, &choice)?;
        go_on(store, session)
    };
    went().inspect_err(|why| note_of(&store.conn, Some(agent), session, What::NotStarted, &why.to_string()))
}

/// What goes with the first words that another account gets, where `choice` leaves it to the session.
pub(super) fn keeps(store: &Store, session: &str, transcript: &str, choice: &Choice) -> Res<Choice> {
    let mut choice = choice.clone();
    // Claude Code forgets the effort at each start, but not the model. Every agent keeps its mode (issue 100).
    if Agent::of_source(transcript) == Agent::Claude {
        let mut now = store.conn.prepare("SELECT body FROM node WHERE id = 'session:' || ?1")?;
        let now = now.query_row([session], |r| r.get::<_, String>(0)).optional()?;
        choice.effort = choice.effort.or(now.and_then(|now| Choice::from_body(&now).effort));
    }
    Ok(choice)
}

/// From now on that account works on the session. None is the usual one. An error when somebody has it open.
pub(super) fn moves(
    homes: &Homes,
    session: &str,
    transcript: &str,
    folder: &Path,
    account: Option<&Account>,
) -> Res<()> {
    let agent = Agent::of_source(transcript);
    // It keeps the mode that it is in now, also without checks (issue 100), and before its program ends, which notes it
    // too. A note from before does not count when the person left that mode in the agent meanwhile.
    let path = Path::new(transcript);
    let present = match agent {
        Agent::Claude => claude::present(path),
        Agent::Codex => codex::present(path).map(String::from),
        _ => None,
    };
    let free = free::runs(&homes.data, agent, session, path)
        || present.as_deref().is_some_and(modes::unchecked)
        || claude::is_free(session)
        || acp::is_free(session);
    match agent {
        Agent::Claude => claude::switch(&homes.data, session, folder, account),
        Agent::Codex => codex::go_on_with(homes, session, transcript, account),
        agent => acp::go_on_with(&homes.data, agent, session, transcript, account),
    }?;
    free::note(&homes.data, session, free)
}

pub fn copies(store: &Store, homes: &Homes, agent: Agent, session: &str, open: bool) -> Res<bool> {
    if let Some(copies) = crate::facts::copies_there(agent, open) {
        return Ok(copies);
    }
    if runs_itself(store, session)? { Ok(acp::copies(&homes.data, agent)) } else { Ok(open && agent == Agent::Copilot) }
}

/// Those of its helpers carry its id too.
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
