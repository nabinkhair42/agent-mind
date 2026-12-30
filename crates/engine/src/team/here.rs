use crate::agents::{Agents, Folders};
use crate::app::{self, Reply, text};
use crate::choices::{Choices, tidy};
use crate::files;
use crate::graph;
use crate::shell::Start;
use crate::states::Works;
use crate::wanted::Starts;
use crate::wishes::Told;
use agentmind::attached::{self, Attached};
use agentmind::background::{State, Tasks};
use agentmind::live::Answer;
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::pictures;
use agentmind::secrets::clean;
use agentmind::steps::{Output, Step, record, stretch};
use agentmind::store::{Act, Store, Wish, held};
use agentmind::suggested::Told as InConversation;
use agentmind::team::Peer;
use agentmind::usage::{self, Breakdown};
use agentmind_changes::{self as changes, Around, Diff, FileChange, Scope};
use agentmind_messaging::{self as messaging, Agent};
use agentmind_sync::{self as sync, Behind, Changed, Fate, Grid, Handler, Live, Opened, Printed, Program, Work};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Semaphore, watch};

/// What teammates name is checked against what is really here.
pub(super) struct Here {
    pub(super) folders: Folders,
    pub(super) store: Arc<Mutex<Store>>,
    pub(super) agents: Arc<Agents>,
    pub(super) choices: Arc<Choices>,
    pub(super) wishes: Arc<Told>,
    pub(super) starts: Starts,
    pub(super) offer: Mutex<Option<Offer>>,
    pub(super) works: Works,
    pub(super) answering: Semaphore,
    // shortcut: it remembers one session, so two devices that look at two of them have it read again each time.
    pub(super) background: Mutex<Tasks>,
}

/// Kept until this computer's own rows change, because it takes reading every session, and every teammate asks.
pub(super) struct Offer {
    at: Instant,
    change: i64,
    what: Offered,
}

#[derive(Clone, Default)]
struct Offered {
    folders: Vec<String>,
    projects: Vec<String>,
    agents: Vec<String>,
    /// See `messaging::again`.
    again: Vec<messaging::Again>,
    stuck: BTreeMap<String, Vec<String>>,
    worktrees: BTreeMap<String, Option<String>>,
}

/// A folder can be removed without a change in the graph. Until this is over, a task there fails with a message.
const OFFER: Duration = Duration::from_secs(10 * 60);

/// The commands of one session that another device gets, beside those that still run.
const MOST_TASKS: usize = 500;

impl Handler for Here {
    fn trusts(&self, peer: &Peer) -> bool {
        held(&self.store).is_mine(&peer.id).unwrap_or(false)
    }

    fn follow_up(&self, session: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        let store = held(&self.store);
        let sources = graph::sources(&store.conn).map_err(app::text)?;
        let (agent, _) = sources.get(&own(session)).ok_or("that session is not on this computer")?;
        if let Some(Err(why)) = self.agents.goes_on(*agent)
            && !self.agents.keeper.live().contains_key(&own(session))
        {
            return Err(why.to_string());
        }
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let id = messaging::enqueue_from(&store, session, sender, &text, choice).map_err(app::text)?;
        self.choices.leaves(session, choice);
        self.agents.wake();
        Ok(id.to_string())
    }

    fn new_task(&self, agent: &str, folder: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        let agent = known(agent)?;
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let id = messaging::start_from(&store, &self.folders.homes(), agent, folder, sender, &text, choice)
            .map_err(app::text)?;
        self.agents.wake();
        Ok(id)
    }

    fn go_on(&self, session: &str, agent: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        let folder = app::folder(&self.store, &own(session))?;
        if !folder.is_dir() {
            return Err(app::GONE.into());
        }
        if self.agents.keeper.open(&own(session)).is_some_and(|open| open.works()) {
            return Err(app::STILL_WORKS.into());
        }
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let id = messaging::start_in(&store, &self.folders.homes(), known(agent)?, &folder, None, &text, choice)
            .map_err(|e| clean(&app::text(e)))?;
        self.agents.wake();
        Ok(id)
    }

    fn models(&self, agent: &str) -> Reply<Vec<Model>> {
        messaging::task_models(&self.folders.homes(), known(agent)?, None).map_err(text)
    }

    fn task_modes(&self, agent: &str) -> Reply<Modes> {
        Ok(Modes {
            now: None,
            all: messaging::task_modes(&self.folders.homes(), known(agent)?).map_err(text)?,
            ..Modes::default()
        })
    }

    fn session_models(&self, session: &str) -> Reply<Vec<Model>> {
        session_models(&self.folders, session)
    }

    fn session_modes(&self, session: &str) -> Reply<Modes> {
        session_modes(&self.folders, session)
    }

    fn choose(&self, session: &str, pick: Pick, on: bool, ago: u64, sender: &Peer) -> Reply<i64> {
        let sources = graph::sources(&held(&self.store).conn).map_err(app::text)?;
        let (agent, _) = sources.get(&own(session)).ok_or("that session is not on this computer")?;
        let pick = tidy(pick, Some(*agent)).ok_or("that cannot be chosen here")?;
        Ok(self.choices.pick(&self.folders, session, pick, on, ago, Some(&sender.id)))
    }

    fn lead(&self, session: &str, by: &str, act: &Act, sender: &Peer) -> Reply<String> {
        let by = held(&self.store).theirs(&sender.id, by).map_err(text)?;
        crate::lead::act(&self.folders, &self.store, &self.agents, &by, session, act)
    }

    fn suggestions(&self, session: &str, open: &[String]) -> Reply<InConversation> {
        row(&held(&self.store), &own(session), ["session", "session"])?;
        let mut told = self.starts.suggestions(session, open)?;
        // Nothing of an account leaves this computer (ADR 0029).
        told.tasks.iter_mut().filter_map(|one| one.plan.as_mut()).for_each(|plan| plan.account = None);
        Ok(told)
    }

    fn suggested(&self, session: &str, id: &str, start: bool) -> Reply<()> {
        row(&held(&self.store), &own(session), ["session", "session"])?;
        if start { self.starts.start_suggestion(session, id) } else { self.starts.drop_suggestion(session, id) }
    }

    fn wish(&self, wish: &Wish, sender: &Peer) -> Reply<i64> {
        let text = attached::unpack(&self.folders.data, &sender.id, &wish.text).map_err(app::text)?;
        let store = held(&self.store);
        store.merge_wish(&Wish { text, ..wish.clone() }).map_err(app::text)?;
        self.wishes.note(&sender.id, wish);
        store.wishes_at().map_err(app::text)
    }

    fn stop(&self, session: &str, turn: &str) -> Reply<()> {
        self.agents.keeper.stop(&own(session), || stop(&self.folders, session, turn))?;
        self.agents.wake();
        Ok(())
    }

    fn permit(&self, session: &str, id: &str, answer: &Answer) -> Reply<()> {
        self.agents.keeper.answer(&own(session), id, || permit(&self.folders, session, id, answer))?;
        self.agents.wake();
        Ok(())
    }

    fn come(&self, session: &str, on: bool) -> Reply<()> {
        come(&self.folders, session, on, None)?;
        self.agents.wake();
        Ok(())
    }

    fn let_go(&self, session: &str, sure: bool) -> Reply<()> {
        let_go(&self.folders, session, sure)?;
        self.agents.wake();
        Ok(())
    }

    fn shell(&self, session: &str, mark: &str, grid: Grid, out: Arc<Printed>) -> Reply<Box<dyn Program>> {
        let session = own(session);
        let folder = app::folder(&self.store, &session)?;
        let more = app::terminal_of(&held(&self.store), &self.folders.data, &session);
        let start = Start { folder: &folder, more, size: grid.into(), data: &self.folders.data, mark };
        Ok(Box::new(start.far(out).map_err(text)?))
    }

    fn live(&self) -> Live {
        // First, because an agent that answers in between would be in neither.
        let silent = self.agents.keeper.silent();
        let live = self.agents.keeper.live();
        let mut works = self.works.of(&self.store, live.keys());
        let store = held(&self.store);
        let paused = self.agents.paused(&store, &live).unwrap_or_default();
        let coming = messaging::coming(&store).unwrap_or_default();
        let pause =
            |id: &str| paused.get(id).map(|pause| sync::Paused { why: pause.why.name().into(), until: pause.until });
        let mut sessions: Vec<_> = live
            .into_iter()
            .map(|(id, session)| sync::LiveSession {
                paused: pause(&id),
                moves: session.moves && self.agents.moves(Agent::named(&session.agent)),
                does: works.remove(&id).unwrap_or_default(),
                helpers: self.agents.helpers(&session.session),
                ..session
            })
            .collect();
        sessions.sort_by(|a, b| a.session.cmp(&b.session));
        let change =
            store.conn.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0)).unwrap_or_default();
        let mut offer = held(&self.offer);
        if !offer.as_ref().is_some_and(|o| o.change == change && o.at.elapsed() < OFFER) {
            let (projects, folders) =
                graph::folders(&store.conn).unwrap_or_default().into_iter().map(|f| (f.project, f.path)).unzip();
            // An agent that has worked here is installed here.
            let sources = graph::sources(&store.conn).unwrap_or_default();
            let worktrees = graph::worktrees(&sources);
            let mut agents: Vec<_> = sources.into_values().map(|s| s.0.name().into()).collect();
            agents.sort();
            agents.dedup();
            let again = messaging::again(&store).unwrap_or_default();
            let stuck = messaging::stuck(&store).unwrap_or_default();
            *offer = Some(Offer {
                at: Instant::now(),
                change,
                what: Offered { folders, projects, agents, again, stuck, worktrees },
            });
        }
        let Offered { folders, projects, agents, again, stuck, worktrees } =
            offer.as_ref().map(|offer| offer.what.clone()).unwrap_or_default();
        let goes_on = messaging::facts::FIRST
            .into_iter()
            .filter(|agent| self.agents.goes_on(*agent) == Some(Ok(true)))
            .map(|agent| agent.name().into());
        let looks = messaging::ASKED
            .into_iter()
            .filter(|agent| self.agents.goes_on(*agent).is_none() || silent.contains_key(agent.name()))
            .map(|agent| agent.name().into())
            .collect();
        let starts = self.agents.starts();
        let here = |agent: Agent, vscode: bool| {
            if vscode {
                self.agents.vscode_runs()
            } else {
                messaging::facts::goes_on_by_start(agent) && starts.contains(&agent)
                    || self.agents.goes_on(agent) == Some(Ok(true))
            }
        };
        let again = again.into_iter().filter(|one| here(one.agent, one.vscode)).map(|one| one.session).collect();
        let starts = starts
            .iter()
            .filter(|agent| !messaging::facts::FIRST.contains(agent))
            .map(|agent| agent.name().into())
            .collect();
        // Added accounts have an id there and no agent's name. Nothing of them leaves this computer.
        let mut limits = agentmind::usage::limits(&store.conn).unwrap_or_default();
        limits.retain(|limit| Agent::named(&limit.agent).is_some());
        let unknown = silent.into_values().flatten().flatten().map(|(_, open)| open.session).collect();
        Live {
            sessions,
            unknown,
            folders,
            projects,
            agents,
            again,
            stuck,
            worktrees,
            starts,
            goes_on: goes_on.collect(),
            looks,
            refuses: messaging::refuses(&store).unwrap_or_default(),
            chooses: true,
            switches: true,
            modes: true,
            leads: Some(store.own_leads().unwrap_or_default()),
            suggests: true,
            coming: Some(coming),
            choices: Some(self.choices.of_here(|id| store.is_mine(id).unwrap_or(false))),
            wish_lists: store.wishes_at().ok(),
            takes_files: true,
            limits,
            version: crate::start::VERSION.into(),
            ..Default::default()
        }
    }

    fn follow(&self, id: &str) -> Reply<watch::Receiver<agentmind::live::Live>> {
        row(&held(&self.store), id, ["session", "subagent"])?;
        Ok(crate::live::follow_here(self.agents.clone(), self.folders.clone(), self.store.clone(), id))
    }

    fn steps(&self, message: &str) -> Reply<Option<Vec<Step>>> {
        let stretch = {
            let store = held(&self.store);
            stretch(&store.conn, row(&store, message, ["message", "submessage"])?).map_err(text)?
        };
        stretch.map_or(Ok(None), |stretch| stretch.steps().map_err(text))
    }

    fn wants(&self, file: &Attached, sender: &Peer) -> Reply<bool> {
        attached::wants(&self.folders.data, &sender.id, file).map_err(text)
    }

    fn take(&self, file: &Attached, bytes: &[u8], sender: &Peer) -> Reply<()> {
        attached::take(&self.folders.data, &sender.id, file, bytes).map_err(text)
    }

    fn pictures(&self, message: &str) -> Reply<Vec<Option<Vec<u8>>>> {
        let place = {
            let store = held(&self.store);
            pictures::place(&store.conn, row(&store, message, ["message", "submessage"])?).map_err(text)?
        };
        let pictures = place.map(|place| place.read()).transpose().map_err(text)?;
        Ok(attached::sendable(pictures.unwrap_or_default()))
    }

    fn output(&self, id: &str, step: &str) -> Reply<Option<Output>> {
        let record = {
            let store = held(&self.store);
            row(&store, id, ["session", "subagent"])?;
            record(&store.conn, id).map_err(text)?
        };
        record.map_or(Ok(None), |record| record.output(step).map_err(text))
    }

    fn step_pictures(&self, id: &str, step: &str) -> Reply<Vec<Option<Vec<u8>>>> {
        let record = {
            let store = held(&self.store);
            row(&store, id, ["session", "subagent"])?;
            record(&store.conn, id).map_err(text)?
        };
        let pictures = record.map(|record| record.pictures(step)).transpose().map_err(text)?;
        Ok(attached::sendable(pictures.unwrap_or_default()))
    }

    fn context(&self, session: &str) -> Reply<Option<Breakdown>> {
        let written = {
            // An AgentMind up to 0.8.6 leaves out the first part.
            let (store, session) = (held(&self.store), own(session.trim_start_matches("session:")));
            row(&store, &session, ["session", "session"])?;
            usage::written(&store.conn, &session).map_err(text)?
        };
        written.map_or(Ok(None), |written| written.read().map_err(text))
    }

    fn background(&self, session: &str, open: &[String]) -> Reply<Behind> {
        let session = own(session);
        row(&held(&self.store), &session, ["session", "session"])?;
        let all = app::behind(&self.store, &self.agents, &self.folders, &self.background, &session, open)?;
        let counts = |ix: usize, state| ix < MOST_TASKS || state == State::Runs;
        Ok(all.into_iter().enumerate().filter(|(ix, (task, _))| counts(*ix, task.state)).map(|(_, one)| one).collect())
    }

    fn end_background(&self, session: &str, task: &str) -> Reply<()> {
        let session = own(session);
        row(&held(&self.store), &session, ["session", "session"])?;
        app::end_behind(&self.store, &self.agents, &self.folders, &session, task)
    }

    fn branches(&self, session: &str) -> Reply<(String, String)> {
        app::branches(&self.store, &own(session))
    }

    fn around(&self, session: &str) -> Reply<Around> {
        app::around(&self.store, &own(session))
    }

    fn answer(&self, session: &str, question: &str, aside: bool, sender: &Peer) -> Reply<String> {
        let _place = self
            .answering
            .try_acquire()
            .map_err(|_| "Its computer already answers other questions. Ask again in a minute.")?;
        // Its own connection, because the agent can take long.
        let (store, homes) = (Store::open(&self.folders.graph()).map_err(text)?, self.folders.homes());
        if aside {
            // shortcut: a stop there does not come here, so the copy still answers. Tell it when copies get expensive.
            let question = attached::unpack(&self.folders.data, &sender.id, question).map_err(text)?;
            let stop = AtomicBool::new(false);
            return messaging::answer_aside(&store, &homes, session, &question, Some(&sender.id), &stop);
        }
        messaging::answer(&store, &homes, session, question, messaging::ANSWER_TIME)
    }

    fn work(&self, id: &str, from: &str) -> Reply<Vec<Work>> {
        let from = {
            let store = held(&self.store);
            row(&store, id, ["session", "subagent"])?;
            row(&store, from, ["message", "submessage"])?
        };
        app::note_old_work(&self.store, id).map_err(text)?;
        let store = held(&self.store);
        let page = graph::messages(&store.conn, id, graph::Place::From(from)).map_err(text)?;
        let work = |message: graph::Message| {
            Ok(Work {
                message: graph::node_id(&store.conn, message.key).map_err(text)?,
                worked: message.worked,
                thought: message.thought.map(|thought| (thought.title, thought.ms, thought.text)),
                ended: message.ended.is_some(),
                seconds: message.ended.and_then(|ended| ended.seconds),
            })
        };
        page.messages.into_iter().map(work).collect()
    }

    fn fate(&self, queued: &str, sender: &Peer) -> Fate {
        let status = queued.parse().ok().map(|id| messaging::status_for(&held(&self.store), id, &sender.id));
        match status {
            Some(Ok(Some(status))) if status == "sent" => Fate::Sent,
            Some(Ok(Some(status))) if status == "joined" => Fate::Joined,
            Some(Ok(Some(status))) => match status.strip_prefix("failed: ") {
                Some(why) => Fate::Failed(why.into()),
                None => Fate::Waits,
            },
            // It could not be read now. The teammate asks again.
            Some(Err(_)) => Fate::Waits,
            _ => Fate::Gone,
        }
    }

    fn files(&self, folder: &str) -> Reply<Vec<String>> {
        changes::files(folder.as_ref()).map_err(text)
    }

    fn session_files(&self, session: &str, sender: &Peer) -> Reply<Vec<String>> {
        let folder = app::folder(&self.store, &own(session))?;
        match folder.is_dir() {
            false => Err(app::GONE.into()),
            true if self.trusts(sender) => changes::files(&folder).map_err(text),
            true => files::shared(&folder, None),
        }
    }

    fn ignored(&self, session: &str, open: &[String]) -> Reply<Vec<String>> {
        changes::ignored(&app::folder(&self.store, &own(session))?, open).map_err(text)
    }

    fn find_file(&self, session: &str, from: &str, path: &str, sender: &Peer) -> Reply<Option<String>> {
        let folder = app::folder(&self.store, &own(session))?;
        let find = if self.trusts(sender) { files::find_from } else { files::find_shared };
        Ok(find(&folder, from, path))
    }

    fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>, sender: &Peer) -> Reply<Opened> {
        let folder = app::folder(&self.store, &own(session))?;
        let open = if self.trusts(sender) { files::opened } else { files::opened_shared };
        Ok(open(&folder, path, known))
    }

    fn move_follow_up(&self, queued: &str, before: Option<&str>, sender: &Peer) -> Reply<()> {
        let id = |queued: &str| queued.parse().map_err(|_| "it does not know this follow-up".to_string());
        messaging::move_from(&held(&self.store), id(queued)?, before.map(id).transpose()?, &sender.id).map_err(text)
    }

    fn send_now(&self, queued: &str, sender: &Peer) -> Reply<()> {
        let id = queued.parse().map_err(|_| "it does not know this follow-up")?;
        messaging::send_now_from(&held(&self.store), id, &sender.id).map_err(text)?;
        self.agents.wake();
        Ok(())
    }

    fn unanswered(&self, computer: &str) -> Vec<String> {
        messaging::unanswered(&held(&self.store), computer).unwrap_or_default()
    }

    fn ended(&self, computer: &str, request: &str, fate: Fate) {
        let status = match fate {
            Fate::Waits | Fate::Joined => {
                if let Err(e) = messaging::joined(&held(&self.store), computer, request, fate == Fate::Joined) {
                    eprintln!("agentmind: where a follow-up is was not saved: {e}");
                }
                return;
            }
            Fate::Sent => "sent".into(),
            Fate::Failed(why) => format!("failed: {why}"),
            Fate::Gone => "failed: It was removed on that computer before its agent took it.".into(),
        };
        if let Err(e) = messaging::ended(&held(&self.store), computer, request, &status) {
            eprintln!("agentmind: the end of a follow-up was not saved: {e}");
        }
    }

    fn changed_files(&self, session: &str, scope: &Scope) -> Reply<Changed> {
        app::changed_files(&self.store, &own(session), scope)
    }

    fn diff(&self, changed: &Changed, file: &FileChange) -> Reply<Diff> {
        changes::diff(&changed.folder, &changed.scope, file).map_err(text)
    }
}

/// With its own connection, because the agent can take ten seconds. What it printed can stand in the error.
pub(crate) fn session_models(folders: &Folders, session: &str) -> Reply<Vec<Model>> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::session_models(&store, &folders.homes(), session).map_err(|e| clean(&app::text(e)))
}

pub(crate) fn session_modes(folders: &Folders, session: &str) -> Reply<Modes> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::session_modes(&store, &folders.homes(), session).map_err(|e| clean(&app::text(e)))
}

pub(crate) fn stop(folders: &Folders, session: &str, turn: &str) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::stop(&store, &folders.homes(), session, turn).map_err(|e| clean(&app::text(e)))
}

/// `account` is as in `messaging::continue_here`, and only for the person at this computer.
pub(crate) fn come(
    folders: &Folders,
    session: &str,
    on: bool,
    account: Option<(Option<&messaging::Account>, &str, &Choice)>,
) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    let done = match on {
        true => messaging::continue_here(&store, session, account),
        false => messaging::stay(&store, session),
    };
    done.map_err(|e| clean(&app::text(e)))
}

pub(crate) fn let_go(folders: &Folders, session: &str, sure: bool) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::let_go(&store, &folders.homes(), session, sure).map_err(|e| clean(&app::text(e)))
}

pub(crate) fn permit(folders: &Folders, session: &str, id: &str, answer: &Answer) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::permit(&store, &folders.homes(), session, id, answer).map_err(|e| clean(&app::text(e)))
}

fn known(agent: &str) -> Reply<Agent> {
    Agent::named(agent).ok_or_else(|| "that agent is not known on this computer".into())
}

/// A teammate's session is never found by it, because only this computer's own have a transcript here.
pub(super) fn own(session: &str) -> String {
    format!("session:{session}")
}

/// What this computer got from others is never found.
fn row(store: &Store, id: &str, kinds: [&str; 2]) -> Reply<i64> {
    let found = store.conn.query_row(
        "SELECT rowid FROM node WHERE id = ?1 AND kind IN (?2, ?3)",
        [id, kinds[0], kinds[1]],
        |r| r.get(0),
    );
    found.ok().filter(|_| !id.contains(":@")).ok_or_else(|| "that is not on this computer".into())
}
