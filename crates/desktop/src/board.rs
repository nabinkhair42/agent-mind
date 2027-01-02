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
        match session.state {
            State::NeedsYou => Self::NeedsYou,
            _ if session.failed.is_some() => Self::NeedsYou,
            State::Starting | State::Working | State::Stopping => Self::Working,
            // Its agents go on without the person, and it goes on by itself when they are done.
            State::Ready if session.agents_working > 0 => Self::Working,
            State::Limit | State::Failed if session.is_closed() => Self::Finished,
            State::Ready | State::Limit | State::Failed => Self::Ready,
            // It stays where it was, so no card moves while its agent gives no answer.
            State::Unknown if session.was.is_some() => Self::Ready,
            State::Closed | State::Elsewhere | State::Looking | State::Unknown => Self::Finished,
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

/// What the card of a session says in this column.
pub fn said(session: &Session, column: Column) -> &str {
    match column {
        Column::NeedsYou if session.needs_you.is_none() => session.followup.as_deref().unwrap_or_default(),
        Column::NeedsYou => session.latest.ask.as_deref().unwrap_or(&session.latest.line),
        _ => &session.latest.line,
    }
}

/// Latest activity first. Finished shows a week, or everything once a project is chosen or with `all`.
pub fn columns(sessions: &[Arc<Session>], project: Option<&str>, all: bool, now: i64) -> [Vec<Arc<Session>>; 4] {
    let mut shown: Vec<_> = sessions.iter().filter(|s| project.is_none_or(|p| p == s.project)).collect();
    // By the minute, so two busy sessions do not swap places every few seconds.
    shown.sort_by_key(|s| (Reverse(s.at / 60), &s.id));
    COLUMNS.map(|column| {
        let recent = |s: &Session| column != Column::Finished || all || project.is_some() || now - s.at < RECENT;
        shown.iter().filter(|s| Column::of(s) == column && recent(s)).map(|s| Arc::clone(s)).collect()
    })
}

/// Whether Finished leaves out sessions that are older than a week.
pub fn older(sessions: &[Arc<Session>], project: Option<&str>, now: i64) -> bool {
    project.is_none() && sessions.iter().any(|s| Column::of(s) == Column::Finished && now - s.at >= RECENT)
}

/// Which of `new` belongs at the top of the view, so that what is on screen stays there. None when nothing of it is left.
pub fn keep_place(old: &[Arc<Session>], new: &[Arc<Session>], top: usize) -> Option<usize> {
    old.get(top..)?.iter().find_map(|o| new.iter().position(|n| n.id == o.id))
}

pub fn difference<T: PartialEq>(old: &[T], new: &[T]) -> (Range<usize>, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    (start..old.len() - end, new.len() - end - start)
}

#[cfg(test)]
mod tests;
