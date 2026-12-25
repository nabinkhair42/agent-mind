//! The rows of the sidebar: the pinned sessions, and each project with its open ones.

use crate::board::Column;
use crate::graph::{Session, State};
use crate::kept::project_pin;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    /// The heading of the pinned sessions.
    Pinned,
    Project { name: String, open: usize },
    Session(Arc<Session>),
    /// So many projects without an open session. They stand below it while it is open.
    More { count: usize, open: bool },
}

/// So many projects without an open session need no row to stand behind.
const FEW: usize = 2;

/// Pinned sessions stand first, in the order of `pinned`, and not again below their project. Pinned projects are the first
/// of the projects, also without an open session. A finished session has no other row, but the
/// one on screen always has one. Projects without an open session, a pin or the page on screen (`current` is its session,
/// `project` its project) stand at the end behind one row, and below it with `all`. When nothing is open, all are listed.
pub fn lines(sessions: &[Arc<Session>], pinned: &[String], current: Option<&str>, project: Option<&str>, all: bool) -> Vec<Line> {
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
    let mut lines: Vec<_> = pinned.iter().filter_map(|id| sessions.iter().find(|s| s.id == *id)).cloned().map(Line::Session).collect();
    if !lines.is_empty() {
        lines.insert(0, Line::Pinned);
    }
    let open = |s: &Session| Column::of(s) != Column::Finished;
    let quiet = |group: &[&Arc<Session>]| {
        project != Some(group[0].project.as_str()) && pin(group) == pinned.len() && !group.iter().any(|s| open(s) || current == Some(s.id.as_str()) || pinned.contains(&s.id))
    };
    let count = groups.iter().filter(|group| quiet(group)).count();
    let folded = count > FEW && sessions.iter().any(|s| open(s));
    if folded {
        groups.sort_by_key(|group| quiet(group));
    }
    let first = groups.len() - count;
    for (ix, group) in groups.into_iter().enumerate() {
        if folded && ix == first {
            lines.push(Line::More { count, open: all });
            if !all {
                break;
            }
        }
        lines.push(Line::Project { name: group[0].project.clone(), open: group.iter().filter(|s| open(s)).count() });
        let below = group.into_iter().filter(|s| (open(s) || current == Some(&s.id)) && !pinned.contains(&s.id));
        lines.extend(below.cloned().map(Line::Session));
    }
    lines
}

/// Brings the sessions up to date where they stand, without moving a row. Says no while there is no row to keep, and when
/// the first open session is known: at launch each one counts as finished until its agent was asked.
pub fn hold(lines: &mut [Line], sessions: &[Arc<Session>]) -> bool {
    let open = |s: &Session| !matches!(s.state, State::Finished | State::Elsewhere);
    let known = lines.iter().any(|line| matches!(line, Line::Session(s) if open(s)));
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
            joinable: false,
            paused: None,
            rights: None,
        })
    }

    #[test]
    fn rows_are_held_unless_the_first_open_session_is_missing() {
        let before = [session("a", "shop", 9, State::Working), session("b", "shop", 1, State::Working)];
        let after = [session("a", "shop", 1, State::Working), session("b", "shop", 9, State::Finished)];
        assert!(!hold(&mut [], &after));
        // At launch, also with a pin or a follow-up that failed.
        let unknown = [session("a", "shop", 9, State::Finished)];
        assert!(!hold(&mut lines(&unknown, &[], None, None, false), &after));
        assert!(!hold(&mut lines(&unknown, &["a".into()], None, None, false), &after));
        let failed = [Arc::new(Session { failed: Some("no".into()), ..(*unknown[0]).clone() })];
        assert!(!hold(&mut lines(&failed, &[], None, None, false), &after));
        assert!(hold(&mut lines(&unknown, &[], None, None, false), &unknown));
        let mut held = lines(&before, &[], None, None, false);
        assert!(hold(&mut held, &after));
        assert_eq!(held[1..], [Line::Session(after[0].clone()), Line::Session(after[1].clone())]);
    }

    fn read(lines: Vec<Line>) -> String {
        let name = |line| match line {
            Line::Pinned => "Pinned".into(),
            Line::Project { name, open } => format!("{name}:{open}"),
            Line::Session(s) => s.id.clone(),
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
            read(lines(&sessions, &pinned, current, None, false))
        };
        assert_eq!(names(&[], None), "shop:1 busy api:1 ready blog:0");
        assert_eq!(names(&[], Some("old")), "shop:1 busy old api:1 ready blog:0");
        assert_eq!(names(&["ready", "old", "gone"], Some("old")), "Pinned ready old shop:1 busy api:1 blog:0");
    }

    #[test]
    fn projects_without_an_open_session_stand_behind_one_row() {
        let sessions = [
            session("busy", "shop", 1, State::Working),
            session("a", "api", 9, State::Finished),
            session("b", "blog", 8, State::Finished),
            session("c", "cart", 7, State::Finished),
            session("d", "docs", 6, State::Finished),
        ];
        let rows = |pinned: &[String], current, project, all| read(lines(&sessions, pinned, current, project, all));
        assert_eq!(rows(&[], None, None, false), "shop:1 busy more:4:false");
        assert_eq!(rows(&[], None, None, true), "shop:1 busy more:4:true api:0 blog:0 cart:0 docs:0");
        // A pin and the page on screen stay above the row.
        assert_eq!(rows(&["b".into()], None, None, false), "Pinned b shop:1 busy blog:0 more:3:false");
        assert_eq!(rows(&[], Some("c"), None, false), "shop:1 busy cart:0 c more:3:false");
        assert_eq!(rows(&[], None, Some("docs"), true), "shop:1 busy docs:0 more:3:true api:0 blog:0 cart:0");
        // Pinned projects come first in the order of their pins, and one that is gone changes nothing.
        let pins = ["docs", "gone", "blog"].map(project_pin);
        assert_eq!(rows(&pins, None, None, false), "docs:0 blog:0 shop:1 busy api:0 cart:0");
        assert_eq!(rows(&pins[..1], None, None, false), "docs:0 shop:1 busy more:3:false");
        // For two it is not worth it, and with nothing open the sidebar would be empty.
        assert_eq!(rows(&["b".into()], None, Some("docs"), false), "Pinned b shop:1 busy api:0 blog:0 cart:0 docs:0");
        assert_eq!(read(lines(&sessions[1..], &[], None, None, false)), "api:0 blog:0 cart:0 docs:0");
    }
}
