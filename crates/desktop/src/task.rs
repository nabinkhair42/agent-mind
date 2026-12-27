//! What a new task needs before it can start.

use crate::app::{Choice, Computer, GOES_ON, HERE, MAX_BYTES, Model, Reply};
use crate::graph::{Agent, Folder, Session, State};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Where the last task on this computer ran, if that can still be told apart. A single project needs no choice.
/// Otherwise nothing: a task must not start in a project that nobody chose.
pub fn recall<'a>(folders: &'a [Folder], last: Option<&(String, String)>) -> Option<&'a Folder> {
    let same = last.and_then(|(project, path)| {
        let named = || folders.iter().filter(|f| f.project == *project);
        named().find(|f| f.path == *path).or_else(|| folders.iter().find(|f| f.path == *path)).or_else(|| only(named()))
    });
    same.or_else(|| only(folders.iter()))
}

/// The projects, and the folders that the person opened for a task, until an agent has worked in them.
pub fn with_opened(mut folders: Vec<Folder>, opened: &[Folder]) -> Vec<Folder> {
    let new: Vec<_> = opened.iter().filter(|new| folders.iter().all(|known| known.path != new.path)).cloned().collect();
    folders.extend(new);
    folders
}

fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

/// Whether a new session can go on from this one: where that is certain to work, and on this computer.
pub fn forks(session: &Session) -> bool {
    session.computer.is_none() && can_fork(session)
}

/// The same on the session's own computer.
pub fn can_fork(session: &Session) -> bool {
    match session.agent {
        Some(Agent::Claude | Agent::Codex) => true,
        // Its background server makes the copy, and an open session shows that it runs.
        Some(Agent::OpenCode) => session.state != State::Finished,
        _ => session.copies,
    }
}

/// The agents that AgentMind can start a task with, in the order of the menu. Which of them can on one computer, `App::can_start`
/// says.
pub const STARTS: [Agent; 8] = [
    Agent::Claude,
    Agent::Codex,
    Agent::OpenCode,
    Agent::Cursor,
    Agent::Antigravity,
    Agent::Kiro,
    Agent::Grok,
    Agent::Copilot,
];

/// The other agents that can go on with the work of a session, on its own computer. `installed` are those of this one.
pub fn next_agents(session: &Session, installed: &[Agent]) -> Vec<Agent> {
    let there = match (&session.computer, &session.folder) {
        (Some(_), _) => &session.others,
        (None, Some(_)) => installed,
        (None, None) => return Vec::new(),
    };
    STARTS.into_iter().filter(|agent| there.contains(agent) && Some(*agent) != session.agent).collect()
}

/// One of them for a session of this computer: the one that the person chose last comes first.
pub fn next_agent(session: &Session, installed: &[Agent], last: &str) -> Option<Agent> {
    let others = if session.computer.is_none() { next_agents(session, installed) } else { Vec::new() };
    others.iter().find(|agent| agent.name() == last).or(others.first()).copied()
}

/// The words with which a task goes on with the session of this `name`, and what the box held below them. `before` is the
/// name of the one that stood there: when nothing was written to it, the new one takes its place.
pub fn go_on_with(name: &str, held: &str, before: Option<&str>) -> String {
    let words = |name: &str| format!("{GOES_ON}{name}");
    let held = held.trim();
    if held.is_empty() || [Some(name), before].into_iter().flatten().any(|name| held == words(name)) {
        return words(name) + " ";
    }
    if held.starts_with(&words(name)) { held.into() } else { format!("{} \n\n{held}", words(name)) }
}

/// A session, up to and with one of its messages by the agent's own id, or all of it.
#[derive(Clone)]
pub struct Source {
    pub session: Arc<Session>,
    pub at: Option<String>,
}

/// What the next task goes on from. None for a plain task.
#[derive(Default)]
pub struct Origin {
    pub now: Option<Source>,
    /// Chosen while a task starts, which keeps its own until that has ended.
    pub next: Option<Source>,
}

impl Origin {
    /// Says whether the page is about something else now.
    pub fn choose(&mut self, from: Option<Source>, starting: bool) -> bool {
        if starting {
            self.next = from;
            return false;
        }
        let was = std::mem::replace(&mut self.now, from);
        was.is_some() || self.now.is_some()
    }

    /// After a start that failed, the same task is still to be sent, unless a fork was chosen meanwhile.
    pub fn ended(&mut self, runs: bool) {
        let next = self.next.take();
        if runs || next.is_some() {
            self.now = next;
        }
    }
}

pub fn too_long(task: &str) -> Option<String> {
    (task.len() > MAX_BYTES).then(|| "This is too long. Keep it under 30,000 characters.".into())
}

/// Why a task cannot start now, in words. None also for an empty box, which speaks for itself.
pub fn obstacle(computer: &Computer, folders: &Reply<Vec<Folder>>, chosen: bool, task: &str) -> Option<String> {
    let here = computer.id == HERE;
    Some(match folders {
        Err(why) if here => format!("The projects cannot be read. {why}"),
        Err(why) => why.clone(),
        Ok(folders) if folders.is_empty() && here => "Choose a folder to start in.".into(),
        Ok(folders) if folders.is_empty() => {
            format!("No project on {} yet. A folder appears here once an agent has worked in it there.", computer.name)
        }
        _ if too_long(task).is_some() => return too_long(task),
        _ if !chosen && !task.trim().is_empty() => "Choose a project first.".into(),
        _ => return None,
    })
}

/// The model and the effort that the person chose for an agent. None leaves it to the agent.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub model: Option<Model>,
    pub effort: Option<String>,
}

impl Picked {
    /// What is left of it with the models that there are now. Until they are read, it stands as it is.
    pub fn among(&self, list: Option<&Reply<Vec<Model>>>) -> Self {
        let models = match list {
            None => return self.clone(),
            Some(list) => list.as_deref().unwrap_or_default(),
        };
        let model = self.model.as_ref().and_then(|was| models.iter().find(|now| now.id == was.id)).cloned();
        let effort =
            self.effort.clone().filter(|effort| model.as_ref().is_some_and(|model| model.efforts.contains(effort)));
        Self { model, effort }
    }

    pub fn choice(&self) -> Choice {
        Choice { model: self.model.as_ref().map(|model| model.id.clone()), effort: self.effort.clone(), mode: None }
    }

    /// Whether a session works with this already, as its own record says it. That can add to the name of the model how much
    /// it reads, and not every agent writes the effort down.
    pub fn is_in(&self, model: Option<&str>, effort: Option<&str>) -> bool {
        self.model.as_ref().zip(model).is_some_and(|(own, model)| same(&own.name, model))
            && (effort.is_none() || self.effort.is_none() || self.effort.as_deref() == effort)
    }
}

/// Whether two names mean one model: they can differ in what stands in brackets behind them.
fn same(one: &str, other: &str) -> bool {
    let bare = |name: &str| {
        name.split([' ', '(', '['])
            .filter(|word| !word.is_empty() && !word.ends_with([')', ']']))
            .map(String::from)
            .collect::<Vec<_>>()
    };
    bare(one) == bare(other)
}

/// What a session works with, among the models that it can go on with.
pub fn works_with(session: &Session, models: &[Model]) -> Picked {
    let name = session.model.as_deref().unwrap_or_default();
    let model =
        models.iter().find(|model| model.name == name).or_else(|| models.iter().find(|model| same(&model.name, name)));
    Picked { model: model.cloned(), effort: session.effort.clone() }
}

/// The strengths of a model, weakest first. An agent can list them in any order.
pub fn strengths(model: &Model) -> Vec<String> {
    const KNOWN: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    let rank = |effort: &String| KNOWN.iter().position(|known| known == effort);
    let mut all = model.efforts.clone();
    if all.iter().all(|effort| rank(effort).is_some()) {
        all.sort_by_key(rank);
    }
    all
}

/// The models that a menu shows at once, and the rest: those of which there is a newer one, and what is beyond six.
pub fn main_models(all: &[Model]) -> (Vec<&Model>, Vec<&Model>) {
    const MAIN: usize = 6;
    if all.len() <= MAIN {
        return (all.iter().collect(), Vec::new());
    }
    // "GPT 6.3 Astra" is the "GPT Astra" of version 6.3.
    let parts = |model: &Model| {
        let (numbers, words): (Vec<String>, Vec<String>) = crate::words::model(&model.name)
            .split(' ')
            .map(String::from)
            .partition(|word| word.starts_with(|c: char| c.is_ascii_digit()));
        let version: Vec<u32> =
            numbers.iter().flat_map(|number| number.split('.')).filter_map(|part| part.parse().ok()).collect();
        (words, version)
    };
    let known: Vec<_> = all.iter().map(parts).collect();
    let older = |ix: usize| known.iter().any(|(words, version)| *words == known[ix].0 && *version > known[ix].1);
    let (old, mut main): (Vec<_>, Vec<_>) = (0..all.len()).partition(|ix| older(*ix));
    let mut more = main.split_off(main.len().min(MAIN));
    more.extend(old);
    let models = |list: Vec<usize>| list.into_iter().map(|ix| &all[ix]).collect();
    (models(main), models(more))
}

#[cfg(test)]
mod tests;
