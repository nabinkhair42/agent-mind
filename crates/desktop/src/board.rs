//! Which column a session belongs in, and what a column shows.

use crate::graph::{Session, State};
use std::cmp::Reverse;
use std::ops::Range;
use std::sync::Arc;

const RECENT: i64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Column {
    NeedsYou,
    Working,
    Ready,
    Finished,
}

pub const COLUMNS: [Column; 4] = [Column::NeedsYou, Column::Working, Column::Ready, Column::Finished];

impl Column {
    pub fn of(session: &Session) -> Self {
        if session.needs_you.is_some() || session.failed.is_some() {
            return Self::NeedsYou;
        }
        match session.state {
            State::Working => Self::Working,
            // Its agents go on without the person, and it goes on by itself when they are done.
            State::Ready | State::Open if session.agents_working > 0 => Self::Working,
            State::Ready | State::Open => Self::Ready,
            // It stays where it was, so no card moves while its agent gives no answer.
            State::Unknown if session.was_open => Self::Ready,
            State::Finished | State::Elsewhere | State::Looking | State::Unknown => Self::Finished,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Ready => "Ready",
            Self::Finished => "Finished",
        }
    }
}

/// The sessions of each column, latest activity first. Finished shows a week, or everything once a project is chosen or
/// the person asks for `all`.
pub fn columns(sessions: &[Arc<Session>], project: Option<&str>, all: bool, now: i64) -> [Vec<Arc<Session>>; 4] {
    let mut shown: Vec<_> = sessions.iter().filter(|s| project.is_none_or(|p| p == s.project)).collect();
    // By the minute, so two busy sessions do not swap places every few seconds.
    shown.sort_by_key(|s| (Reverse(s.at / 60), &s.id));
    COLUMNS.map(|column| {
        let recent = |s: &Session| column != Column::Finished || all || project.is_some() || now - s.at < RECENT;
        shown.iter().filter(|s| Column::of(s) == column && recent(s)).map(|s| Arc::clone(s)).collect()
    })
}

/// Whether sessions are left out of Finished because they are older than a week.
pub fn older(sessions: &[Arc<Session>], project: Option<&str>, now: i64) -> bool {
    project.is_none() && sessions.iter().any(|s| Column::of(s) == Column::Finished && now - s.at >= RECENT)
}

/// Which of `new` belongs at the top of the view, so that what is on screen stays there. None when nothing of it is left.
pub fn keep_place(old: &[Arc<Session>], new: &[Arc<Session>], top: usize) -> Option<usize> {
    old.get(top..)?.iter().find_map(|o| new.iter().position(|n| n.id == o.id))
}

/// The part of `old` that `new` replaces, and with how many. Everything around it is the same.
pub fn difference<T: PartialEq>(old: &[T], new: &[T]) -> (Range<usize>, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    (start..old.len() - end, new.len() - end - start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Agent, Latest};

    const NOW: i64 = 100 * 24 * 60 * 60;

    fn session(id: &str, project: &str, minutes_ago: i64, state: State) -> Session {
        Session {
            id: id.into(),
            title: id.into(),
            project: project.into(),
            at: NOW - minutes_ago * 60,
            agent: Some(Agent::Claude),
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
        }
    }

    fn ids(sessions: &[Arc<Session>]) -> Vec<&str> {
        sessions.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn sessions_are_sorted_into_columns_by_state() {
        let week = 7 * 24 * 60;
        let mut asked = session("asked", "shop", 5, State::Working);
        asked.needs_you = Some("permission".into());
        let mut undelivered = session("undelivered", "blog", week * 3, State::Finished);
        undelivered.failed = Some("made up".into());
        let mut leading = session("leading", "blog", 2, State::Ready);
        leading.agents_working = 2;
        let mut silent = session("silent", "api", week * 2, State::Unknown);
        silent.was_open = true;
        let sessions = [
            asked,
            undelivered,
            leading,
            silent,
            session("unknown", "api", 70, State::Unknown),
            session("looking", "api", 80, State::Looking),
            session("busy", "shop", 1, State::Working),
            session("free", "blog", 9, State::Ready),
            session("open", "shop", 3, State::Open),
            session("old", "shop", week, State::Finished),
            session("done-shop", "shop", 60, State::Finished),
            session("done-blog", "blog", 50, State::Finished),
            session("done-shop-2", "shop", 40, State::Elsewhere),
        ]
        .map(Arc::new);
        let board = columns(&sessions, None, false, NOW);
        assert_eq!(ids(&board[0]), ["asked", "undelivered"]);
        assert_eq!(ids(&board[1]), ["busy", "leading"], "its agents still work");
        assert_eq!(ids(&board[2]), ["open", "free", "silent"], "the last one was open when its agent last answered");
        assert_eq!(ids(&board[3]), ["done-shop-2", "done-blog", "done-shop", "unknown", "looking"]);
        let shop = columns(&sessions, Some("shop"), false, NOW);
        assert_eq!(ids(&shop[3]), ["done-shop-2", "done-shop", "old"], "a chosen project shows older sessions");
        assert!(ids(&columns(&sessions, None, true, NOW)[3]).contains(&"old"));
        assert_eq!(
            [older(&sessions, None, NOW), older(&sessions, Some("shop"), NOW), older(&sessions[..3], None, NOW)],
            [true, false, false]
        );
        assert_eq!(ids(&shop[0]), ["asked"]);
    }

    #[test]
    fn a_new_card_above_the_view_does_not_move_what_is_on_screen() {
        let cards =
            |ids: &[&str]| ids.iter().map(|id| Arc::new(session(id, "shop", 1, State::Ready))).collect::<Vec<_>>();
        let (old, new) = (cards(&["a", "b", "c"]), cards(&["new", "a", "b", "c"]));
        assert_eq!(keep_place(&old, &new, 1), Some(2));
        assert_eq!(keep_place(&old, &cards(&["a", "c"]), 1), Some(1), "`b` is gone, so `c` takes its place");
        assert_eq!(keep_place(&old, &cards(&["a"]), 1), None);
        assert_eq!(difference(&old, &new), (0..0, 1));
        assert_eq!(difference(&new, &cards(&["new", "b", "x", "c"])), (1..3, 2));
        assert_eq!(difference(&old, &old), (3..3, 0));
        assert_eq!(difference(&old, &[]), (0..3, 0));
    }
}
