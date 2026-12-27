//! The activity log, for the page Diagnostics.

use super::{App, Event, Reply, text};
use crate::graph;
use agentmind_messaging as messaging;
use std::cmp::Reverse;

pub struct Log {
    /// The local date, to leave it out of today's times.
    pub today: String,
    /// The newest first. `Event::session` is the graph's id here.
    pub events: Vec<Event>,
}

impl App {
    /// The last events here, of some sessions or, with none of them, of all.
    pub fn log(&self, sessions: &[String]) -> Reply<Log> {
        let store = self.graph()?.store();
        let mut events =
            if sessions.is_empty() { messaging::events(&store, None, 0).map_err(text)? } else { Vec::new() };
        for session in sessions {
            events.extend(messaging::events(&store, Some(session.trim_start_matches("session:")), 0).map_err(text)?);
        }
        if sessions.len() > 1 {
            events.sort_by(|a, b| Reverse((&a.at, a.id)).cmp(&Reverse((&b.at, b.id))));
        }
        for event in events.iter_mut().filter(|event| !event.session.is_empty()) {
            event.session = format!("session:{}", event.session);
        }
        Ok(Log { today: graph::today(&store.conn).map_err(text)?, events })
    }

    /// The last hour of it, without any title, folder or name.
    pub fn log_report(&self) -> Reply<String> {
        messaging::report(&self.graph()?.store()).map_err(text)
    }
}
