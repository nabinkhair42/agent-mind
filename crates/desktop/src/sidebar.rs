//! The rows of the sidebar: each project with its open sessions, and its finished ones behind one row.

use crate::board::Column;
use crate::graph::Session;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    Project { name: String, open: usize },
    Session(Arc<Session>),
    Finished { project: String, count: usize, shown: bool },
}

/// `unfolded` holds the projects whose finished sessions are shown. The session on screen always has its row.
pub fn lines(sessions: &[Arc<Session>], unfolded: &HashSet<String>, current: Option<&str>) -> Vec<Line> {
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
    let mut lines = Vec::new();
    for group in groups {
        let project = group[0].project.clone();
        let (finished, open): (Vec<_>, Vec<_>) = group.into_iter().partition(|s| Column::of(s) == Column::Finished);
        let shown = unfolded.contains(&project);
        lines.push(Line::Project { name: project.clone(), open: open.len() });
        lines.extend(open.into_iter().cloned().map(Line::Session));
        if !shown {
            lines.extend(finished.iter().filter(|s| current == Some(&s.id)).map(|s| Line::Session(Arc::clone(s))));
        }
        if !finished.is_empty() {
            lines.push(Line::Finished { project, count: finished.len(), shown });
        }
        if shown {
            lines.extend(finished.into_iter().cloned().map(Line::Session));
        }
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
            failed: false,
            followup: None,
        })
    }

    #[test]
    fn rows_are_held_only_when_there_are_some() {
        let before = [session("a", "shop", 9, State::Working), session("b", "shop", 1, State::Working)];
        let after = [session("a", "shop", 1, State::Working), session("b", "shop", 9, State::Ready)];
        assert!(!hold(&mut [], &after));
        let mut held = lines(&before, &HashSet::new(), None);
        assert!(hold(&mut held, &after));
        assert_eq!(held[1..], [Line::Session(after[0].clone()), Line::Session(after[1].clone())]);
    }

    #[test]
    fn projects_follow_the_board_and_finished_sessions_fold() {
        let sessions = [
            session("old", "shop", 1, State::Finished),
            session("done", "shop", 9, State::Finished),
            session("ready", "api", 8, State::Ready),
            session("busy", "shop", 2, State::Working),
        ];
        let names = |unfolded: &[&str], current| {
            let unfolded = unfolded.iter().map(|p| p.to_string()).collect();
            let name = |line| match line {
                Line::Project { name, open } => format!("{name}:{open}"),
                Line::Session(s) => s.id.clone(),
                Line::Finished { count, .. } => format!("+{count}"),
            };
            lines(&sessions, &unfolded, current).into_iter().map(name).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(names(&[], None), "shop:1 busy +2 api:1 ready");
        assert_eq!(names(&["shop"], Some("old")), "shop:1 busy +2 done old api:1 ready");
        assert_eq!(names(&[], Some("old")), "shop:1 busy old +2 api:1 ready");
    }
}
