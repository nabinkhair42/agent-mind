//! What the page Diagnostics says.

use super::{agent, moment};
use crate::app::{Event, hide};
use crate::graph::Session;
use std::sync::Arc;

/// The title of a session, in one line. None for one that is no longer there.
pub fn title_of(id: &str, sessions: &[Arc<Session>]) -> Option<String> {
    let session = sessions.iter().find(|session| session.is(id))?;
    Some(hide(&session.title).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Below an opened event: "Thursday, 31 December 2026 at 14:05:09 · Codex · Through Codex's own server".
pub fn about_event(event: &Event) -> String {
    let through = Some(&event.way).filter(|way| !way.is_empty()).map(|way| format!("Through {way}"));
    let parts = [Some(moment(&event.at)), agent(event.agent).map(String::from), through];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}
