use super::folders::Folders;
use super::{Agents, PAUSE, Part, QUICK, safely, wait};
use crate::error::Res;
use crate::graph::Agent;
use crate::keeper::{Fact, kept};
use crate::live::wants;
use crate::wishes::Runs;
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_messaging::facts::Source;
use std::collections::{HashMap, HashSet};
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
        let heard = safely(|| Ok(messaging::facts::facts(&store, &folders.homes(), agent)));
        let messaging::facts::Heard { facts, error } = heard.unwrap_or_else(|_| messaging::facts::Heard {
            error: Some("It was not asked.".into()),
            ..Default::default()
        });
        if error.is_none() {
            let open: Vec<_> = facts.iter().map(|fact| fact.live.clone()).collect();
            safely(|| Ok(messaging::note_sizes(&store, &folders.homes(), agent, &open)?))
                .unwrap_or_else(|e| eprintln!("agentmind: no size of a context window: {e}"));
        }
        if agent == messaging::facts::IN_VSCODE {
            let runs = messaging::vscode_runs(&folders.homes());
            if agents.vscode.swap(runs, Ordering::Relaxed) != runs {
                changed();
            }
        }
        let took = asked.elapsed();
        let rest = took * if error.is_none() { 100 } else { 1 };
        let mut all: HashMap<String, Vec<Fact>> = HashMap::new();
        for (id, mut fact) in facts.into_iter().map(kept::fact) {
            if fact.says.needs_you.as_deref() == Some("It needs your permission to continue.") {
                fact.says.needs_you = wants(&store.conn, &id).or(fact.says.needs_you.take());
            }
            all.entry(id).or_default().push(fact);
        }
        for (id, facts) in &all {
            let says = |ours: bool| {
                let mut some = facts.iter().filter(|fact| (fact.from == Source::Own) == ours);
                some.find_map(|fact| Some((fact.from, fact.says.busy?)))
            };
            if let (Some(ours), Some(list)) = (says(true), says(false))
                && let Some(why) = agents.keeper.differs(id, ours, list)
            {
                messaging::note(&store.conn, id.trim_start_matches("session:"), messaging::What::Differs, &why);
            }
        }
        if agents.keeper.hear(agent, all, asked, error.is_some()) {
            changed();
            agents.wake_parts(&[Part::Send(agent)]);
        }
        // For the log, once for each time that it waits.
        let live = agents.keeper.live();
        let now: HashSet<String> = live
            .values()
            .filter(|open| open.agent == agent.name() && open.needs_you.is_some())
            .map(|open| open.session.clone())
            .collect();
        now.difference(&asking).for_each(|id| messaging::note(&store.conn, id, messaging::What::Asked, ""));
        asking = now;
        // Afterwards, because an agent that does not answer takes ten seconds.
        let now = messaging::goes_on(agent);
        if held(&agents.goes_on).insert(agent.name(), now) != Some(now) {
            changed();
        }
        // These two answer slowly each time, and no other computer asks for them.
        if !messaging::facts::FIRST.contains(&agent)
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
    let mut wishes = Runs::default();
    let (mut seen, mut theirs, mut queue) = ((0, 0), messaging::FromTeammates::default(), Vec::new());
    loop {
        messaging::tend(&store)?;
        let before = std::mem::replace(&mut queue, messaging::standing(&store)?);
        if before != queue {
            agents.read_now(); // What an agent took stands in its transcript soon.
        }
        if agents.caught_up() {
            let open = |session: &str| agents.keeper.open(&format!("session:{session}"));
            messaging::tidy(&folders.data, |session| open(session).map(|open| open.started_at));
        }
        // Before the first reading, one that went on meanwhile still looks stopped.
        let since = held(&agents.after_reset).filter(|_| agents.caught_up());
        let works = |session: &str| agents.keeper.open(&format!("session:{session}")).is_some_and(|open| open.works());
        let resumes =
            since.map(|since| messaging::go_on_after_reset(&store, since, works)).transpose()?.unwrap_or_default();
        if agents.caught_up() && looked.is_none_or(|at| at.elapsed() > ANSWERS) {
            looked = Some(Instant::now());
            messaging::note_answers(&store, works)?;
            messaging::tell_silent(&store, since.is_some(), |session| agents.does(&store, session))?;
        }
        if agents.caught_up() {
            wishes.look(&store, agents)?;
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
