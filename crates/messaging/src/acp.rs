//! Sessions of Cursor, Antigravity, Kiro, Grok Build and Copilot's command line, which a program of AgentMind runs over the Agent Client
//! Protocol (ADR 0022). Each session has a program of its own. It lives as long as the session works and a little longer.
//! After that, or after AgentMind ended, it is a finished session that goes on with the next follow-up.

mod form;
mod link;
mod log;
mod now;
mod provider;
mod session;
mod told;

use crate::agents::{self, QUICK};
use crate::delivery::{Claimed, change, set_status, with_pictures};
use crate::{Agent, Blocked, Command, LiveSession, REFUSED, Res, Tell, free, note_of};
use agentmind::live::{Answer, Did, now};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Modes};
use agentmind::store::{Store, held};
use agentmind::{turns, usage};
use now::Note;
use provider::provider;
pub use provider::{running, takes};
use rusqlite::{OptionalExtension, params};
use session::{Opens, Session};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// The sessions whose programs run.
static OURS: Mutex<BTreeMap<String, Arc<Session>>> = Mutex::new(BTreeMap::new());

fn ours(session: &str) -> Option<Arc<Session>> {
    held(&OURS).get(session).filter(|session| !session.gone()).cloned()
}

/// Whether AgentMind runs this session itself.
pub fn has(session: &str) -> bool {
    ours(session).is_some()
}

/// Whether an agent speaks the protocol. Copilot does so only in the terminal.
pub fn speaks(agent: Agent) -> bool {
    provider(agent).is_some()
}

/// What the program of an agent is called. None for the others.
pub fn program(agent: Agent) -> Option<&'static str> {
    provider(agent).map(|provider| provider.program)
}

/// Asks the program of an agent for its version. None for the others.
pub fn version(agent: Agent) -> Option<Res<String>> {
    Some(agents::run(&provider(agent)?.place(), &["--version"], None, QUICK).and_then(agents::Output::checked))
}

/// Starts a session with a task, or a copy of the session `from`, and returns its id. `data` is AgentMind's own folder. Can take a minute.
pub fn start(data: &Path, agent: Agent, folder: &Path, from: Option<&str>, text: &str, choice: &Choice) -> Res<String> {
    let provider = provider(agent).ok_or("AgentMind cannot start this agent.")?;
    let session = Session::open(
        provider,
        folder,
        from.map_or(Opens::New, Opens::Copy),
        free::frees(choice) && provider.opens_free(),
    )?;
    let begun = begin(data, &session).and_then(|()| {
        remember(data, agent, &session.models());
        session.choose(choice)?;
        let (text, pictures) =
            if session.takes_pictures() { with_pictures(data, text, None)? } else { (text.into(), Vec::new()) };
        session.say(&text, &pictures, "")
    });
    if let Err(e) = begun {
        held(&OURS).remove(&session.id());
        session.close();
        return Err(e);
    }
    Ok(session.id())
}

fn begin(data: &Path, session: &Arc<Session>) -> Res<()> {
    if session.provider.agent == Agent::Cursor {
        session.write_down(data)?;
    }
    provider::note_ours(data, session.provider.agent, &session.id())?;
    note_copies(data, session);
    held(&OURS).insert(session.id(), session.clone());
    Ok(())
}

/// Where it stands that the server of an agent makes copies. Only a running one says so.
fn copying(data: &Path, agent: Agent) -> PathBuf {
    provider::notes(data).join(format!("{}.copies", agent.name()))
}

fn note_copies(data: &Path, session: &Session) {
    let note = copying(data, session.provider.agent);
    let _ = if session.copies() {
        std::fs::create_dir_all(provider::notes(data)).and_then(|()| std::fs::write(note, ""))
    } else {
        std::fs::remove_file(note)
    };
}

/// Whether the server of an agent said, when it ran last, that it makes a copy of a session.
pub fn copies(data: &Path, agent: Agent) -> bool {
    copying(data, agent).exists()
}

/// Hands a follow-up to a session, whose program starts first when it has none. An error says that nothing
/// was sent, or that nobody knows.
pub fn send(store: &Store, data: &Path, live: &LiveSession, followup: &Claimed, may_start: bool) -> Res<()> {
    // Without another word of the person it goes on as they chose, also with a new program.
    let free =
        followup.choice.mode.as_deref().map_or_else(|| free::since(data, &live.session).is_some(), modes::unchecked);
    let mut running = ours(&live.session);
    let again = running.take_if(|session| session.provider.opens_free() && session.free() != free);
    if let Some(session) = &again {
        session.close();
        held(&OURS).remove(&live.session);
    }
    let session = match running {
        Some(session) => session,
        None if !may_start => return Err(REFUSED.into()),
        None => {
            let provider = provider(live.agent).ok_or("AgentMind cannot go on with this session.")?;
            let ((path, _), folder) = (crate::source(store, &live.session)?.unwrap_or_default(), Path::new(&live.cwd));
            if !folder.is_dir() {
                return Err(Blocked::FolderGone.into());
            }
            if again.is_none() {
                provider.alone(data, &live.session, Path::new(&path))?;
            }
            let session = Session::open(provider, folder, Opens::Old(&live.session), free && provider.opens_free())?;
            begin(data, &session).inspect_err(|_| session.close())?;
            session
        }
    };
    let (text, pictures) = if session.takes_pictures() {
        with_pictures(data, &followup.text, followup.sender.as_deref())?
    } else {
        (followup.text.clone(), Vec::new())
    };
    let choice = Choice {
        mode: followup.choice.mode.clone().or_else(|| free.then(|| free_mode(live.agent)).flatten()),
        ..followup.choice.clone()
    };
    let done = session::hand_over(&session, &text, &pictures, followup, &choice);
    if done.is_ok() {
        free::note(data, &live.session, session.free())?;
    }
    settle(store, &live.session, &session)?;
    done
}

/// Takes what the program of a session said into the graph: what the agent started on, and that its turn broke off.
fn settle(store: &Store, id: &str, session: &Session) -> Res<()> {
    let notes = session.notes();
    if !notes.is_empty() {
        store.conn.execute_batch(crate::SCHEMA)?;
    }
    for note in notes {
        match note {
            Note::Read(key) => {
                let sql = "SELECT id FROM follow_up WHERE session = ?1 AND key = ?2 AND status IN ('sending', 'given') ORDER BY id DESC LIMIT 1";
                if let Some(row) = store.conn.query_row(sql, params![id, key], |row| row.get(0)).optional()? {
                    set_status(store, id, row, "sent")?;
                }
            }
            Note::Fills(used, size) => usage::fills(&store.conn, id, used, size)?,
            Note::Stopped(why) => change(store, id, |db| turns::stops(db, id, why))?,
            Note::Log(what, why) => note_of(&store.conn, Some(session.provider.agent), id, what, &why),
        }
    }
    Ok(())
}

/// The sessions of an agent that AgentMind runs. Also ends the programs that nobody needs any more.
pub fn sessions(store: &Store, agent: Agent) -> Res<Vec<LiveSession>> {
    let all: Vec<_> = held(&OURS)
        .iter()
        .filter(|(_, session)| session.provider.agent == agent)
        .map(|(id, session)| (id.clone(), session.clone()))
        .collect();
    let mut live = Vec::new();
    for (id, session) in all {
        settle(store, &id, &session)?;
        if session.rests() {
            session.close();
        }
        if session.gone() {
            settle(store, &id, &session)?; // What it said meanwhile would be lost.
            let mut ours = held(&OURS);
            if ours.get(&id).is_some_and(|now| Arc::ptr_eq(now, &session)) {
                ours.remove(&id);
            }
        } else {
            live.push(session.live());
        }
    }
    Ok(live)
}

/// Those of `wanted`, sessions with their folders, that have no program and can go on. Each has a follow-up.
pub fn finished(store: &Store, agent: Agent, wanted: &[(String, String)]) -> Res<Vec<LiveSession>> {
    let mut found = Vec::new();
    for (session, cwd) in wanted.iter().filter(|(session, _)| !has(session)) {
        if crate::source(store, session)?.is_some_and(|(path, _)| takes(&path)) {
            found.push(LiveSession {
                agent,
                session: session.clone(),
                cwd: cwd.clone(),
                busy: Some(false),
                started_at: None,
                needs_you: None,
                can_send: true,
                blocked: None,
                joins: false,
            });
        }
    }
    // Asked last, because it can start a program.
    found.retain(|_| agents::is_here(agent));
    Ok(found)
}

/// As `messaging::listen`.
pub fn listen(session: &str, tell: &mut Tell) -> Res<bool> {
    let Some(session) = ours(session) else { return Ok(false) };
    let (so_far, news) = session.join();
    drop(session);
    if !std::iter::once((Did::Rested, now())).chain(so_far).all(|did| tell(Some(did))) {
        return Ok(true);
    }
    loop {
        let on = match news.recv_timeout(Duration::from_secs(1)) {
            Ok(did) => tell(Some(did)),
            Err(RecvTimeoutError::Timeout) => tell(None),
            Err(RecvTimeoutError::Disconnected) => return Ok(false), // Its program has ended.
        };
        if !on {
            return Ok(true);
        }
    }
}

/// Ends the turn with this name. False when it was over before.
pub fn stop(session: &str, turn: &str) -> bool {
    ours(session).is_some_and(|session| session.stop(turn))
}

pub fn permit(session: &str, id: &str, answer: &Answer) -> Res<()> {
    ours(session).ok_or("This session is closed.")?.permit(id, answer)
}

pub fn commands(session: &str) -> Vec<Command> {
    ours(session).map(|session| session.commands()).unwrap_or_default()
}

/// The models that a session can go on with. A finished one has those that the agent named last.
pub fn session_models(data: &Path, agent: Agent, session: &str) -> Res<Vec<Model>> {
    ours(session).map_or_else(|| models(data, agent), |session| Ok(session.models()))
}

/// The modes of a session. A finished one can go on in each, and only the one without checks is known of it.
pub fn session_modes(data: &Path, agent: Agent, session: &str) -> Modes {
    let finished = || Modes {
        now: free::since(data, session).and_then(|_| modes::known(agent, &free_mode(agent)?)),
        all: modes(agent),
        ..Modes::default()
    };
    ours(session).map_or_else(finished, |session| session.modes())
}

fn free_mode(agent: Agent) -> Option<String> {
    modes(agent).pop().filter(modes::Mode::is_unchecked).map(|mode| mode.id)
}

/// Whether a program of ours runs this session without checks.
pub fn is_free(session: &str) -> bool {
    ours(session).is_some_and(|session| session.free())
}

/// The modes that a session over the protocol can be in. Copilot's Autopilot also allows everything there, which it does not
/// in VS Code.
pub fn modes(agent: Agent) -> Vec<modes::Mode> {
    modes::offered(agent).into_iter().filter(|mode| !provider::unchecked(&mode.id)).collect()
}

/// How long the models that an agent named are believed. Every session names them again.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The models an agent offers for a new task. Only an open session names them, so one is opened in AgentMind's own folder
/// when there was none for a week, and removed again where the agent can do that.
pub fn models(data: &Path, agent: Agent) -> Res<Vec<Model>> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    let (provider, file) = (
        provider(agent).ok_or("This agent names no models.")?,
        provider::notes(data).join(format!("{}.json", agent.name())),
    );
    let new = file
        .metadata()
        .and_then(|about| about.modified())
        .is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age < KEPT));
    if let Some(known) = std::fs::read(&file).ok().filter(|_| new).and_then(|text| serde_json::from_slice(&text).ok()) {
        return Ok(known);
    }
    std::fs::create_dir_all(provider::notes(data))?;
    let session = Session::open(provider, &provider::notes(data), Opens::New, false)?;
    note_copies(data, &session);
    let models = session.models();
    session.forget();
    remember(data, agent, &models);
    Ok(models)
}

/// Not needed for anything but a menu, so it is no problem when it fails.
fn remember(data: &Path, agent: Agent, models: &[Model]) {
    let folder = provider::notes(data);
    if let Ok(text) = serde_json::to_vec(models) {
        let _ = std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(folder.join(format!("{}.json", agent.name())), text));
    }
}

/// Ends the program of a session that the person deleted, and removes what AgentMind wrote down about it.
pub fn delete(data: &Path, session: &str) {
    let open = held(&OURS).remove(session);
    if let Some(session) = open {
        session.close();
    }
    log::remove(data, session);
    provider::forget_ours(data, session);
}

/// Ends every program, when AgentMind ends. What their agents wrote down stays, and so does each session.
pub fn end() {
    let all = std::mem::take(&mut *held(&OURS));
    std::thread::scope(|scope| all.values().for_each(|session| drop(scope.spawn(|| session.close()))));
}
