//! The rows of the sidebar: the pinned sessions, and each project with its open ones.

use crate::board::Column;
use crate::graph::Session;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    /// The heading of the pinned sessions.
    Pinned,
    Project { name: String, open: usize },
    Session(Arc<Session>),
}

/// `pinned` stand first, in that order, and not again below their project. A finished session has no other row, but the
/// one on screen always has one.
pub fn lines(sessions: &[Arc<Session>], pinned: &[String], current: Option<&str>) -> Vec<Line> {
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
    let mut lines: Vec<_> = pinned.iter().filter_map(|id| sessions.iter().find(|s| s.id == *id)).cloned().map(Line::Session).collect();
    if !lines.is_empty() {
        lines.insert(0, Line::Pinned);
    }
    for group in groups {
        let open = |s: &Session| Column::of(s) != Column::Finished;
        lines.push(Line::Project { name: group[0].project.clone(), open: group.iter().filter(|s| open(s)).count() });
        let below = group.into_iter().filter(|s| (open(s) || current == Some(&s.id)) && !pinned.contains(&s.id));
        lines.extend(below.cloned().map(Line::Session));
    }
    lines
}

/// Brings the sessions up to date where they stand, without moving a row. Says no while there is no row to keep.
pub fn hold(lines: &mut [Line], sessions: &[Arc<Session>]) -> bool {
    for line in lines.iter_mut() {
        if let Line::Session(session) = line
            && let Some(now) = sessions.iter().find(|s| s.id == session.id)
        {
            *session = now.clone();
        }
    }
    !lines.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Latest, State};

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
            rights: None,
            joinable: false,
            paused: None,
        })
    }

    #[test]
    fn rows_are_held_only_when_there_are_some() {
        let before = [session("a", "shop", 9, State::Working), session("b", "shop", 1, State::Working)];
        let after = [session("a", "shop", 1, State::Working), session("b", "shop", 9, State::Finished)];
        assert!(!hold(&mut [], &after));
        let mut held = lines(&before, &[], None);
        assert!(hold(&mut held, &after));
        assert_eq!(held[1..], [Line::Session(after[0].clone()), Line::Session(after[1].clone())]);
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
            let name = |line| match line {
                Line::Pinned => "Pinned".into(),
                Line::Project { name, open } => format!("{name}:{open}"),
                Line::Session(s) => s.id.clone(),
            };
            lines(&sessions, &pinned, current).into_iter().map(name).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(names(&[], None), "shop:1 busy api:1 ready blog:0");
        assert_eq!(names(&[], Some("old")), "shop:1 busy old api:1 ready blog:0");
        assert_eq!(names(&["ready", "old", "gone"], Some("old")), "Pinned ready old shop:1 busy api:1 blog:0");
    }
}
