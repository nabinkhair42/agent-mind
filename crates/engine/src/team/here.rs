use crate::agents::{Agents, Folders};
use crate::app::{self, Reply, text};
use crate::choices::{Choices, tidy};
use crate::files::{self, change};
use crate::graph;
use crate::marks::{Marks, last_did};
use crate::shell::{Hold, Start};
use crate::states::Works;
use crate::wanted::Starts;
use crate::wishes::Told;
use agentmind::accounts::{self, Accounts, Login, Whose};
use agentmind::attached::{self, Attached};
use agentmind::background::{State, Tasks};
use agentmind::live::Answer;
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::pictures;
use agentmind::secrets::clean;
use agentmind::steps::{Output, Step, record, stretch, transcript};
use agentmind::store::{Act, SessionMark, Store, Wish, held};
use agentmind::suggested::Told as InConversation;
use agentmind::team::Peer;
use agentmind::usage::{self, Breakdown};
use agentmind_changes::{self as changes, Around, Diff, FileChange, Scope};
use agentmind_messaging::{self as messaging, Agent, Stopped};
use agentmind_sync::{
    self as sync, Behind, Changed, Counted, Deed, Edit, Fate, Grid, Handler, How, Live, Opened, Printed, Program,
    Saved, Stamp, Work,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Semaphore, watch};

/// What other devices name is checked against what is really here.
pub(super) struct Here {
    pub(super) folders: Folders,
    pub(super) store: Arc<Mutex<Store>>,
    pub(super) agents: Arc<Agents>,
    pub(super) choices: Arc<Choices>,
    pub(super) wishes: Arc<Told>,
    pub(super) marks: Arc<Marks>,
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
    whose: BTreeMap<String, Option<String>>,
    copies: Vec<String>,
    stuck: BTreeMap<String, Vec<String>>,
    worktrees: BTreeMap<String, Option<String>>,
}

/// A folder can be removed without a change in the graph. Until this is over, a task there fails with a message.
const OFFER: Duration = Duration::from_secs(10 * 60);

/// The commands of one session that another device gets, beside those that still run.
const MOST_TASKS: usize = 500;

/// Only its own sessions, so that no device speaks for another one. A starter on a third device goes with the id of it.
pub(super) fn began(store: &Store) -> BTreeMap<String, sync::Began> {
    let all = messaging::starters(store).unwrap_or_default().into_iter();
    let began = |(session, by): (String, String)| {
        let own = session.strip_prefix("session:").filter(|own| !own.starts_with('@'))?;
        let began = match store.owner(&by).ok()? {
            Some((computer, _, there)) => sync::Began { by: there, on: Some(computer) },
            None => sync::Began { by: by.strip_prefix("session:").filter(|by| !by.starts_with('@'))?.into(), on: None },
        };
        Some((own.to_string(), began))
    };
    all.filter_map(began).collect()
}

impl Handler for Here {
    fn follow_up(&self, session: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        // The list and the files of the skills are those of this computer.
        let text = &app::told(&self.folders, &self.agents, &own(session), text)?;
        // First, because an agent can take ten seconds to list its commands.
        if messaging::command(text).is_some() && !app::is_command(&self.folders, &self.agents, &own(session), text)? {
            return Err("the agent of that session does not offer this command".into());
        }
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

    fn new_task(
        &self,
        (agent, account): (&str, Option<&str>),
        folder: &str,
        text: &str,
        choice: &Choice,
        sender: &Peer,
    ) -> Reply<String> {
        let agent = known(agent)?;
        let account = self.account(agent, account)?;
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let text = app::told_task(&self.folders, agent, account.as_ref(), Path::new(folder), &text);
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let with = (agent, account.as_ref());
        let id = messaging::start_from(&store, &self.folders.homes(), with, folder, sender, &text, choice)
            .map_err(app::text)?;
        self.agents.started(&self.folders, &id);
        Ok(id)
    }

    fn go_on(
        &self,
        session: &str,
        (agent, account): (&str, Option<&str>),
        text: &str,
        choice: &Choice,
        sender: &Peer,
    ) -> Reply<String> {
        let agent = known(agent)?;
        let account = self.account(agent, account)?;
        let folder = app::folder(&self.store, &own(session))?;
        if !folder.is_dir() {
            return Err(app::GONE.into());
        }
        if self.agents.keeper.open(&own(session)).is_some_and(|open| open.works()) {
            return Err(app::STILL_WORKS.into());
        }
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let text = app::told_task(&self.folders, agent, account.as_ref(), &folder, &text);
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let homes = self.folders.homes();
        let id = messaging::start_in(&store, &homes, agent, &folder, account.as_ref(), &text, choice)
            .map_err(|e| clean(&app::text(e)))?;
        self.agents.started(&self.folders, &id);
        Ok(id)
    }

    fn act(&self, deed: &Deed, sender: &Peer) -> Reply<()> {
        match deed {
            Deed::Delete { sessions } => {
                let sessions: Vec<String> = sessions.iter().map(|id| own(id)).collect();
                app::delete(&self.folders, &self.store, &self.agents, (&self.choices, &self.marks), &sessions)?
            }
            Deed::Lead { session, role } => app::set_lead(&held(&self.store), session, *role)?,
            Deed::AsksFirst { session } => messaging::set_always(&held(&self.store), session, false).map_err(text)?,
            Deed::GoOn { session } => app::goes_on(&self.agents, &held(&self.store), &own(session))?,
            Deed::Come { session, account, text: words, choice } => {
                let words = attached::unpack(&self.folders.data, &sender.id, words).map_err(text)?;
                come(&self.folders, session, true, Some((account.as_deref(), &words, choice)))?
            }
            Deed::Click { id, said } => {
                let all = messaging::approvals(&held(&self.store)).map_err(text)?;
                // Somebody answered it on another device.
                let Some(approval) = all.iter().find(|one| one.id == *id) else { return Ok(()) };
                self.starts.answer(approval, *said)?
            }
        }
        self.agents.wake();
        self.starts.team.tell();
        Ok(())
    }

    fn begin(&self, session: &str, text: &str, how: &How, sender: &Peer) -> Reply<String> {
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let (folders, agents) = (&self.folders, &self.agents);
        let id = match how {
            How::Fork { agent, at } => app::fork(folders, agents, known(agent)?, session, at.as_deref(), &text),
            How::Edit { at, choice } => app::edit(folders, agents, session, at, &text, choice),
            How::As { account, name, choice } => {
                let to = (account.as_deref(), &**name);
                app::go_on_as(folders, &self.store, agents, &own(session), to, &text, choice)
            }
        }?;
        Ok(id.trim_start_matches("session:").into())
    }

    fn moving(&self, session: &str, agent: &str, account: Option<&str>) -> Reply<(bool, bool)> {
        app::moving(&self.folders, &self.store, &own(session), known(agent)?, account)
    }

    fn commands(&self, agent: Option<&str>, at: &str) -> Reply<Vec<(String, String)>> {
        let all = match agent {
            Some(agent) => app::task_commands(&self.folders, known(agent)?, None, Path::new(at))?,
            None => app::commands(&self.folders, &self.agents, &own(at))?,
        };
        Ok(all.into_iter().map(|command| (command.name, command.about)).collect())
    }

    fn skill_files(&self, agent: Option<&str>, at: &str) -> Reply<Vec<String>> {
        let skills = match agent {
            Some(agent) => messaging::skills::found(&self.folders.places(), known(agent)?, Path::new(at)),
            None => app::session_skills(&self.folders, &self.agents, &own(at))?,
        };
        Ok(skills.into_iter().map(|skill| skill.name).collect())
    }

    fn skill(&self, agent: Option<&str>, at: &str, name: &str) -> Reply<Option<(String, String)>> {
        match agent {
            Some(agent) => app::task_skill(&self.folders, known(agent)?, Path::new(at), name),
            None => app::session_skill(&self.folders, &self.agents, &own(at), name),
        }
    }

    fn happened(&self, session: &str) -> Reply<Vec<serde_json::Value>> {
        app::happened(&held(&self.store), session)
    }

    fn models(&self, agent: &str, account: Option<&str>) -> Reply<Vec<Model>> {
        let agent = known(agent)?;
        let account = self.account(agent, account)?;
        messaging::task_models(&self.folders.homes(), agent, account.as_ref()).map_err(text)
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
        self.choices.modes(&self.folders, session)
    }

    fn choose(&self, session: &str, pick: Pick, on: bool, ago: u64, sender: &Peer) -> Reply<i64> {
        let sources = graph::sources(&held(&self.store).conn).map_err(app::text)?;
        let (agent, _) = sources.get(&own(session)).ok_or("that session is not on this computer")?;
        let pick = tidy(pick, Some(*agent)).ok_or("that cannot be chosen here")?;
        Ok(self.choices.pick(&self.folders, session, pick, on, ago, Some(&sender.id)))
    }

    fn mark(&self, mark: SessionMark, _sender: &Peer) -> Reply<i64> {
        if last_did(&held(&self.store), &mark.session).is_none() {
            return Err("that session is not on this computer".into());
        }
        // Only the person of another device sets a name or the archive there, and their provider hears it from here.
        let store = held(&self.store);
        let works = || crate::provider::works(&store, &self.agents, &format!("session:{}", mark.session));
        crate::provider::tell(&store, &self.folders.homes(), &mark.session, &mark.marked, works);
        Ok(self.marks.take(mark))
    }

    fn lead(&self, session: &str, by: &str, act: &Act, sender: &Peer) -> Reply<String> {
        let by = held(&self.store).theirs(&sender.id, by).map_err(text)?;
        crate::lead::act(&self.folders, &self.store, &self.agents, &by, session, act)
    }

    fn suggestions(&self, session: &str, open: &[String]) -> Reply<InConversation> {
        row(&held(&self.store), &own(session), ["session", "session"])?;
        self.starts.suggestions(session, open)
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

    fn shell(
        &self,
        session: &str,
        mark: &str,
        grid: Grid,
        out: Arc<Printed>,
        sender: &Peer,
    ) -> Reply<Box<dyn Program>> {
        let session = own(session);
        // The gate let only a session of its projects through, and the system keeps the terminal in its folder (ADR 0055, 0035).
        let only = held(&self.store).shared_with(&sender.id).projects().is_some();
        let folder = app::folder(&self.store, &session)?;
        let more = app::terminal_of(&held(&self.store), &self.folders.data, &session);
        let start = Start { folder: &folder, more, size: grid.into(), data: &self.folders.data, mark };
        let hold = if only { Hold::Held } else { Hold::Free };
        Ok(Box::new(start.far(out, hold).map_err(text)?))
    }

    fn handed(&self, computer: &str) -> BTreeMap<String, i64> {
        held(&self.store).handed_to(computer).unwrap_or_default()
    }

    fn live(&self) -> Live {
        const ENDED: &str = "SELECT max(ended) FROM turn_time WHERE owner = ?1 AND exact";
        // First, because an agent that answers in between would be in neither.
        let silent = self.agents.keeper.silent();
        let live = self.agents.keeper.live();
        let mut works = self.works.of(&self.store, live.keys());
        let store = held(&self.store);
        let paused = self.agents.paused(&store, &live).unwrap_or_default();
        let coming = messaging::coming(&store).unwrap_or_default();
        let pause = |id: &str| {
            paused.get(id).map(|pause| sync::Paused {
                why: pause.why.name().into(),
                until: pause.until,
                since: Some(pause.since),
                said: pause.said.clone(),
            })
        };
        let mut sessions: Vec<_> = live
            .into_iter()
            .map(|(id, session)| sync::LiveSession {
                paused: pause(&id),
                moves: session.moves && self.agents.moves(Agent::named(&session.agent)),
                does: works.remove(&id).unwrap_or_default(),
                helpers: self.agents.helpers(&session.session),
                ended: store.conn.query_row(ENDED, [&id], |r| r.get(0)).unwrap_or_default(),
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
            let (whose, copies) = self.of_sessions(&store).unwrap_or_default();
            *offer = Some(Offer {
                at: Instant::now(),
                change,
                what: Offered { folders, projects, agents, again, whose, copies, stuck, worktrees },
            });
        }
        let Offered { folders, projects, agents, again, whose, mut copies, mut stuck, worktrees } =
            offer.as_ref().map(|offer| offer.what.clone()).unwrap_or_default();
        let goes_on: Vec<String> = messaging::facts::FIRST
            .into_iter()
            .filter(|agent| self.agents.goes_on(*agent) == Some(Ok(true)))
            .map(|agent| agent.name().into())
            .collect();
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
        // VS Code copies only what is open, which changes without the graph.
        for open in &sessions {
            let Some(agent) =
                Agent::named(&open.agent).filter(|agent| messaging::facts::copies_there(*agent, true).is_none())
            else {
                continue;
            };
            let can = messaging::copies(&store, &self.folders.homes(), agent, &open.session, true).unwrap_or_default();
            if can && !copies.contains(&open.session) {
                copies.push(open.session.clone());
            }
        }
        // Whether VS Code wrote one, only its own device can see.
        if self.agents.goes_on(Agent::Copilot) == Some(Ok(false)) {
            let terminal = again.iter().filter(|one| one.agent == Agent::Copilot && !one.vscode);
            let terminal: Vec<_> = terminal.map(|one| one.session.clone()).collect();
            if !terminal.is_empty() {
                stuck.insert(messaging::facts::NO_COPILOT.into(), terminal);
            }
        }
        let again = again.into_iter().filter(|one| here(one.agent, one.vscode)).map(|one| one.session).collect();
        // An older AgentMind takes Claude Code and Codex from `agents` too, and would show them twice.
        let first = goes_on.iter().filter(|name| !agents.contains(name)).cloned();
        let others = starts.iter().filter(|agent| !messaging::facts::FIRST.contains(agent));
        let starts = first.chain(others.map(|agent| agent.name().into())).collect();
        let accounts = Accounts::read(&self.folders.data);
        let accounts = Agent::ALL.into_iter().map(|agent| (agent.name().into(), accounts.logins(agent)));
        let known =
            |(_, all): &(String, Vec<Login>)| all.len() > 1 || all.iter().any(|one| one.whose != Whose::NotAsked);
        let accounts = accounts.filter(known);
        let approvals = messaging::approvals(&store).unwrap_or_default().into_iter();
        let approvals = approvals.filter_map(|one| {
            let leads = if let messaging::Wants::Lead { student } = one.what { Some(student) } else { None };
            // The names of a start are still looked up.
            let known = leads.is_some() || one.plan.is_some();
            known.then_some(sync::Wants { id: one.id, session: one.session, leads, plan: one.plan, at: one.at })
        });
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
            goes_on,
            looks,
            chooses: true,
            switches: true,
            modes: true,
            leads: Some(store.own_leads().unwrap_or_default()),
            marks: self.marks.of_here(),
            suggests: true,
            coming: Some(coming),
            choices: Some(self.choices.of_here(|id| store.is_connected(id).unwrap_or(false))),
            wish_lists: store.wishes_at().ok(),
            takes_files: true,
            changes_files: true,
            copies_files: true,
            limits: agentmind::usage::limits(&store.conn).unwrap_or_default(),
            approvals: approvals.collect(),
            accounts: accounts.collect(),
            whose,
            copies,
            starts_alone: messaging::always(&store).unwrap_or_default().into_iter().collect(),
            began: began(&store),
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
            return messaging::answer_aside(
                &store,
                &homes,
                session,
                &question,
                Some(&sender.id),
                &self.folders.places(),
                &stop,
            );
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

    fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        let folder = app::folder(&self.store, &own(session))?;
        if folder.is_dir() { changes::files(&folder).map_err(text) } else { Err(app::GONE.into()) }
    }

    fn ignored(&self, session: &str, open: &[String]) -> Reply<Vec<String>> {
        changes::ignored(&app::folder(&self.store, &own(session))?, open).map_err(text)
    }

    fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        Ok(files::find_there(&app::folder(&self.store, &own(session))?, from, path))
    }

    fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        Ok(files::opened_there(&app::folder(&self.store, &own(session))?, path, known))
    }

    fn make_file(&self, session: &str, path: &str, folder: bool) -> Reply<()> {
        let at = app::folder(&self.store, &own(session))?;
        if folder { change::make_folder(&at, path) } else { change::make_file(&at, path) }
    }

    fn move_file(&self, session: &str, from: &str, to: &str) -> Reply<()> {
        change::move_file(&app::folder(&self.store, &own(session))?, from, to)
    }

    fn copy_file(&self, session: &str, from: &str, into: &str) -> Reply<String> {
        change::copy_file(&app::folder(&self.store, &own(session))?, from, into)
    }

    fn trash_file(&self, session: &str, path: &str) -> Reply<String> {
        change::trash(&app::folder(&self.store, &own(session))?, path).map(String::from)
    }

    fn count_files(&self, session: &str, path: &str) -> Reply<Counted> {
        change::count(&app::folder(&self.store, &own(session))?, path)
    }

    fn edit_file(&self, session: &str, path: &str) -> Reply<Edit> {
        change::edit_there(&app::folder(&self.store, &own(session))?, path)
    }

    fn save_file(&self, session: &str, path: &str, text: &str, stamp: Stamp) -> Reply<Saved> {
        change::save_there(&app::folder(&self.store, &own(session))?, path, text, stamp)
    }

    fn move_follow_up(&self, queued: &str, before: Option<&str>, sender: &Peer) -> Reply<()> {
        let id = |queued: &str| queued.parse().map_err(|_| "it does not know this follow-up".to_string());
        messaging::move_from(&held(&self.store), id(queued)?, before.map(id).transpose()?, &sender.id).map_err(text)
    }

    fn send_now(&self, queued: &str, sender: &Peer) -> Reply<()> {
        let id = queued.parse().map_err(|_| "it does not know this follow-up")?;
        // Its own connection, because the agent can be asked for its mode.
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        messaging::send_now_from(&store, &self.folders.homes(), id, &sender.id).map_err(text)?;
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

/// So many sessions, the newest, say more than what their agent alone tells: every device asks every few seconds.
const MOST_SESSIONS: i64 = 200;

type OfSessions = (BTreeMap<String, Option<String>>, Vec<String>);

impl Here {
    fn account(&self, agent: Agent, id: Option<&str>) -> Reply<Option<messaging::Account>> {
        messaging::accounts::chosen(&self.folders.data, agent, id).map_err(text)
    }

    /// `Live::whose` and `Live::copies`.
    fn of_sessions(&self, store: &Store) -> crate::error::Res<OfSessions> {
        let logins = accounts::by_session(&store.conn)?;
        let mut stmt = store.conn.prepare_cached("SELECT session, path FROM source ORDER BY modified DESC LIMIT ?1")?;
        let all = stmt.query_map([MOST_SESSIONS], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let all = all.collect::<Result<Vec<(String, String)>, _>>()?;
        let (mut whose, mut copies, homes) = (BTreeMap::new(), Vec::new(), self.folders.homes());
        for (session, path) in all {
            let agent = Agent::of_source(&path);
            if let Some(login) = logins.get(&session) {
                whose.insert(session.clone(), login.id.clone());
            }
            let alone = messaging::facts::copies_there(agent, false).is_some();
            if !alone && messaging::copies(store, &homes, agent, &session, false)? && !copies.contains(&session) {
                copies.push(session);
            }
        }
        Ok((whose, copies))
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

pub(crate) fn stop(folders: &Folders, session: &str, turn: &str) -> Reply<Stopped> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::stop(&store, &folders.homes(), session, turn).map_err(|e| clean(&app::text(e)))
}

/// `account` is as in `messaging::continue_here`, with its id.
pub(crate) fn come(
    folders: &Folders,
    session: &str,
    on: bool,
    account: Option<(Option<&str>, &str, &Choice)>,
) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    let to = match account {
        Some((id, ..)) => {
            let path = transcript(&store.conn, &own(session)).map_err(text)?.0;
            let path = path.ok_or("That session is not on this computer.")?;
            messaging::accounts::chosen(&folders.data, Agent::of_source(&path), id).map_err(text)?
        }
        None => None,
    };
    let words = account.map(|(_, words, _)| app::told_as(folders, &store, to.as_ref(), &own(session), words));
    let account = account.zip(words.as_deref()).map(|((.., choice), words)| (to.as_ref(), words, choice));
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
