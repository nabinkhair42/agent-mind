//! The rounds of the other parts: which sessions are open, what is delivered to them, and what goes on by itself.

use super::folders::Folders;
use super::{Agents, PAUSE, Part, QUICK, safely, wait};
use crate::error::Res;
use crate::graph::{Agent, LiveMap};
use crate::live::wants;
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_sync::LiveSession;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Asks an agent again when one of its sessions did something, or when the mod in one says so. Otherwise it rests a
/// hundred times as long as the agent took to answer, because a question can start its whole program. While one works it
/// rests shorter: not every session says when its turn ends.
pub(super) fn watch(
    agent: Agent,
    folders: &Folders,
    agents: &Agents,
    changed: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    let mut asking = HashSet::new();
    loop {
        let asked = Instant::now();
        let answer = safely(|| Ok(messaging::live_sessions(&store, &folders.homes(), agent)?));
        if let Ok(open) = &answer {
            safely(|| Ok(messaging::note_sizes(&store, &folders.homes(), agent, open)?))
                .unwrap_or_else(|e| eprintln!("agentmind: no size of a context window: {e}"));
        }
        if agent == Agent::Copilot {
            let runs = messaging::vscode_runs(&folders.homes());
            if agents.vscode.swap(runs, Ordering::Relaxed) != runs {
                changed();
            }
        }
        let took = asked.elapsed();
        let rest = took * if answer.is_ok() { 100 } else { 1 };
        let answer = answer.map(|sessions| {
            let named = |s: messaging::LiveSession| (format!("session:{}", s.session), shared(s));
            let mut live: LiveMap = sessions.into_iter().map(named).collect();
            for (id, open) in &mut live {
                if open.needs_you.as_deref() == Some("It needs your permission to continue.") {
                    open.needs_you = wants(&store.conn, id).or(open.needs_you.take());
                }
            }
            // For the log, once for each time that it waits.
            let now: HashSet<String> =
                live.values().filter(|open| open.needs_you.is_some()).map(|open| open.session.clone()).collect();
            now.difference(&asking).for_each(|id| messaging::note(&store.conn, id, messaging::What::Asked, ""));
            asking = now;
            live
        });
        if agents.hear(agent, answer.ok()) {
            changed();
            // One of its sessions may be free now.
            agents.wake_parts(&[Part::Send(agent)]);
        }
        // Afterwards, because an agent that does not answer takes ten seconds.
        let now = messaging::goes_on(agent);
        if held(&agents.goes_on).insert(agent.name(), now) != Some(now) {
            changed();
        }
        // These two answer slowly each time, and no other computer asks for them.
        if !matches!(agent, Agent::Claude | Agent::Codex)
            && agents.note_start(agent, messaging::can_start(&folders.homes(), agent))
        {
            changed();
        }
        let longest = if agents.works(agent) { (took * 4).clamp(PAUSE, 10 * PAUSE) } else { 10 * PAUSE };
        if !wait(woken, rest.clamp(PAUSE, longest)) {
            return Ok(());
        }
    }
}

/// In the form that also travels between computers.
fn shared(s: messaging::LiveSession) -> LiveSession {
    let (agent, blocked) = (s.agent.name().into(), s.blocked.map(|b| b.to_string()));
    LiveSession {
        agent,
        session: s.session,
        busy: s.busy,
        started_at: s.started_at,
        needs_you: s.needs_you,
        can_send: s.can_send,
        blocked,
        paused: None,
        joins: s.joins,
        does: Default::default(),
    }
}

pub(super) fn deliver(agent: Agent, folders: &Folders, agents: &Agents, woken: &Receiver<()>) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    loop {
        let before = store.conn.total_changes();
        messaging::deliver(&store, &folders.homes(), agent)?;
        if store.conn.total_changes() != before {
            agents.wake_parts(&[Part::Queue]);
        }
        if !wait(woken, PAUSE) {
            return Ok(());
        }
    }
}

/// Between two looks for sessions that answered, and for those that never did.
const ANSWERS: Duration = Duration::from_secs(10);

/// `answered` says that a teammate who sent a follow-up here can hear more about it.
pub(super) fn tend(
    folders: &Folders,
    agents: &Agents,
    changed: &impl Fn(),
    answered: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    let mut looked: Option<Instant> = None;
    let (mut seen, mut theirs, mut queue) = ((0, 0), messaging::FromTeammates::default(), Vec::new());
    loop {
        messaging::tend(&store)?;
        let before = std::mem::replace(&mut queue, messaging::standing(&store)?);
        if before != queue {
            agents.read_now(); // What an agent took stands in its transcript soon.
        }
        // Before the first reading, one that went on meanwhile still looks stopped.
        let since = held(&agents.after_reset).filter(|_| agents.caught_up());
        let works = |session: &str| {
            let live = agents.live();
            live.get(&format!("session:{session}")).is_some_and(|s| s.busy == Some(true) || s.needs_you.is_some())
        };
        let resumes =
            since.map(|since| messaging::go_on_after_reset(&store, since, works)).transpose()?.unwrap_or_default();
        if agents.caught_up() && looked.is_none_or(|at| at.elapsed() > ANSWERS) {
            looked = Some(Instant::now());
            messaging::note_answers(&store, works)?;
            messaging::tell_silent(&store, since.is_some(), |session| agents.does(&store, session))?;
        }
        let before = std::mem::replace(&mut *held(&agents.resumes), resumes.clone());
        if before != resumes {
            changed();
        }
        // Moves on when this connection or any other, such as the Claude Code mod's, writes to the graph.
        let now = (store.conn.total_changes(), written(&store)?);
        if std::mem::replace(&mut seen, now) != now {
            changed();
            // Not for every write: a sync writes too, and would bring about the next one.
            let now = messaging::from_teammates(&store)?;
            if std::mem::replace(&mut theirs, now) != now {
                answered();
            }
        }
        if !rest(&store, &queue, now.1, woken)? {
            return Ok(());
        }
    }
}

/// Another number after each write of another connection.
fn written(store: &Store) -> Res<i64> {
    Ok(store.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
}

/// Waits like `wait`, and also ends when somebody changed the `queue`, as it was when the graph had this `version`.
pub(super) fn rest(store: &Store, queue: &[messaging::Standing], mut version: i64, woken: &Receiver<()>) -> Res<bool> {
    if !queue.iter().any(|one| matches!(one.status.as_str(), "waiting" | "sending" | "given")) {
        return Ok(wait(woken, PAUSE));
    }
    let begun = Instant::now();
    while begun.elapsed() < PAUSE {
        match woken.recv_timeout(QUICK) {
            Ok(()) => {
                woken.try_iter().for_each(drop);
                break;
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(false),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = written(store)?;
        if std::mem::replace(&mut version, now) != now && messaging::standing(store)? != queue {
            break;
        }
    }
    Ok(true)
}
