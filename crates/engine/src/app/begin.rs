use super::queue::told_as;
use super::work::shown_path;
use super::{App, Choice, HERE, Mode, Model, Modes, Pick, Reply, hide, text, there};
use crate::agents::{Agents, Folders, bare};
use crate::graph::Agent;
use crate::team::give;
use agentmind::models::is_id;
use agentmind::steps;
use agentmind::store::{Store, held};
use agentmind::team::from_computer;
use agentmind_messaging::{self as messaging, facts::FIRST};
use agentmind_sync::{self as sync, Delivery, How, Near};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long another device may take to hear what was chosen here.
const HEARS: Duration = Duration::from_secs(3);

/// Two agents at once would change the same files.
pub const STILL_WORKS: &str = "This session still works in the folder. Stop it, or wait until it is done.";

impl App {
    /// Empty means that the agent decides. Takes a few seconds the first time, and 10 at most here. After it `modes`
    /// knows those of this agent too. `account` is one of that computer, and None for the usual one.
    pub fn models(&self, computer: &str, agent: Agent, account: Option<&str>) -> Reply<Vec<Model>> {
        let homes = self.folders.homes();
        let models = match computer {
            HERE => messaging::task_models(&homes, agent, self.account(agent, account)?.as_ref())
                .map_err(|e| hide(&text(e))),
            _ => self
                .team
                .ask(computer, async |team| team.models(computer, agent.name(), account).await)
                .map(their_models),
        };
        if !FIRST.contains(&agent) && models.is_ok() {
            let found = match computer {
                HERE => messaging::task_modes(&homes, agent).map_err(text),
                _ => self
                    .team
                    .ask(computer, async |team| team.task_modes(computer, agent.name()).await)
                    .map(|modes| their_modes(modes).all),
            };
            // No answer is not "none": what was known stays, or else what `start_modes` says.
            match found {
                Ok(found) => drop(held(&self.task_modes).insert((computer.into(), agent.name()), found)),
                Err(e) => eprintln!("agentmind: the modes of {} are not known: {}", agent.name(), hide(&e)),
            }
        }
        models
    }

    /// For `can_start`. Can take ten seconds.
    pub fn look_for(&self, agent: Agent) -> bool {
        let starts = messaging::can_start(&self.folders.homes(), agent);
        self.agents.note_start(agent, starts);
        starts
    }

    /// Empty also for a computer that takes no mode from here. Only looks at what is in memory, so the window's thread
    /// can call it.
    pub fn modes(&self, computer: &str, agent: Agent) -> Vec<Mode> {
        let takes = computer == HERE || self.team.one(computer).is_some_and(|near| near.live.modes);
        if !takes {
            return Vec::new();
        }
        let asked = held(&self.task_modes).get(&(computer.into(), agent.name())).cloned();
        asked.unwrap_or_else(|| messaging::start_modes(agent))
    }

    /// For an agent that is to go on with the work of a session, on the computer of that one. The error says why it
    /// cannot. `account` is as in `models`.
    pub fn next_models(&self, session: &str, agent: Agent, account: Option<&str>) -> Reply<Vec<Model>> {
        let Some((computer, _)) = self.elsewhere(session)? else { return self.models(HERE, agent, account) };
        self.team.ask(&computer, async |team| team.hands_over(&computer).await)?;
        self.models(&computer, agent, account)
    }

    /// The same as `modes`.
    pub fn next_modes(&self, session: &str, agent: Agent) -> Vec<Mode> {
        match (from_computer(session), self.on(session)) {
            (None, _) => self.modes(HERE, agent),
            (_, Some((computer, _))) => self.modes(&computer, agent),
            _ => Vec::new(),
        }
    }

    /// Only looks at what is in memory, like `modes`, and names Claude Code and Codex where nothing is known.
    pub fn can_start(&self, computer: &str, agent: Agent) -> bool {
        let starts: Vec<Agent> = match computer {
            HERE => self.agents.starts(),
            _ => self.team.one(computer).as_ref().map(starts_there).unwrap_or_default(),
        };
        starts.contains(&agent) || starts.is_empty() && FIRST.contains(&agent)
    }

    /// Why it surely cannot start there. None also where that is not known yet. Only looks at what is in memory, like
    /// `modes`.
    pub fn cannot_start(&self, computer: &str, agent: Agent) -> Option<String> {
        if computer == HERE {
            return self
                .agents
                .is_missing(agent)
                .then(|| format!("{} is not installed on this device.", agent.title()));
        }
        lacks(&self.team.one(computer)?, agent)
    }

    /// Can take half a minute.
    pub fn session_modes(&self, session: &str) -> Reply<Modes> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            // Else it answers for the mode from before the last choice here.
            let began = Instant::now();
            while self.choices.tells(&computer, &there) && began.elapsed() < HEARS {
                std::thread::sleep(Duration::from_millis(50));
            }
            let modes = self.team.ask(&computer, async |team| team.session_modes(&computer, &there).await)?;
            return Ok(their_modes(modes));
        }
        self.choices.modes(&self.folders, bare(session))
    }

    /// The error says why it keeps its own. Can take ten seconds.
    pub fn session_models(&self, session: &str) -> Reply<Vec<Model>> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            return Ok(their_models(
                self.team.ask(&computer, async |team| team.session_models(&computer, &there).await)?,
            ));
        }
        crate::team::session_models(&self.folders, bare(session))
    }

    /// What is chosen for the next message of a session, on whichever device that was. None when only this window knows it: the
    /// device of the session is offline or has an older AgentMind. Only looks at what is in memory, like `modes`.
    pub fn picks(&self, session: &str) -> Option<Vec<Pick>> {
        let near = self.team.near();
        if from_computer(session).is_none() {
            let connected = |id: &str| near.iter().any(|near| near.peer.id == id);
            return self.choices.here(bare(session), connected);
        }
        let (computer, there) = self.on(session)?;
        self.choices.there(near.iter().find(|near| near.peer.id == computer)?, &there)
    }

    /// The device with the session hears it when it is online. Only changes what is in memory.
    pub fn pick(&self, session: &str, pick: Pick, on: bool) {
        if from_computer(session).is_none() {
            let session = bare(session);
            self.choices.pick(&self.folders, session, pick, on, 0, None);
        } else if let Some((computer, there)) = self.on(session) {
            self.choices.choose_there(&computer, &there, pick, on);
        }
    }

    /// Like `elsewhere`, from what is in memory.
    pub(super) fn on(&self, session: &str) -> Option<(String, String)> {
        let computer = held(&self.numbers).get(&from_computer(session)?).cloned()?;
        Some((computer, session.split_once('/')?.1.into()))
    }

    /// Can take half a minute: the agent has to start before it says which session it is. `account` is as in `models`.
    pub fn start_task(
        &self,
        computer: &str,
        agent: Agent,
        account: Option<&str>,
        folder: &str,
        task: &str,
        choice: &Choice,
    ) -> Reply<String> {
        if computer != HERE {
            return self.start_there([computer, folder, task], async |team, id, task| {
                team.new_task(computer, id, (agent.name(), account), folder, task, choice).await
            });
        }
        // Any folder, because the person at this computer chose it.
        let (folder, account) = (there(folder)?, self.account(agent, account)?);
        let task = &super::queue::told_task(&self.folders, agent, account.as_ref(), folder, task);
        // The reason can repeat what the agent printed.
        self.agents.start_in(&self.folders, agent, account.as_ref(), folder, task, choice).map_err(|e| hide(&text(e)))
    }

    /// In the folder of the session and on its computer. Returns the new session. `task` has what `hand_over` says. Can
    /// take as long as `start_task`. `account` is as in `models`.
    pub fn go_on_with(
        &self,
        session: &str,
        agent: Agent,
        account: Option<&str>,
        task: &str,
        choice: &Choice,
    ) -> Reply<String> {
        let Some((computer, there)) = self.elsewhere(session)? else {
            // The window can be a moment behind.
            if self.agents.keeper.open(session).is_some_and(|open| open.works()) {
                return Err(STILL_WORKS.into());
            }
            let folder = super::folder(&self.graph()?.main, session)?;
            return self.start_task(HERE, agent, account, &folder.to_string_lossy(), task, choice);
        };
        self.start_there([&computer, &there, task], async |team, id, task| {
            team.go_on(&computer, id, &there, (agent.name(), account), task, choice).await
        })
    }

    /// `to` is the computer, the place there and the task.
    fn start_there(
        &self,
        to: [&str; 3],
        start: impl AsyncFnOnce(&sync::Team, &str, &str) -> sync::Res<String>,
    ) -> Reply<String> {
        let [computer, _, task] = to;
        self.can_go(computer, task)?;
        let session = self.team.send(to, async |team, id| {
            let given = give(team, &self.folders.data, computer, task).await;
            let task = given.map_err(|not_given| match not_given {
                Delivery::Refused(why) => sync::Error::Told(why),
                // An earlier try may have started it, so the next one has to be the same request.
                _ => sync::Error::Unsure("The files of this task did not arrive.".into()),
            })?;
            start(team, id, &task).await
        })?;
        self.graph()?.store().theirs(computer, &session).map_err(text)
    }

    /// The new session knows this one up to and with the message `at`, or all of it. It begins on the device of this one.
    pub fn fork(&self, agent: Agent, session: &str, at: Option<&str>, task: &str) -> Reply<String> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            let how = How::Fork { agent: agent.name().into(), at: at.map(String::from) };
            return self.begin_there(&computer, &there, task, how);
        }
        fork(&self.folders, &self.agents, agent, bare(session), at, task)
    }

    pub(super) fn begin_there(&self, computer: &str, session: &str, words: &str, how: How) -> Reply<String> {
        self.start_there([computer, session, words], async |team, id, words| {
            team.begin(computer, id, session, words, how).await
        })
    }

    /// That message of the person, its answer and all later ones are gone from the session. Returns the id of the
    /// session in which it goes on, which may be a new one.
    pub fn edit(&self, session: &str, at: &str, text: &str, choice: &Choice) -> Reply<String> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            return self.begin_there(&computer, &there, text, How::Edit { at: at.into(), choice: choice.clone() });
        }
        edit(&self.folders, &self.agents, bare(session), at, text, choice)
    }

    /// Why the messages of this session cannot be edited now. None: they can.
    pub fn keeps_messages(&self, session: &str) -> Option<&'static str> {
        let Ok(graph) = self.graph() else { return NOT_HERE };
        let store = graph.store();
        let Ok(owner) = store.owner(session) else { return NOT_HERE };
        let Some((computer, ..)) = owner else { return keeps_messages(&store, &self.agents, session) };
        if self.does_all(&computer).is_err() {
            return Some("On another device");
        }
        // Whether it works, its own device looks when it comes to that.
        let agent = store.agent_of(session).ok().flatten();
        agent.map_or(Some("Only at its own device"), messaging::facts::keeps_messages_there)
    }
}

const NOT_HERE: Option<&str> = Some("Its transcript is not on this computer");

/// `session` is one of this device, with `session:`.
fn keeps_messages(store: &Store, agents: &Agents, session: &str) -> Option<&'static str> {
    let Ok((Some(path), false)) = steps::transcript(&store.conn, session) else { return NOT_HERE };
    let open = agents.keeper.open(session);
    messaging::facts::keeps_messages(&path, open.is_some())
        .or_else(|| open.is_some_and(|open| open.works()).then_some("While it works"))
}

/// `session` is the agent's own id of one of this device, here and below.
pub(crate) fn fork(
    folders: &Folders,
    agents: &Agents,
    agent: Agent,
    session: &str,
    at: Option<&str>,
    task: &str,
) -> Reply<String> {
    let (store, homes) = (Store::open(&folders.graph()).map_err(text)?, folders.homes());
    let task = &told_copy(folders, &store, session, task);
    let id = match at {
        Some(at) => messaging::fork_at(&store, &homes, session, at, task),
        None => messaging::fork(&store, &homes, agent, session, task),
    };
    let id = id.map_err(|e| hide(&text(e)))?;
    agents.started(folders, &id);
    Ok(format!("session:{id}"))
}

pub(crate) fn edit(
    folders: &Folders,
    agents: &Agents,
    session: &str,
    at: &str,
    words: &str,
    choice: &Choice,
) -> Reply<String> {
    let store = Store::open(&folders.graph()).map_err(text)?;
    if let Some(why) = keeps_messages(&store, agents, &format!("session:{session}")) {
        return Err(format!("This message cannot be changed. {why}."));
    }
    let words = &told_copy(folders, &store, session, words);
    let id = messaging::edit(&store, &folders.homes(), session, at, words, choice);
    let id = id.map_err(|e| hide(&text(e)))?;
    agents.started(folders, &id);
    Ok(format!("session:{id}"))
}

/// The copy works in the folder and with the account of its session.
pub(super) fn told_copy(folders: &Folders, store: &Store, session: &str, words: &str) -> String {
    let session = format!("session:{session}");
    let path = steps::transcript(&store.conn, &session).ok().and_then(|found| found.0).unwrap_or_default();
    let account = messaging::accounts::of(&folders.data, Path::new(&path)).ok().flatten();
    told_as(folders, store, account.as_ref(), &session, words)
}

pub(super) fn starts_there(near: &Near) -> Vec<Agent> {
    let first = near.live.agents.iter().filter(|name| FIRST.iter().any(|agent| agent.name() == *name));
    first.chain(&near.live.starts).filter_map(|name| Agent::named(name)).collect()
}

/// For `cannot_start`.
pub(super) fn lacks(near: &Near, agent: Agent) -> Option<String> {
    let (live, who, there) = (&near.live, agent.title(), &near.peer.name);
    let names = |all: &[String]| all.iter().any(|name| name == agent.name());
    // It has said nothing yet, or has not asked this agent.
    let unknown = !near.link.online() || live.version.is_empty() || names(&live.looks);
    if unknown || starts_there(near).contains(&agent) {
        return None;
    }
    Some(match FIRST.contains(&agent) {
        true if names(&live.goes_on) => format!(
            "{who} starts on {there} only after a session there. A newer AgentMind on {there} starts it at once."
        ),
        true => format!("{who} is missing or too old on {there}."),
        false => format!("{who} is not installed on {there}."),
    })
}

pub(crate) fn their_modes(modes: Modes) -> Modes {
    modes.from_there(|text| shown_path(text.trim()).chars().take(100).collect())
}

/// From another computer, so the names are only shown, and the ids are checked.
pub(crate) fn their_models(models: Vec<Model>) -> Vec<Model> {
    let short = |name: &str| shown_path(name.trim()).chars().take(100).collect::<String>();
    let models = models.into_iter().filter(|model| is_id(&model.id)).take(200);
    let model = |mut model: Model| {
        model.name = Some(short(&model.name)).filter(|name| !name.is_empty()).unwrap_or_else(|| model.id.clone());
        model.efforts.retain(|effort| is_id(effort));
        model.efforts.truncate(20);
        model.effort = model.effort.filter(|effort| model.efforts.contains(effort));
        model
    };
    models.map(model).collect()
}
