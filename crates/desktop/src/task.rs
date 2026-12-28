use crate::app::{Choice, Computer, GOES_ON, HERE, MAX_BYTES, Model, Reply, is_surely, is_used, same};
use crate::graph::{Agent, Folder, Session};
use crate::words::{self, Notice, Step};
pub use agentmind_engine::NO_PROJECT;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Stands for a folder that is made when the task starts. No folder has this path.
pub const ALONE: &str = "no project";

pub fn or_none(mut folders: Vec<Folder>) -> Vec<Folder> {
    folders.insert(0, Folder { project: NO_PROJECT.into(), path: ALONE.into() });
    folders
}

/// Where the last task on this computer ran, if that can still be told apart. A single project needs no choice, nor does a
/// computer without any. Otherwise nothing: a task must not start in a project that nobody chose.
pub fn recall<'a>(folders: &'a [Folder], last: Option<&(String, String)>) -> Option<&'a Folder> {
    let same = last.and_then(|(project, path)| {
        let named = || folders.iter().filter(|f| f.project == *project);
        let at = |path: &str| folders.iter().find(|f| f.path == path);
        let none = || at(ALONE).filter(|_| project == NO_PROJECT);
        named().find(|f| f.path == *path).or_else(|| at(path)).or_else(none).or_else(|| only(named()))
    });
    same.or_else(|| only(folders.iter().filter(|f| f.path != ALONE))).or_else(|| only(folders.iter()))
}

pub fn with_opened(mut folders: Vec<Folder>, opened: &[Folder]) -> Vec<Folder> {
    for new in opened {
        if folders.iter().all(|known| known.path != new.path) {
            folders.push(new.clone());
        }
    }
    folders
}

fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

/// Only where that is certain to work, and on this computer.
pub fn forks(session: &Session) -> bool {
    session.computer.is_none() && session.copies
}

/// In the order of the menu. Which of them can on one computer, `App::can_start` says.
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

/// Those that can go on with its work, on its own computer. `installed` are those of this one.
pub fn next_agents(session: &Session, installed: &[Agent]) -> Vec<Agent> {
    let there = match (&session.computer, &session.folder) {
        (Some(_), _) => &session.others,
        (None, Some(_)) => installed,
        (None, None) => return Vec::new(),
    };
    STARTS.into_iter().filter(|agent| there.contains(agent) && Some(*agent) != session.agent).collect()
}

/// For a session of this computer: the one that the person chose last comes first.
pub fn next_agent(session: &Session, installed: &[Agent], last: &str) -> Option<Agent> {
    let others = if session.computer.is_none() { next_agents(session, installed) } else { Vec::new() };
    others.iter().find(|agent| agent.name() == last).or(others.first()).copied()
}

/// `held` is what the box had. `before` is the name of the one that stood there: when nothing was written to it, the
/// new one takes its place.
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

/// None also for an empty box, which speaks for itself.
pub fn obstacle(computer: &Computer, folders: &Reply<Vec<Folder>>, chosen: bool, task: &str) -> Option<String> {
    let here = computer.id == HERE;
    Some(match folders {
        Err(why) if here => format!("The projects cannot be read. {why}"),
        Err(why) => why.clone(),
        Ok(folders) if folders.is_empty() => {
            format!("No project on {} yet. A folder appears here once an agent has worked in it there.", computer.name)
        }
        _ if too_long(task).is_some() => return too_long(task),
        _ if !chosen && !task.trim().is_empty() => "Choose a project first.".into(),
        _ => return None,
    })
}

/// None leaves it to the agent.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub model: Option<Model>,
    pub effort: Option<String>,
}

impl Picked {
    /// Until the models are read, it stands as it is.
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

    /// Why a session cannot go on with it. `list` are the models that it can have now, or why it keeps its own.
    pub fn unusable(&self, list: &Reply<Vec<Model>>) -> Option<Notice> {
        let own = self.model.as_ref()?;
        let name = words::model(&own.name);
        let (short, why) = match list.as_ref().map(|all| all.iter().find(|model| model.id == own.id)) {
            Err(why) => (format!("{name} cannot be used now"), words::plainly(why)),
            Ok(None) => (format!("{name} is not offered now"), "Choose another model or keep the one it has.".into()),
            Ok(Some(model)) => {
                let effort = self.effort.as_ref().filter(|effort| !model.efforts.contains(effort))?;
                let short = format!("{name} does not offer {} now", words::effort(effort));
                (short, "Choose another effort or keep the model it has.".into())
            }
        };
        Some(Notice { whole: format!("{short}. {why}"), short, step: Some(Step::OwnModel) })
    }

    pub fn choice(&self) -> Choice {
        Choice { model: self.model.as_ref().map(|model| model.id.clone()), effort: self.effort.clone(), mode: None }
    }

    pub fn is_in(&self, model: Option<&str>, effort: Option<&str>) -> bool {
        self.model.as_ref().is_some_and(|own| is_used(own, self.effort.as_deref(), model, effort))
    }
}

/// What a new session of the same agent works with, when nothing else was chosen: the same as this one. The error says what
/// its account does not have.
pub fn as_before(session: &Session, picked: Picked, models: Vec<Model>) -> Reply<Picked> {
    let was = session.model.as_deref().unwrap_or_default();
    let picked = match picked.model {
        None if was.is_empty() || models.is_empty() => return Ok(picked),
        None => works_with(session, &models),
        Some(_) => picked,
    };
    if picked.model.is_none() {
        return Err(format!("{} is not offered now. Choose another model.", words::model(was)));
    }
    picked.unusable(&Ok(models)).map_or(Ok(picked), |notice| Err(notice.whole))
}

/// Whether a text with this choice can go into the running turn. A mode counts from the next turn on, and Codex keeps the
/// model of the turn too.
pub fn joins(session: &Session, choice: &Choice) -> bool {
    *choice == Choice::default()
        || choice.mode.is_none() && matches!(session.agent, Some(Agent::Claude | Agent::OpenCode))
}

pub fn works_with(session: &Session, models: &[Model]) -> Picked {
    let name = session.model.as_deref().unwrap_or_default();
    let find = |is: &dyn Fn(&Model) -> bool| models.iter().find(|model| is(model));
    let model = find(&|model| is_surely(model, session.model_id.as_deref()))
        .or_else(|| find(&|model| model.name == name))
        .or_else(|| find(&|model| same(&model.name, name)));
    Picked { model: model.cloned(), effort: session.effort.clone() }
}

/// Weakest first. An agent can list them in any order.
pub fn strengths(model: &Model) -> Vec<String> {
    const KNOWN: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    let rank = |effort: &String| KNOWN.iter().position(|known| known == effort);
    let mut all = model.efforts.clone();
    if all.iter().all(|effort| rank(effort).is_some()) {
        all.sort_by_key(rank);
    }
    all
}

/// What a menu shows at once, and the rest: those of which there is a newer one, and what is beyond six.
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
