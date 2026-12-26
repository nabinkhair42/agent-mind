//! Since when a session works, as far as this window saw it begin.

use crate::graph::{Session, State};
use crate::words;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct Working {
    /// None for a session that already worked when it was first seen.
    since: HashMap<String, Option<i64>>,
    /// The sessions that did not work a moment ago.
    calm: Vec<String>,
}

impl Working {
    pub fn see(&mut self, sessions: &[Arc<Session>], now: i64) {
        let begun =
            |s: &Session| self.since.get(&s.id).copied().unwrap_or_else(|| self.calm.contains(&s.id).then_some(now));
        let since = sessions.iter().filter(|s| s.state == State::Working).map(|s| (s.id.clone(), begun(s))).collect();
        self.calm = sessions
            .iter()
            .filter(|s| matches!(s.state, State::Ready | State::Open | State::Finished))
            .map(|s| s.id.clone())
            .collect();
        self.since = since;
    }

    /// "Working · 12 s". None while it does not work or waits for the person, and without a time: the page says "Working"
    /// above already.
    pub fn line(&self, session: &Session, now: i64) -> Option<String> {
        let since = self
            .since
            .get(&session.id)
            .copied()
            .flatten()
            .filter(|_| session.state == State::Working && session.needs_you.is_none())?;
        Some(format!("Working · {}", words::lasts((now - since).max(0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::session;

    #[test]
    fn the_time_counts_only_from_a_start_that_was_seen() {
        let (mut working, of) = (Working::default(), |state| session("a", 0, state));
        let mut see = |state, now| {
            working.see(&[Arc::new(of(state))], now);
            working.line(&of(state), now)
        };
        assert_eq!([see(State::Looking, 0), see(State::Working, 5)], [None, None], "it worked before anybody asked");
        assert_eq!(see(State::Ready, 6), None);
        assert_eq!(
            [see(State::Working, 10), see(State::Working, 22), see(State::Working, 300)].map(Option::unwrap),
            ["Working · 0 s", "Working · 12 s", "Working · 4 min"]
        );
        assert_eq!(working.line(&Session { needs_you: Some("a question".into()), ..of(State::Working) }, 300), None);
    }
}
