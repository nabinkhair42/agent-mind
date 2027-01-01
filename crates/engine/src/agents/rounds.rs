use super::folders::Folders;
use super::{Agents, LOOK, PAUSE, Part, QUICK, safely, wait};
use crate::error::Res;
use crate::graph::Agent;
use crate::import;
use crate::keeper::{Fact, kept};
use crate::live::wants;
use crate::wishes::Runs;
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_messaging::facts::Source;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Our own programs and the mod in a session of Claude Code say at once what changed, so nobody has to ask for it.
pub(super) fn notice(
    data: &Path,
    worked: &impl Fn(&[Agent], bool),
    changed: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let (mut signs, mut own) = (messaging::signs(data), messaging::facts::own_facts());
    while wait(woken, QUICK) {
        let before = std::mem::replace(&mut own, messaging::facts::own_facts());
        let new = |all: &[messaging::facts::Fact], other: &[messaging::facts::Fact]| -> Vec<Agent> {
            all.iter().filter(|fact| !other.contains(fact)).map(|fact| fact.live.agent).collect()
        };
        let mut who = [new(&own, &before), new(&before, &own)].concat();
        if !who.is_empty() {
            changed();
        }
        let now = messaging::signs(data);
        if std::mem::replace(&mut signs, now) != now {
            who.push(Agent::Claude);
        }
        who.sort_by_key(|agent| agent.name());
        who.dedup();
        if !who.is_empty() {
            worked(&who, true);
        }
    }
    Ok(())
}

/// How long an agent is left alone after it `took` so long to answer. One that works is asked more often, because not
/// every session says when its turn ends or that it waits for the person.
pub(super) fn rests(agent: Agent, took: Duration, works: bool, failed: bool) -> Duration {
    let longest = if works { (took * 4).clamp(PAUSE, 10 * PAUSE) } else { 10 * PAUSE };
    match works {
        _ if failed => took.clamp(PAUSE, longest),
        _ if messaging::facts::asks_a_program(agent) => (took * 100).clamp(PAUSE, longest),
        true => (took * 20).clamp(LOOK, longest),
        false => (took * 100).clamp(LOOK, longest),
    }
}

/// Asks an agent again when one of its sessions did something or says so, and after a rest.
pub(super) fn watch(
    agent: Agent,
    folders: &Folders,
    agents: &Agents,
    changed: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    let mut asking = HashSet::new();
    let mut looked: Option<Instant> = None;
    loop {
        if !may_ask(agent, &store, agents)? {
            if !wait(woken, PAUSE) {
                return Ok(());
            }
            continue;
        }
        let asked = Instant::now();
        let heard = safely(|| Ok(messaging::facts::facts(&store, &folders.homes(), agent)));
        let took = asked.elapsed();
        // These answer slowly, or change seldom.
        let looks = looked.is_none_or(|at| at.elapsed() >= PAUSE);
        if looks {
            looked = Some(Instant::now());
        }
        let messaging::facts::Heard { facts, error } = heard.unwrap_or_else(|_| messaging::facts::Heard {
            error: Some("It was not asked.".into()),
            ..Default::default()
        });
        if error.is_none() {
            let open: Vec<_> = facts.iter().map(|fact| fact.live.clone()).collect();
            safely(|| Ok(messaging::note_sizes(&store, &folders.homes(), agent, &open)?))
                .unwrap_or_else(|e| eprintln!("agentmind: no size of a context window: {e}"));
        }
        if looks && agent == messaging::facts::IN_VSCODE {
            let runs = messaging::vscode_runs(&folders.homes());
            if agents.vscode.swap(runs, Ordering::Relaxed) != runs {
                changed();
            }
        }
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
        let now = if looks { messaging::goes_on(agent) } else { held(&agents.goes_on)[agent.name()] };
        if held(&agents.goes_on).insert(agent.name(), now) != Some(now) {
            changed();
        }
        // These two answer slowly each time, and no other computer asks for them.
        if looks
            && !messaging::facts::FIRST.contains(&agent)
            && agents.note_start(agent, messaging::can_start(&folders.homes(), agent))
        {
            changed();
        }
        if !wait(woken, rests(agent, took, agents.works(agent), error.is_some())) {
            return Ok(());
        }
    }
}

/// Before the person said yes to its import, an agent is not asked anything and none of its programs starts, except
/// for a session that they began or went on with here, while our own program runs it (issue 90).
fn may_ask(agent: Agent, store: &Store, agents: &Agents) -> Res<bool> {
    let found: Vec<Agent> = agents.found().into_iter().map(|(agent, _)| agent).collect();
    Ok(import::allowed(&store.conn, &found)?.contains(&agent)
        || messaging::facts::own_facts().iter().any(|fact| fact.live.agent == agent))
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
/// A look at the finished tasks reads the whole overview.
const FINISHED: Duration = Duration::from_secs(60);

/// `answered` says that a teammate who sent a follow-up here can hear more about it.
pub(super) fn tend(
    folders: &Folders,
    agents: &Agents,
    changed: &impl Fn(),
    answered: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    let (mut looked, mut finished): (Option<Instant>, Option<Instant>) = (None, None);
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
            wishes.look(folders, &store, agents)?;
        }
        if agents.caught_up() && finished.is_none_or(|at| at.elapsed() > FINISHED) {
            finished = Some(Instant::now());
            agents.finished.get().inspect(|put_away| put_away());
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
