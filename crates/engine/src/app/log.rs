use super::work::shown_path;
use super::{App, Event, Reply, hide, text};
use crate::graph;
use agentmind::store::Store;
use agentmind_messaging as messaging;
use std::cmp::Reverse;

pub struct Log {
    /// In local time.
    pub today: String,
    /// The newest first. `Event::session` is the graph's id here.
    pub events: Vec<Event>,
}

/// From local time to `utc`, or back to `localtime`: two devices can have two of them.
fn clock(store: &Store, at: &str, to: &str) -> rusqlite::Result<String> {
    let sql = "SELECT coalesce(strftime('%Y-%m-%d %H:%M:%S', ?1, ?2), '')";
    store.conn.prepare_cached(sql)?.query_row([at, to], |r| r.get(0))
}

/// The log of one session of this device, by the agent's own id, for another one.
pub(crate) fn happened(store: &Store, session: &str) -> Reply<Vec<serde_json::Value>> {
    let mut events = messaging::events(store, Some(session), 0).map_err(text)?;
    for event in &mut events {
        event.at = clock(store, &event.at, "utc").map_err(text)?;
    }
    events.iter().map(|event| serde_json::to_value(event).map_err(text)).collect()
}

impl App {
    /// Of all sessions when it gets none.
    pub fn log(&self, sessions: &[String]) -> Reply<Log> {
        // First, because nobody else gets the graph while it is held here.
        let mut told = Vec::new();
        for session in sessions {
            if let Some((computer, there)) = self.elsewhere(session)? {
                let events = self.team.ask(&computer, async |team| team.happened(&computer, &there).await)?;
                // A newer AgentMind can tell what this one does not know.
                let known = events.into_iter().filter_map(|event| serde_json::from_value::<Event>(event).ok());
                told.extend(
                    known.map(|event| Event { session: session.trim_start_matches("session:").into(), ..event }),
                );
            }
        }
        let store = self.graph()?.store();
        for event in &mut told {
            event.at = clock(&store, &event.at, "localtime").map_err(text)?;
            event.why = shown_path(&hide(&event.why));
        }
        let mut events = if sessions.is_empty() { messaging::events(&store, None, 0).map_err(text)? } else { told };
        for session in sessions {
            // Of one of another device this one only knows what it sent there itself.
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

    /// Without any title, folder or name.
    pub fn log_report(&self) -> Reply<String> {
        messaging::report(&self.graph()?.store()).map_err(text)
    }
}
