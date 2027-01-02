//! What the window says about the projects that a connected device gets (issue 138, ADR 0055).

use crate::app::{Computer, HERE, Reply, THIS_COMPUTER};
use crate::graph::Session;
use crate::words::{self, count};
use agentmind_engine::Shared;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// From this many projects on the list has a field to search it.
pub const SEARCH_FROM: usize = 10;

/// "this Mac".
pub fn this_computer() -> String {
    THIS_COMPUTER.replacen("This", "this", 1)
}

/// Below the choices. Agents that run here in a shared project can read the whole disk (ADR 0055).
pub fn trust() -> String {
    let here = THIS_COMPUTER.trim_start_matches("This ");
    format!(
        "Share with people you trust: agents they run here can read this whole {here}. You can stop any time, but what was sent stays there."
    )
}

/// A project to choose: its id for `App::share`, its name, and how many sessions of this computer it has, when the window
/// knows any.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: String,
    /// As the graph has it, with the host: "github.com/acme/shop". The search looks in it.
    pub name: String,
    /// As the rest of the window shows it, "acme/shop", and the whole name where two would look the same.
    pub shown: String,
    pub sessions: usize,
}

/// The newest used first, by the sessions that the window has read already. The others after them, as they came.
pub fn ordered(projects: Vec<(String, String)>, sessions: &[Arc<Session>]) -> Vec<Project> {
    let mut seen: HashMap<&str, (i64, usize)> = HashMap::new();
    for session in sessions.iter().filter(|s| s.computer.is_none()) {
        let (at, n) = seen.entry(session.own_project()).or_insert((i64::MIN, 0));
        (*at, *n) = ((*at).max(session.at), *n + 1);
    }
    let mut projects: Vec<_> = projects
        .into_iter()
        .map(|(id, name)| {
            let (at, sessions) = seen.get(name.as_str()).copied().unwrap_or((i64::MIN, 0));
            (at, Project { id, shown: words::project(&name).to_string(), name, sessions })
        })
        .collect();
    projects.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut projects: Vec<Project> = projects.into_iter().map(|(_, project)| project).collect();
    let short: Vec<String> = projects.iter().map(|project| project.shown.clone()).collect();
    for project in &mut projects {
        if short.iter().filter(|shown| **shown == project.shown).count() > 1 {
            project.shown = project.name.clone();
        }
    }
    projects
}

/// "5 sessions", and nothing where the window knows none.
pub fn sessions(project: &Project) -> Option<String> {
    (project.sessions > 0).then(|| count(project.sessions, "session"))
}

/// The words of the blue button, and whether it can be pressed.
pub fn verb(shared: &Shared) -> (String, bool) {
    match shared {
        Shared::Everything => ("Share everything".into(), true),
        Shared::Projects(ids) if ids.is_empty() => ("Share".into(), false),
        Shared::Projects(ids) => (format!("Share {}", count(ids.len(), "project")), true),
    }
}

/// Below the title of the question. `first` is the one that comes by itself for a new device.
/// The one place that warns of it, since the rows of Settings > Devices are short.
const CAN: &str = "In what it gets it can open a terminal, run agents and delete sessions.";

pub fn about(first: bool, now: Option<&Shared>) -> String {
    let gets = gets(now).replacen("Gets", "It gets", 1);
    let now = match (first, shares_something(now)) {
        (true, _) => "It is connected. It sees nothing until you choose.".into(),
        (false, true) => format!("{gets} now."),
        (false, false) => format!("{gets}."),
    };
    format!("{now} {CAN}")
}

/// In the row of the device. None is a device whose person has not chosen yet.
pub fn gets(shared: Option<&Shared>) -> String {
    match shared {
        Some(Shared::Everything) => "Gets everything".into(),
        Some(Shared::Projects(ids)) if !ids.is_empty() => format!("Gets {}", count(ids.len(), "project")),
        _ => "Gets nothing yet".into(),
    }
}

/// Whether the device gets anything yet. None is a device whose person has not chosen yet.
pub fn shares_something(shared: Option<&Shared>) -> bool {
    shared.is_some_and(|shared| shared.projects().is_none_or(|ids| !ids.is_empty()))
}

/// Said in the dialog while the new choice takes something away: what was sent of it stays there (ADR 0004).
pub fn kept_there(before: Option<&Shared>, now: &Shared, projects: &[Project], device: &str) -> Option<String> {
    let taken = match (before?, now) {
        (_, Shared::Everything) => return None,
        (Shared::Everything, _) => return Some(format!("What {device} got of the other projects stays there.")),
        (Shared::Projects(old), Shared::Projects(new)) => old.difference(new).collect::<Vec<_>>(),
    };
    let names: Vec<&str> =
        projects.iter().filter(|project| taken.contains(&&project.id)).map(|project| project.shown.as_str()).collect();
    match names.as_slice() {
        [] if taken.is_empty() => None,
        [] => Some(format!("What {device} got of the projects that you take away stays there.")),
        [one] => Some(format!("What {device} got of {one} stays there.")),
        _ => Some(format!("What {device} got of {} stays there.", count(names.len(), "project"))),
    }
}

/// The projects whose names hold every word of `typed`, in any case.
pub fn matching<'a>(projects: &'a [Project], typed: &str) -> Vec<&'a Project> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    projects.iter().filter(|project| words.iter().all(|word| project.name.to_lowercase().contains(word))).collect()
}

/// The other devices that were not looked at yet, each once: `looked` keeps them.
pub fn not_looked_at(team: Vec<Computer>, looked: &mut BTreeSet<String>) -> Vec<Computer> {
    team.into_iter().filter(|c| c.id != HERE && looked.insert(c.id.clone())).collect()
}

/// Whether the question comes by itself: only while its person has not chosen. A device from before the choice gets
/// everything, and one whose choice cannot be read is not asked about, because it gets nothing then.
pub fn asks(sharing: &Reply<Option<Shared>>) -> bool {
    matches!(sharing, Ok(None))
}
