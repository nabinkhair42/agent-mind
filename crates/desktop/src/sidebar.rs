use crate::board::Column;
use crate::graph::{Session, State};
use crate::kept::{Kept, project_pin};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::iter::{once, successors};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    /// The heading of the pinned projects.
    Pinned,
    /// The heading of the others, which is there only together with `Pinned`.
    Projects,
    Project {
        name: String,
        open: usize,
        /// The sessions that it hides while it is folded.
        behind: Vec<Arc<Session>>,
    },
    Session(Arc<Session>, Place),
    /// Below a project or a session that has more sessions than it shows, or shows them all.
    Rest {
        /// The name of the project, or the id of the session.
        of: String,
        title: String,
        open: bool,
        child: bool,
        /// Below a control room: how many finished ones it hides, which one click archives.
        done: Option<usize>,
    },
    /// The last row, while so many projects are not shown.
    More {
        count: usize,
        open: bool,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Alone,
    /// Below the session that began it, or that began the one that did.
    Child,
    Parent {
        folded: bool,
        /// The ones that it hides while it is folded.
        behind: Vec<Arc<Session>>,
    },
}

impl Line {
    fn key(&self) -> (u8, &str) {
        match self {
            Self::Pinned => (0, ""),
            Self::Project { name, .. } => (1, name),
            Self::Session(session, _) => (2, &session.id),
            Self::Rest { of, .. } => (3, of),
            Self::More { .. } => (4, ""),
            Self::Projects => (5, ""),
        }
    }

    fn is_child(&self) -> bool {
        matches!(self, Self::Session(_, Place::Child) | Self::Rest { child: true, .. })
    }
}

/// Nothing remembers it over a start.
#[derive(Default)]
pub struct Unfolded {
    pub projects: bool,
    /// As `Line::Rest` names them.
    pub sessions: HashSet<String>,
}

/// So many projects are listed without an open session, and so many sessions of a project or a session when they are
/// finished.
const SOME: usize = 5;
/// So many projects need no row to stand behind.
const FEW: usize = 2;

/// As on the board: column by column, latest activity first, by the minute.
type Rank<'a> = (usize, Reverse<i64>, &'a str);

fn rank(session: &Session) -> Rank<'_> {
    (Column::of(session) as usize, Reverse(session.at / 60), &session.id)
}

fn is_open(session: &Session) -> bool {
    Column::of(session) != Column::Finished
}

/// A session with all that it began, and all that those began.
struct Family<'a> {
    top: &'a Arc<Session>,
    /// The newest first.
    children: Vec<&'a Arc<Session>>,
    /// Of the first of them.
    rank: Rank<'a>,
}

impl Family<'_> {
    fn any(&self, is: impl Fn(&Session) -> bool) -> bool {
        is(self.top) || self.children.iter().any(|child| is(child))
    }
}

/// A pinned one stands in its own project, a moved one in the chosen one, and one whose parent is in no list stands for
/// itself.
fn families<'a>(sessions: &'a [Arc<Session>], pinned: &[String]) -> Vec<Family<'a>> {
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    if sessions.iter().any(|s| s.started_by.is_some()) {
        let ids = |(ix, s): (usize, &'a Arc<Session>)| once(&s.id).chain(&s.earlier).map(move |id| (id.as_str(), ix));
        by_id.extend(sessions.iter().enumerate().flat_map(ids));
    }
    let parent = |ix: &usize| {
        let session = &sessions[*ix];
        let by =
            session.started_by.as_ref().filter(|_| !pinned.contains(&session.id) && session.moved_from.is_none())?;
        by_id.get(by.id.as_str()).copied()
    };
    // The limit is for a circle, which nothing rules out.
    let top = |ix| successors(Some(ix), parent).take(64).last().filter(|top| parent(top).is_none()).unwrap_or(ix);
    let mut all: Vec<Option<Family>> = sessions.iter().map(|_| None).collect();
    let mut below = Vec::new();
    for (ix, session) in sessions.iter().enumerate() {
        match top(ix) {
            top if top == ix => all[ix] = Some(Family { top: session, children: Vec::new(), rank: rank(session) }),
            top => below.push((top, session)),
        }
    }
    below.sort_by_key(|(_, session)| (Reverse(session.at / 60), &session.id));
    for (top, session) in below {
        if let Some(family) = &mut all[top] {
            family.children.push(session);
            family.rank = family.rank.min(rank(session));
        }
    }
    all.into_iter().flatten().collect()
}

#[derive(Default)]
struct Group<'a> {
    /// Of the first session that no other project has below one of its own. None when there is no such.
    rank: Option<Rank<'a>>,
    /// Those that belong to the project, wherever they stand.
    own: Vec<&'a Arc<Session>>,
    /// Those that stand below it.
    families: Vec<Family<'a>>,
}

/// Those that `always` have a row, and the first others up to `most`. Says whether some are left out.
fn some<T>(all: Vec<T>, always: impl Fn(&T) -> bool, unfolded: bool, most: usize) -> (Vec<T>, bool) {
    let mut free = most.saturating_sub(all.iter().filter(|one| always(one)).count());
    let shown: Vec<bool> = all
        .iter()
        .map(|one| {
            let fills = !always(one) && free > 0;
            free -= fills as usize;
            fills || always(one)
        })
        .collect();
    // A row for a single one would take its place.
    let more = all.len() > shown.iter().filter(|shown| **shown).count() + 1;
    let kept = all.into_iter().zip(shown).filter(|(_, shown)| !more || unfolded || *shown);
    (kept.map(|(one, _)| one).collect(), more)
}

/// Projects with an open session, a pin or the page on screen (`current` is its session, `project` its project) are
/// always listed. Below a project and below a session the open ones, the pinned ones and the one on screen always have a
/// row, and the one on screen also when they are folded.
pub fn lines(
    sessions: &[Arc<Session>],
    kept: &Kept,
    current: Option<&str>,
    project: Option<&str>,
    unfolded: &Unfolded,
) -> Vec<Line> {
    let (pinned, folded) = (&kept.pinned, &kept.folded);
    let here = |s: &Session| current == Some(s.id.as_str());
    let always = |s: &Session| is_open(s) || here(s) || pinned.contains(&s.id);
    let mut groups: HashMap<&str, Group> = HashMap::new();
    for session in sessions {
        groups.entry(&session.project).or_default().own.push(session);
    }
    let mut families = families(sessions, pinned);
    families.sort_by_key(|family| family.rank);
    for family in families {
        // They come in their order.
        let group = groups.entry(&family.top.project).or_default();
        group.rank.get_or_insert(family.rank);
        group.families.push(family);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    let pin = |key: &str| pinned.iter().position(|pin| pin == key).unwrap_or(pinned.len());
    let is_pinned = |name: &str| pin(&project_pin(name)) < pinned.len();
    groups.sort_by_cached_key(|(name, group)| (pin(&project_pin(name)), group.rank.is_none(), group.rank, *name));
    let mut lines = Vec::new();
    let show = |family: Family, lines: &mut Vec<Line>| {
        let (top, children) = (family.top, family.children);
        let folded = folded.contains(&top.id);
        let place = match children.is_empty() {
            true => Place::Alone,
            false => {
                let hidden = children.iter().filter(|child| folded && !here(child));
                Place::Parent { folded, behind: hidden.map(|child| (*child).clone()).collect() }
            }
        };
        lines.push(Line::Session(top.clone(), place));
        let open = unfolded.sessions.contains(&top.id);
        // A control room shows only what goes on of the work that it gave.
        let leads = top.lead.is_some();
        let done = leads.then(|| children.iter().filter(|child| !always(child)).count());
        let (shown, more) = match folded {
            true => (children.into_iter().filter(|child| here(child)).collect(), false),
            false => some(children, |child| always(child), open, if leads { 0 } else { SOME }),
        };
        lines.extend(shown.into_iter().map(|child| Line::Session(child.clone(), Place::Child)));
        if more {
            lines.push(Line::Rest { of: top.id.clone(), title: top.title.clone(), open, child: true, done });
        }
    };
    let quiet = |(name, group): &(&str, Group)| {
        project != Some(*name)
            && !is_pinned(name)
            && !group.own.iter().any(|s| always(s))
            && !group.families.iter().any(|family| family.any(always))
    };
    let count = groups.len() - groups.iter().filter(|group| !quiet(group)).count().max(SOME.min(groups.len()));
    if count > FEW && !unfolded.projects {
        groups.sort_by_key(&quiet);
        groups.truncate(groups.len() - count);
    }
    let (listed, pins) = (groups.len(), groups.iter().filter(|(name, _)| is_pinned(name)).count());
    if pins > 0 {
        lines.push(Line::Pinned);
    }
    for (ix, (name, Group { own, mut families, .. })) in groups.into_iter().enumerate() {
        if pins > 0 && ix == pins {
            lines.push(Line::Projects);
        }
        families.sort_by_key(|family| pin(&family.top.id));
        let open = own.iter().filter(|s| is_open(s)).count();
        let (name, folded) = (name.to_string(), folded.contains(name));
        if folded {
            let all = families.iter().flat_map(|family| once(&family.top).chain(&family.children));
            let (shown, behind): (Vec<_>, Vec<_>) = all.map(|s| (*s).clone()).partition(|s| here(s));
            lines.push(Line::Project { name, open, behind });
            lines.extend(shown.into_iter().map(|session| Line::Session(session, Place::Alone)));
            continue;
        }
        let unfolded = unfolded.sessions.contains(&name);
        let (shown, more) = some(families, |family| family.any(always), unfolded, SOME);
        lines.push(Line::Project { name: name.clone(), open, behind: Vec::new() });
        shown.into_iter().for_each(|family| show(family, &mut lines));
        if more {
            lines.push(Line::Rest { title: name.clone(), of: name, open: unfolded, child: false, done: None });
        }
    }
    if count > FEW {
        // The projects behind this row are not pinned.
        if pins > 0 && pins == listed {
            lines.push(Line::Projects);
        }
        lines.push(Line::More { count, open: unfolded.projects });
    }
    lines
}

/// The finished sessions that `lead` began, and those that they began, that one click may archive.
pub fn done_below(sessions: &[Arc<Session>], lead: &str, archived: impl Fn(&str) -> bool) -> Vec<Arc<Session>> {
    let mut family = vec![lead.to_string()];
    // A session can stand in the list before the one that began it. The limit is for a circle.
    for _ in 0..64 {
        let below = sessions.iter().filter(|s| s.started_by.as_ref().is_some_and(|by| family.contains(&by.id)));
        let below: Vec<String> = below.map(|s| s.id.clone()).filter(|id| !family.contains(id)).collect();
        if below.is_empty() {
            break;
        }
        family.extend(below);
    }
    let done = |s: &&Arc<Session>| {
        family[1..].contains(&s.id) && !is_open(s) && !archived(&s.id) && crate::kept::stays(s).is_none()
    };
    sessions.iter().filter(done).cloned().collect()
}

/// `new` with the rows in the places of `old`, so that none moves away from below the pointer. With `grows` a row that is
/// missing comes in all the same, because the session is new or needs the person.
pub fn hold(old: &[Line], new: Vec<Line>, sessions: &[Arc<Session>], grows: bool) -> Vec<Line> {
    hold_with(old, new, sessions, |_, at, _| grows.then_some(at))
}

/// While the first import fills the list, nothing that stands there moves (issue 97): a row comes in where it is the last
/// of the projects, a new project at their end, and an open session and the `current` one anywhere. The rest waits for
/// the end of the import.
pub fn filling(old: &[Line], new: Vec<Line>, sessions: &[Arc<Session>], current: Option<&str>) -> Vec<Line> {
    hold_with(old, new, sessions, |line, at, end| match line {
        _ if at == end && !line.is_child() => Some(at),
        Line::Project { .. } => Some(end),
        Line::Session(session, _) if is_open(session) || current == Some(session.id.as_str()) => Some(at),
        _ => None,
    })
}

/// `place` says where a missing row comes in, from its own place and the end of the projects, or that it waits.
fn hold_with(
    old: &[Line],
    new: Vec<Line>,
    sessions: &[Arc<Session>],
    place: impl Fn(&Line, usize, usize) -> Option<usize>,
) -> Vec<Line> {
    let known: HashMap<_, _> = new.iter().map(|line| (line.key(), line)).collect();
    let now = |line: &Line| match (known.get(&line.key()), line) {
        (Some(new), _) if new.is_child() == line.is_child() => (*new).clone(),
        (_, Line::Session(session, place)) => {
            // Another provider can have gone on with it.
            let now =
                sessions.iter().find(|s| s.id == session.id).or_else(|| sessions.iter().find(|s| s.is(&session.id)));
            Line::Session(now.unwrap_or(session).clone(), place.clone())
        }
        _ => line.clone(),
    };
    let mut held: Vec<Line> = old.iter().map(now).collect();
    let mut there = HashSet::new();
    held.retain(|line| there.insert((line.key().0, line.key().1.to_string())));
    // The last row that stands there, and its place when it just came in: one search at most for each row that comes, as
    // many projects can come at once (issue 130).
    let mut last: Option<(&Line, Option<usize>)> = None;
    for line in &new {
        let key = (line.key().0, line.key().1.to_string());
        if there.contains(&key) {
            last = Some((line, None));
            continue;
        }
        let after = last.and_then(|(last, at)| at.or_else(|| held.iter().position(|held| held.key() == last.key())));
        let mut at = after.map_or(0, |at| at + 1);
        // Never between a session and those that it began.
        if !line.is_child() {
            at += held[at..].iter().take_while(|line| line.is_child()).count();
        }
        let end = held.len() - held.last().is_some_and(|line| matches!(line, Line::More { .. })) as usize;
        let Some(at) = place(line, at, end) else { continue };
        held.insert(at, line.clone());
        there.insert(key);
        last = Some((line, Some(at)));
    }
    held
}

/// Whether the same rows stand in the same places.
pub fn same_places(old: &[Line], new: &[Line]) -> bool {
    old.iter().map(Line::key).eq(new.iter().map(Line::key))
}

/// The one whose mark matters most: it needs the person, a follow-up failed, it is unread, it works. None when none of
/// them has a mark.
pub fn foremost<'a>(
    sessions: impl Iterator<Item = &'a Arc<Session>>,
    unread: &BTreeSet<String>,
) -> Option<&'a Arc<Session>> {
    let urgent = |session: &Session| {
        Some(match Column::of(session) {
            Column::NeedsYou if session.state == State::NeedsYou => 0,
            Column::NeedsYou => 1,
            _ if unread.contains(&session.id) => 2,
            Column::Working => 3,
            _ => return None,
        })
    };
    sessions.filter_map(|session| Some((urgent(session)?, session))).min_by_key(|(urgent, _)| *urgent).map(|(_, s)| s)
}

#[cfg(test)]
mod tests;
