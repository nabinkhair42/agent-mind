use super::{App, Reply, clip, hide, text};
use agentmind::store::Store;
use agentmind_messaging as messaging;
use std::sync::atomic::AtomicBool;

/// Of an answer from another device, in characters.
const LONGEST: usize = 8000;

impl App {
    /// A copy of the session answers the person, and the session does not hear of it. With the local time of the
    /// answer, as `2026-01-31 14:05`. Can take five minutes, or until `stop` where the copy runs on this device.
    pub fn ask_aside(&self, session: &str, question: &str, stop: &AtomicBool) -> Reply<(String, String)> {
        // Its own connection, because the agent can take long.
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let answer = match store.owner(session).map_err(text)? {
            Some((computer, _, there)) => {
                let said =
                    self.team.ask(&computer, async |team| team.ask_session(&computer, &there, question, true).await)?;
                clip(&hide(&said), LONGEST)
            }
            None => {
                let id = session.trim_start_matches("session:");
                messaging::answer_aside(&store, &self.folders.homes(), id, question, stop)?
            }
        };
        let at = "SELECT strftime('%Y-%m-%d %H:%M', 'now', 'localtime')";
        Ok((answer, store.conn.query_row(at, [], |r| r.get(0)).map_err(text)?))
    }
}
