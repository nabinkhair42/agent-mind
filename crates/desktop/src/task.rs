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

/// The other agents that can go on with the work of a session of this computer, of those that are installed.
pub fn next_agents(session: &Session, installed: &[Agent]) -> Vec<Agent> {
    let can = session.folder.is_some() && session.computer.is_none();
    installed.iter().copied().filter(|agent| can && Some(*agent) != session.agent).collect()
}

/// One of them: the one that the person chose last comes first.
pub fn next_agent(session: &Session, installed: &[Agent], last: &str) -> Option<Agent> {
    let others = next_agents(session, installed);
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
mod tests {
    use super::*;

    #[test]
    fn a_choice_that_is_gone_falls_back_to_the_agent() {
        let model = |id: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            effort: None,
        };
        let models = [model("big", &["low", "high", "max"]), model("small", &["low", "high"])];
        let pick = |id: &str, effort: &str| Picked { model: Some(model(id, &[])), effort: Some(effort.into()) };
        let left = |picked: &Picked, list: Option<Reply<Vec<Model>>>| {
            let left = picked.among(list.as_ref());
            (left.model.map(|m| m.id), left.effort)
        };
        let all = || Some(Ok(models.to_vec()));
        assert_eq!(left(&pick("big", "max"), all()), (Some("big".into()), Some("max".into())));
        assert_eq!(left(&pick("small", "max"), all()), (Some("small".into()), None));
        assert_eq!(left(&pick("gone", "high"), all()), (None, None), "an effort belongs to its model");
        assert_eq!(left(&pick("big", "max"), None), (Some("big".into()), Some("max".into())), "not read yet");
        assert_eq!(
            [left(&pick("big", "max"), Some(Err("Offline".into()))), left(&pick("big", "max"), Some(Ok(vec![])))],
            [(None, None), (None, None)]
        );
    }

    #[test]
    fn the_newest_models_come_first_and_the_strengths_begin_with_the_weakest() {
        let model = |name: &str| Model { id: name.into(), name: name.into(), ..Model::default() };
        let all = ["GPT 6.3 Astra", "GPT 6 Sol", "GPT 6.2 Astra", "One", "Two", "Three", "Four", "Five"].map(model);
        let names = |models: Vec<&Model>| models.into_iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let (main, more) = main_models(&all);
        assert_eq!(
            (names(main), names(more)),
            (
                ["GPT 6.3 Astra", "GPT 6 Sol", "One", "Two", "Three", "Four"].map(String::from).into(),
                ["Five", "GPT 6.2 Astra"].map(String::from).into()
            )
        );
        assert_eq!(main_models(&all[..6]).0.len(), 6);
        let all = ["Claude Opus 5.5", "Opus 5.4", "1", "2", "3", "4", "5"].map(model);
        assert!(names(main_models(&all).1).contains(&"Opus 5.4".into()), "with or without the company's name");
        let with = |efforts: &[&str]| {
            strengths(&Model { efforts: efforts.iter().map(|e| e.to_string()).collect(), ..Model::default() })
        };
        assert_eq!(with(&["xhigh", "low", "max", "high"]), ["low", "high", "xhigh", "max"]);
        assert_eq!(
            with(&["thinking", "low"]),
            ["thinking", "low"],
            "one that nobody knows stays where its agent has it"
        );
    }

    #[test]
    fn a_record_names_the_same_model_in_its_own_way() {
        let picked = |name: &str, effort: Option<&str>| Picked {
            model: Some(Model { name: name.into(), ..Model::default() }),
            effort: effort.map(String::from),
        };
        assert!(picked("Claude Opus 5.5 [1m]", Some("high")).is_in(Some("Claude Opus 5.5"), None));
        assert!(picked("GLM 6 (near)", None).is_in(Some("GLM 6"), Some("high")));
        assert!(
            !picked("GPT 6", None).is_in(Some("GPT 6 Sol"), None)
                && !picked("GPT 6", Some("low")).is_in(Some("GPT 6"), Some("high"))
        );
        assert!(!picked("GPT 6", None).is_in(None, None));
    }

    fn folder(project: &str, path: &str) -> Folder {
        Folder { project: project.into(), path: path.into() }
    }

    #[test]
    fn the_last_project_comes_back_and_no_other_is_guessed() {
        let all = [folder("shop", "/a/shop"), folder("api", "/a/api"), folder("shop", "/b/shop")];
        let recall = |folders, project: &str, path: &str| {
            recall(folders, Some(&(project.into(), path.into()))).map(|f| f.path.clone())
        };
        assert_eq!(recall(&all, "shop", "/b/shop").as_deref(), Some("/b/shop"));
        assert_eq!(recall(&all, "api", "/moved/api").as_deref(), Some("/a/api"));
        assert_eq!(recall(&all, "shop", "/moved/shop"), None, "two have this name");
        assert_eq!(recall(&all, "gone", "/a/gone"), None);
        assert_eq!(recall(&all, "other name", "/a/api").as_deref(), Some("/a/api"));
        assert_eq!(super::recall(&all, None), None);
        assert_eq!(super::recall(&all[..1], None), Some(&all[0]));
    }

    #[test]
    fn an_opened_folder_stands_once_and_can_be_recalled() {
        let (all, opened) = (vec![folder("shop", "/a/shop")], [folder("shop", "/a/shop"), folder("new", "/a/new")]);
        let both = with_opened(all, &opened);
        assert_eq!(both, [folder("shop", "/a/shop"), folder("new", "/a/new")]);
        assert_eq!(recall(&both, Some(&("new".into(), "/a/new".into()))), Some(&both[1]));
    }

    #[test]
    fn only_what_is_certain_to_work_can_be_forked() {
        let with = |agent, state| Session { agent, ..crate::kept::tests::session("a", 1, state) };
        assert!(forks(&with(Some(Agent::Claude), State::Finished)) && forks(&with(Some(Agent::Codex), State::Working)));
        assert!(
            forks(&with(Some(Agent::OpenCode), State::Ready)) && !forks(&with(Some(Agent::OpenCode), State::Finished))
        );
        assert!(
            [
                Some(Agent::Copilot),
                Some(Agent::Antigravity),
                Some(Agent::Kiro),
                Some(Agent::Cursor),
                Some(Agent::Grok),
                None
            ]
            .into_iter()
            .all(|agent| !forks(&with(agent, State::Ready)))
        );
        assert!(!forks(&Session { computer: Some("Studio".into()), ..with(Some(Agent::Claude), State::Ready) }));
    }

    #[test]
    fn another_installed_agent_goes_on_with_a_session_of_this_computer() {
        let of = |agent| Session {
            agent: Some(agent),
            folder: Some("/a/shop".into()),
            ..crate::kept::tests::session("a", 1, State::Finished)
        };
        let (claude, open_code) = (of(Agent::Claude), of(Agent::OpenCode));
        assert_eq!(next_agent(&claude, &STARTS, "claude"), Some(Agent::Codex));
        assert_eq!(next_agent(&claude, &[Agent::Claude], ""), None, "no other one is installed");
        assert_eq!(
            [next_agent(&open_code, &STARTS, "codex"), next_agent(&open_code, &STARTS, "")],
            [Some(Agent::Codex), Some(Agent::Claude)]
        );
        assert_eq!(next_agent(&Session { computer: Some("Studio".into()), ..claude.clone() }, &STARTS, ""), None);
        assert_eq!(next_agent(&Session { folder: None, ..claude }, &STARTS, ""), None);
    }

    #[test]
    fn going_on_with_a_session_keeps_what_was_written() {
        let one = go_on_with("@One", "", None);
        assert_eq!(one, "Continue the work of @One ");
        assert_eq!(go_on_with("@One", &one, Some("@One")), one, "asked twice");
        assert_eq!(go_on_with("@Two", &one, Some("@One")), "Continue the work of @Two ");
        assert_eq!(
            go_on_with("@One", "Continue the work of @One but faster", Some("@One")),
            "Continue the work of @One but faster"
        );
        assert_eq!(go_on_with("@Two", "Fix the cart", None), "Continue the work of @Two \n\nFix the cart");
    }

    #[test]
    fn a_fork_waits_for_the_task_that_starts_and_new_task_makes_it_plain() {
        let fork = |id| Some(Source { session: Arc::new(crate::kept::tests::session(id, 1, State::Ready)), at: None });
        let id = |origin: &Origin| origin.now.as_ref().map(|from| from.session.id.clone());
        for runs in [true, false] {
            let mut origin = Origin::default();
            assert!(origin.choose(fork("a"), false));
            assert!(
                !origin.choose(fork("b"), true) && id(&origin).unwrap() == "a",
                "the one that starts keeps its own"
            );
            origin.ended(runs);
            assert_eq!(id(&origin).unwrap(), "b");
        }
        let mut origin = Origin::default();
        origin.choose(fork("a"), false);
        origin.ended(false);
        assert_eq!(id(&origin).unwrap(), "a", "still to be sent again");
        assert!(origin.choose(None, false) && origin.now.is_none());
        assert!(!origin.choose(None, false), "a plain task that failed keeps its reason");
        origin.choose(fork("a"), true);
        origin.choose(None, true);
        origin.ended(true);
        assert!(origin.now.is_none());
    }

    #[test]
    fn what_is_in_the_way_is_said_and_an_empty_box_is_not() {
        let at = |id: &str| Computer {
            id: id.into(),
            name: "Studio".into(),
            synced_at: String::new(),
            online: true,
            mine: false,
        };
        let here = at(HERE);
        let there = at("x");
        let some = Ok(vec![folder("shop", "/a/shop")]);
        assert_eq!(obstacle(&here, &some, true, "Fix it"), None);
        assert_eq!(obstacle(&here, &some, false, " "), None);
        assert_eq!(obstacle(&here, &some, false, "Fix it").unwrap(), "Choose a project first.");
        assert!(obstacle(&here, &some, true, &"x".repeat(MAX_BYTES + 1)).unwrap().contains("too long"));
        assert!(obstacle(&here, &Ok(vec![]), false, "").unwrap().starts_with("Choose a folder"));
        assert!(obstacle(&there, &Ok(vec![]), false, "").unwrap().contains("on Studio"));
        assert_eq!(obstacle(&there, &Err("Studio is offline.".into()), false, "").unwrap(), "Studio is offline.");
    }
}
