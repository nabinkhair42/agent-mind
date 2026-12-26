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
/// Says no while there is no row to keep, and when the first open session is known: at launch each one counts as finished
/// until its agent was asked.
pub fn hold(lines: &mut [Line], before: &[Arc<Session>], sessions: &[Arc<Session>]) -> bool {
    let open = |s: &Session| !matches!(s.state, State::Finished | State::Elsewhere);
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
mod tests {
    use super::*;
    use crate::graph::Latest;

    fn session(id: &str, project: &str, at: i64, state: State) -> Arc<Session> {
        Arc::new(Session {
            id: id.into(),
            title: id.into(),
            project: project.into(),
            at: at * 60,
            agent: None,
            computer: None,
            state,
            needs_you: None,
            blocked: None,
            folder: None,
            worktree: None,
            resumes: false,
            latest: Latest::default(),
            agents_working: 0,
            queued: 0,
            failed: None,
            followup: None,
            model: None,
            effort: None,
            was_open: false,
            goes_on: false,
            needs_app: false,
            copies: false,
            joinable: false,
            paused: None,
            rights: None,
            earlier: Vec::new(),
            speaks: None,
        })
    }

    #[test]
    fn rows_are_held_unless_the_first_open_session_is_missing() {
        let before = [session("a", "shop", 9, State::Working), session("b", "shop", 1, State::Working)];
        let after = [session("a", "shop", 1, State::Working), session("b", "shop", 9, State::Finished)];
        assert!(!hold(&mut [], &before, &after));
        // At launch, also with a pin or a follow-up that failed.
        let unknown = [session("a", "shop", 9, State::Finished)];
        assert!(!hold(&mut lines(&unknown, &[], None, None, &Unfolded::default()), &unknown, &after));
        assert!(!hold(&mut lines(&unknown, &["a".into()], None, None, &Unfolded::default()), &unknown, &after));
        let failed = [Arc::new(Session { failed: Some("no".into()), ..(*unknown[0]).clone() })];
        assert!(!hold(&mut lines(&failed, &[], None, None, &Unfolded::default()), &failed, &after));
        assert!(hold(&mut lines(&unknown, &[], None, None, &Unfolded::default()), &unknown, &unknown));
        let mut held = lines(&before, &[], None, None, &Unfolded::default());
        assert!(hold(&mut held, &before, &after));
        assert_eq!(held[1..], [Line::Session(after[0].clone()), Line::Session(after[1].clone())]);
    }

    fn read(lines: Vec<Line>) -> String {
        let name = |line| match line {
            Line::Pinned => "Pinned".into(),
            Line::Project { name, open } => format!("{name}:{open}"),
            Line::Session(s) => s.id.clone(),
            Line::Rest { open, .. } => format!("rest:{open}"),
            Line::More { count, open } => format!("more:{count}:{open}"),
        };
        lines.into_iter().map(name).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn projects_follow_the_board_and_pinned_sessions_stand_once() {
        let sessions = [
            session("old", "shop", 1, State::Finished),
            session("done", "blog", 9, State::Finished),
            session("ready", "api", 8, State::Ready),
            session("busy", "shop", 2, State::Working),
        ];
        let names = |pinned: &[&str], current| {
            let pinned: Vec<_> = pinned.iter().map(|id| id.to_string()).collect();
            read(lines(&sessions, &pinned, current, None, &Unfolded::default()))
        };
        assert_eq!(names(&[], None), "shop:1 busy old api:1 ready blog:0 done");
        assert_eq!(names(&["ready", "old", "gone"], Some("old")), "Pinned ready old shop:1 busy api:1 blog:0 done");
    }

    #[test]
    fn a_project_shows_its_open_and_latest_sessions_until_all_are_asked_for() {
        let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Finished)).collect();
        let mut unfolded = Unfolded::default();
        assert_eq!(read(lines(&sessions, &[], None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 rest:false");
        // The one on screen always has a row, and a single one needs no other row to stand behind.
        assert_eq!(read(lines(&sessions, &[], Some("f1"), None, &unfolded)), "shop:0 f7 f6 f5 f4 f1 rest:false");
        assert_eq!(read(lines(&sessions[1..], &[], None, None, &unfolded)), "shop:0 f7 f6 f5 f4 f3 f2");
        sessions.extend((1..=6).map(|at| session(&format!("w{at}"), "shop", at, State::Working)));
        assert_eq!(read(lines(&sessions, &[], None, None, &unfolded)), "shop:6 w6 w5 w4 w3 w2 w1 rest:false");
        unfolded.sessions.insert("shop".into());
        assert_eq!(
            read(lines(&sessions, &[], None, None, &unfolded)),
            "shop:6 w6 w5 w4 w3 w2 w1 f7 f6 f5 f4 f3 f2 f1 rest:true"
        );
    }

    #[test]
    fn a_folded_project_lists_only_the_session_on_screen() {
        let mut sessions: Vec<_> = (1..=7).map(|at| session(&format!("f{at}"), "shop", at, State::Finished)).collect();
        sessions.push(session("ready", "api", 8, State::Ready));
        let rows = |pinned: &[String], current| {
            let mut lines = lines(&sessions, pinned, current, None, &Unfolded::default());
            fold(&mut lines, &["shop".into()].into(), current);
            read(lines)
        };
        assert_eq!(rows(&[], None), "api:1 ready shop:0");
        assert_eq!(rows(&["f2".into()], Some("f1")), "Pinned f2 api:1 ready shop:0 f1");
    }

    #[test]
    fn many_projects_stand_behind_the_last_row() {
        let mut sessions = vec![session("busy", "shop", 1, State::Working)];
        sessions.extend(
            "abcdefgh".chars().enumerate().map(|(ix, id)| {
                session(&id.to_string(), &id.to_uppercase().to_string(), 20 - ix as i64, State::Finished)
            }),
        );
        let rows = |pinned: &[String], current, project, projects| {
            let rows = lines(&sessions, pinned, current, project, &Unfolded { projects, ..Unfolded::default() });
            read(rows.into_iter().filter(|line| !matches!(line, Line::Session(_))).collect())
        };
        assert_eq!(rows(&[], None, None, false), "shop:1 A:0 B:0 C:0 D:0 more:4:false");
        // The row goes to the end, and a click on a project moves nothing.
        assert_eq!(rows(&[], None, None, true), "shop:1 A:0 B:0 C:0 D:0 E:0 F:0 G:0 H:0 more:4:true");
        assert_eq!(rows(&[], None, Some("G"), true), rows(&[], None, None, true));
        // A pin and the page on screen are always listed.
        assert_eq!(rows(&["h".into()], None, Some("G"), false), "Pinned shop:1 G:0 H:0 A:0 B:0 more:4:false");
        assert_eq!(rows(&[], Some("f"), None, false), "shop:1 F:0 A:0 B:0 C:0 more:4:false");
        // Pinned projects come first in the order of their pins, and one that is gone changes nothing.
        let pins = ["H", "gone", "B"].map(project_pin);
        assert_eq!(rows(&pins, None, None, false), "H:0 B:0 shop:1 A:0 C:0 more:4:false");
        // For two it is not worth it.
        assert_eq!(
            read(lines(&sessions[..7], &[], None, None, &Unfolded::default())),
            "shop:1 busy A:0 a B:0 b C:0 c D:0 d E:0 e F:0 f"
        );
    }
}
