//! Sessions over the Agent Client Protocol (ADR 0022). Each has a program of its own, which lives as long as the
//! session works and a little longer. After that it is a finished session that goes on with the next follow-up.

mod form;
mod log;
mod now;
mod provider;
mod session;
mod told;

use crate::accounts::{self, Account, Own, Whose};
use crate::agents::{self, QUICK, SIGNED_OUT};
use crate::delivery::{Claimed, change, given, set_status, with_pictures};
use crate::line::{self, Line as _};
use crate::{Agent, Blocked, LiveSession, REFUSED, Res, cut_off, free, note_of};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Modes};
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use agentmind::turns::{self, Why};
use agentmind::usage;
use now::Note;
pub use provider::{began_grok, running, takes};
pub(crate) use provider::{of_program, provider};
use session::{Opens, Session};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

fn ours(session: &str) -> Option<Arc<Session>> {
    line::own(session)
}

/// Grok Build holds a session for up to this long after its program ended.
const HOLDS: Duration = Duration::from_secs(1);

/// Copilot does so only in the terminal.
pub fn speaks(agent: Agent) -> bool {
    provider(agent).is_some()
}

pub fn program(agent: Agent) -> Option<&'static str> {
    provider(agent).map(|provider| provider.program)
}

pub fn place(agent: Agent) -> Option<String> {
    provider(agent).map(provider::Provider::place)
}

pub fn sign_in(agent: Agent) -> Option<&'static str> {
    provider(agent).map(|provider| provider.sign_in)
}

pub fn version(agent: Agent) -> Option<Res<String>> {
    Some(agents::run(&provider(agent)?.place(), &["--version"], None, QUICK).and_then(agents::Output::checked))
}

/// Begins a new session, or a copy of `from`, and returns its id. Can take a minute.
pub(crate) fn start(
    data: &Path,
    agent: Agent,
    folder: &Path,
    whose: Whose,
    from: Option<&str>,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    let opens = from.map_or(Opens::New, |from| Opens::Copy(from, None));
    started(data, agent, folder, whose, opens, text, choice)
}

/// A copy of a session of Kiro that ends with the turn of the prompt that Kiro named `at`.
pub(crate) fn branch(
    data: &Path,
    folder: &Path,
    whose: Whose,
    from: &str,
    at: &str,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    started(data, Agent::Kiro, folder, whose, Opens::Copy(from, Some(at)), text, choice)
}

fn started(
    data: &Path,
    agent: Agent,
    folder: &Path,
    whose: Whose,
    opens: Opens,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    let provider = provider(agent).ok_or("AgentMind cannot start this agent.")?;
    let session = Session::open(data, provider, folder, whose, opens, free::frees(choice) && provider.opens_free())?;
    let begun = begin(data, &session).and_then(|()| {
        remember(data, agent, whose.own, &session.models());
        // The copy of Grok Build lies beside the first one.
        if agent == Agent::Grok && whose.own != whose.home {
            let account = accounts::all(data).into_iter().find(|account| Some(&*account.folder) == whose.own);
            accounts::go_on_with(data, &session.id(), account.as_ref().map(|account| &*account.id), None)?;
        }
        session.choose(choice)?;
        let (text, pictures) =
            if session.takes_pictures() { with_pictures(data, text, None)? } else { (text.into(), Vec::new()) };
        session.say(&text, &pictures, "")
    });
    if let Err(e) = begun {
        line::end(&session.id());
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
    note_options(data, session);
    session.noted_in(data);
    line::keep(session.clone());
    Ok(())
}

/// Notes that the server of an agent makes copies, because only a running one says so.
fn copying(data: &Path, agent: Agent) -> PathBuf {
    provider::notes(data).join(format!("{}.copies", agent.name()))
}

fn note_options(data: &Path, session: &Session) {
    let note = |file: PathBuf, has: bool| {
        let _ = if has {
            std::fs::create_dir_all(provider::notes(data)).and_then(|()| std::fs::write(file, ""))
        } else {
            std::fs::remove_file(file)
        };
    };
    let agent = session.provider.agent;
    note(copying(data, agent), session.copies());
    if agent == Agent::Grok {
        note(provider::notes(data).join("grok.modes"), !session.modes().all.is_empty());
    }
}

/// Its version command can fail even when the server offers modes.
pub fn grok_modes(data: &Path) -> bool {
    provider::notes(data).join("grok.modes").exists()
}

/// As the server said when it ran last.
pub fn copies(data: &Path, agent: Agent) -> bool {
    copying(data, agent).exists()
}

/// An error says that nothing was sent, or that nobody knows.
pub fn send(store: &Store, data: &Path, live: &LiveSession, followup: &Claimed, may_start: bool) -> Res<()> {
    // Without another word of the person it goes on as they chose, also with a new program.
    let free =
        followup.choice.mode.as_deref().map_or_else(|| free::since(data, &live.session).is_some(), modes::unchecked);
    let mut running = ours(&live.session);
    let again = running.take_if(|session| session.provider.opens_free() && session.free() != free);
    if let Some(session) = &again {
        session.close();
        line::end(&live.session);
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
            let path = Path::new(&path);
            if again.is_none() {
                provider.alone(data, &live.session, path)?;
            }
            let (own, home) = (accounts::own(data, path)?, accounts::home(data, path));
            let whose = Whose { own: own.as_deref(), home: home.as_deref() };
            let (old, free) = (Opens::Old(&live.session), free && provider.opens_free());
            let open = || Session::open(data, provider, folder, whose, old, free);
            let session = open().or_else(|why| {
                if again.is_none() {
                    return Err(why);
                }
                std::thread::sleep(HOLDS);
                open()
            })?;
            begin(data, &session).inspect_err(|_| {
                session.close();
            })?;
            session
        }
    };
    if followup.text.is_empty() {
        return session.settle(store); // It was only to be opened here.
    }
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
    session.settle(store)?;
    done
}

/// None is the usual account. From now on it works on the session, which stays the same one (ADR 0040). Can take ten
/// seconds.
pub fn go_on_with(data: &Path, agent: Agent, session: &str, transcript: &str, account: Option<&Account>) -> Res<()> {
    let provider = provider(agent).ok_or("AgentMind cannot go on with this session.")?;
    let open = ours(session);
    match &open {
        Some(open) if open.live().busy == Some(true) => return Err(accounts::WORKS.into()),
        Some(_) => {}
        None => provider.alone(data, session, Path::new(transcript))?,
    }
    // Version 1 of Grok Build does not say it, and then refuses the first message.
    if account.is_some_and(|account| matches!(accounts::signed_in(agent, Some(&account.folder)), Ok(false))) {
        return Err(SIGNED_OUT.into());
    }
    accounts::go_on_with(data, session, account.map(|account| &*account.id), None)?;
    line::end(session);
    if open.is_some() && agent == Agent::Grok {
        std::thread::sleep(HOLDS);
    }
    Ok(())
}

fn settle(store: &Store, session: &Session) -> Res<()> {
    let id = &session.id();
    let notes = session.notes();
    if !notes.is_empty() {
        store.conn.execute_batch(crate::SCHEMA)?;
    }
    for note in notes {
        match note {
            Note::Read(key) => {
                if let Some(row) = given(store, id, &key)? {
                    set_status(store, id, row, "sent")?;
                }
            }
            Note::Fills(used, size) => usage::fills(&store.conn, id, used, size)?,
            Note::Waits(key) => {
                if let Some(row) = given(store, id, &key)? {
                    set_status(store, id, row, "waiting")?;
                }
            }
            Note::Unread(key, why) => match given(store, id, &key)? {
                Some(row) => set_status(
                    store,
                    id,
                    row,
                    &format!("failed: {}", clip(&clean(&agentmind::turns::plain(&why)), 300)),
                )?,
                // The first words of a task are in no queue.
                None if key.is_empty() => {
                    cut_off::fails(store, id, None, &clip(&clean(&agentmind::turns::plain(&why)), 300))?
                }
                None => {}
            },
            Note::Failed(why) => cut_off::fails(store, id, None, &clip(&clean(&why), 300))?,
            Note::UsedUp => change(store, id, |db| turns::stops(db, id, Why::Credit))?,
            Note::Log(what, why) => note_of(&store.conn, Some(session.provider.agent), id, what, &why),
        }
    }
    Ok(())
}

/// `wanted` are sessions with their folders. Each has a follow-up.
pub fn finished(store: &Store, agent: Agent, wanted: &[(String, String)]) -> Res<Vec<LiveSession>> {
    let mut found = Vec::new();
    for (session, cwd) in wanted.iter().filter(|(session, _)| !line::has(session)) {
        if crate::source(store, session)?.is_some_and(|(path, _)| takes(&path)) {
            found.push(LiveSession::free(agent, session, cwd));
        }
    }
    // Asked last, because it can start a program.
    found.retain(|_| agents::is_here(agent));
    Ok(found)
}

/// A finished one has those that the agent named last.
pub fn session_models(data: &Path, agent: Agent, own: Own, session: &str) -> Res<Vec<Model>> {
    ours(session).map_or_else(|| models(data, agent, own), |session| Ok(session.models()))
}

/// A finished one can go on in each, and only the one without checks is known of it.
pub fn session_modes(data: &Path, agent: Agent, session: &str) -> Modes {
    let finished = || Modes {
        now: free::since(data, session).and_then(|_| modes::known(agent, &free_mode(agent)?)),
        all: modes(agent),
        ..Modes::default()
    };
    // As `turn_to` does it.
    ours(session).map_or_else(finished, |session| Modes { at_once: !session.free(), ..session.modes() })
}

/// False when AgentMind runs none, and then the next message does it.
pub fn turn_to(session: &str, mode: &str) -> Res<bool> {
    ours(session).map_or(Ok(false), |session| session.turn_to(mode))
}

fn free_mode(agent: Agent) -> Option<String> {
    modes(agent).pop().filter(modes::Mode::is_unchecked).map(|mode| mode.id)
}

pub fn is_free(session: &str) -> bool {
    ours(session).is_some_and(|session| session.free())
}

/// Over the protocol Copilot's Autopilot also allows everything, which it does not in VS Code.
pub fn modes(agent: Agent) -> Vec<modes::Mode> {
    modes::offered(agent).into_iter().filter(|mode| mode.is_unchecked() || !provider::unchecked(&mode.id)).collect()
}

/// Every session names the models again.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Only an open session names them, so one is opened in AgentMind's own folder when there was none for a week, and
/// removed again where the agent can do that.
pub fn models(data: &Path, agent: Agent, own: Own) -> Res<Vec<Model>> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    let (provider, file) = (provider(agent).ok_or("This agent names no models.")?, named(data, agent, own));
    let new = file
        .metadata()
        .and_then(|about| about.modified())
        .is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age < KEPT));
    if let Some(known) = std::fs::read(&file).ok().filter(|_| new).and_then(|text| serde_json::from_slice(&text).ok()) {
        return Ok(known);
    }
    std::fs::create_dir_all(provider::notes(data))?;
    let session = Session::open(data, provider, &provider::notes(data), Whose::new(own), Opens::New, false)?;
    note_options(data, &session);
    let models = session.models();
    session.forget();
    remember(data, agent, own, &models);
    Ok(models)
}

/// Another account can have others. The folder of an added one is named like `grok-2`.
fn named(data: &Path, agent: Agent, own: Own) -> PathBuf {
    let account = own.and_then(Path::file_name).unwrap_or(agent.name().as_ref());
    provider::notes(data).join(format!("{}.json", account.display()))
}

/// Only for a menu, so it may fail.
fn remember(data: &Path, agent: Agent, own: Own, models: &[Model]) {
    if let Ok(text) = serde_json::to_vec(models) {
        let _ =
            std::fs::create_dir_all(provider::notes(data)).and_then(|()| std::fs::write(named(data, agent, own), text));
    }
}

pub fn delete(data: &Path, session: &str) {
    line::end(session);
    log::remove(data, session);
    provider::forget_ours(data, session);
}
