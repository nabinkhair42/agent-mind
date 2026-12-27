//! The rows of the sidebar: the pinned sessions, and each project with its latest ones.

use crate::board::Column;
use crate::graph::{Session, State};
use crate::kept::project_pin;
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    /// The heading of the pinned sessions.
    Pinned,
    Project {
        name: String,
        open: usize,
    },
    Session(Arc<Session>),
    /// The last row of a project that has more sessions than it shows, or shows them all.
    Rest {
        project: String,
        open: bool,
    },
    /// So many projects are not shown. While they are, this is the last row.
    More {
        count: usize,
        open: bool,
    },
}

/// What the person opened. Not at a start, and nothing remembers it.
#[derive(Default)]
pub struct Unfolded {
    pub projects: bool,
    /// The projects that show all their sessions.
    pub sessions: HashSet<String>,
}

/// So many projects are listed also without an open session, and so many sessions of a project also when they are finished.
const SOME: usize = 5;
/// So many projects need no row to stand behind.
const FEW: usize = 2;

/// Pinned sessions stand first, in the order of `pinned`, and not again below their project. Pinned projects are the first
/// of the projects. Those with an open session, a pin or the page on screen (`current` is its session, `project` its
/// project) are always listed, and the others stand behind the last row. Below a project its open sessions and the one on
/// screen always have a row, and the latest finished ones fill it up.
pub fn lines(
    sessions: &[Arc<Session>],
    pinned: &[String],
    current: Option<&str>,
    project: Option<&str>,
    unfolded: &Unfolded,
) -> Vec<Line> {
    let mut sorted: Vec<&Arc<Session>> = sessions.iter().collect();
    // As on the board: column by column, latest activity first, by the minute.
    sorted.sort_by_key(|s| (Column::of(s) as usize, Reverse(s.at / 60), &s.id));
    let (mut groups, mut places) = (Vec::<Vec<&Arc<Session>>>::new(), HashMap::new());
    for session in sorted {
        let place = *places.entry(&session.project).or_insert(groups.len());
        if place == groups.len() {
            groups.push(Vec::new());
        }
        groups[place].push(session);
    }
    let pin = |group: &[&Arc<Session>]| {
        let key = project_pin(&group[0].project);
        pinned.iter().position(|pin| *pin == key).unwrap_or(pinned.len())
    };
    groups.sort_by_cached_key(|group| pin(group));
    let mut lines: Vec<_> =
        pinned.iter().filter_map(|id| sessions.iter().find(|s| s.id == *id)).cloned().map(Line::Session).collect();
    if !lines.is_empty() {
        lines.insert(0, Line::Pinned);
    }
    let open = |s: &Session| Column::of(s) != Column::Finished;
    let quiet = |group: &[&Arc<Session>]| {
        project != Some(group[0].project.as_str())
            && pin(group) == pinned.len()
            && !group.iter().any(|s| open(s) || current == Some(s.id.as_str()) || pinned.contains(&s.id))
    };
    let count = groups.len() - groups.iter().filter(|group| !quiet(group)).count().max(SOME.min(groups.len()));
    if count > FEW && !unfolded.projects {
        groups.sort_by_key(|group| quiet(group));
        groups.truncate(groups.len() - count);
    }
    for group in groups {
        let name = &group[0].project;
        lines.push(Line::Project { name: name.clone(), open: group.iter().filter(|s| open(s)).count() });
        let below: Vec<_> = group.iter().filter(|s| !pinned.contains(&s.id)).collect();
        let always = |s: &Session| open(s) || current == Some(&s.id);
        let mut free = SOME.saturating_sub(below.iter().filter(|s| always(s)).count());
        let mut shown = below.clone();
        shown.retain(|s| {
            let fills = !always(s) && free > 0;
            free -= fills as usize;
            fills || always(s)
        });
        // A row for a single one would take its place.
        let more = below.len() > shown.len() + 1;
        let all = unfolded.sessions.contains(name);
        lines.extend(if more && !all { shown } else { below }.into_iter().map(|s| Line::Session((*s).clone())));
        if more {
            lines.push(Line::Rest { project: name.clone(), open: all });
        }
    }
    if count > FEW {
        lines.push(Line::More { count, open: unfolded.projects });
    }
    lines
}

/// Takes away what stands below a folded project, except the session on screen.
pub fn fold(lines: &mut Vec<Line>, folded: &BTreeSet<String>, current: Option<&str>) {
    let mut below = false;
    lines.retain(|line| match line {
        Line::Project { name, .. } => {
            below = folded.contains(name);
            true
        }
        Line::Session(session) => !below || current == Some(&session.id),
        Line::Rest { .. } => !below,
        Line::Pinned | Line::More { .. } => true,
    });
}

/// Brings the sessions up to date where they stand, without moving a row. `before` are those that the rows were made of.
/// Says no while there is no row to keep, and when the first open session is known: at launch each one is looked for or
/// counts as finished until its agent was asked.
pub fn hold(lines: &mut [Line], before: &[Arc<Session>], sessions: &[Arc<Session>]) -> bool {
    let open = |s: &Session| !matches!(s.state, State::Finished | State::Elsewhere | State::Looking);
    let known = before.iter().any(|s| open(s));
    for line in lines.iter_mut() {
        if let Line::Session(session) = line
            && let Some(now) = sessions.iter().find(|s| s.id == session.id)
        {
            *session = now.clone();
        }
    }
    !lines.is_empty() && (known || !sessions.iter().any(|s| open(s)))
}

#[cfg(test)]
mod tests;
