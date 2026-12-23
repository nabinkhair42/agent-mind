//! The background work: reads new transcripts, watches running agents and delivers follow-ups.

use crate::app::{Followup, Sending};
use crate::graph::{Agent, Live, LiveMap, State};
use agentmind::ingest::{Ingester, transcripts};
use agentmind::store::Store;
use agentmind_messaging as messaging;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Res<T> = Result<T, Box<dyn Error>>;

const PAUSE: Duration = Duration::from_secs(3);

pub struct Agents {
    live: Arc<Mutex<LiveMap>>,
    wake: Sender<()>,
}

impl Agents {
    pub fn start(changed: impl Fn() + Send + 'static) -> Self {
        let (wake, woken) = channel();
        let live = Arc::new(Mutex::new(LiveMap::new()));
        let shared = live.clone();
        std::thread::spawn(move || {
            loop {
                if let Err(e) = work(&changed, &shared, &woken) {
                    eprintln!("agentmind: background work stopped, trying again: {e}");
                }
                std::thread::sleep(PAUSE);
            }
        });
        Self { live, wake }
    }

    pub fn live(&self) -> LiveMap {
        self.live.lock().unwrap().clone()
    }

    pub fn sending(&self, session: &str) -> Sending {
        match self.live.lock().unwrap().get(session) {
            None => Sending::Stopped,
            Some(live) if !live.can_send => Sending::Unreachable,
            Some(live) if live.state == State::Free => Sending::Now,
            Some(_) => Sending::Later,
        }
    }

    /// Follow-ups still to be delivered, and those that failed.
    pub fn queue(&self, store: &Store, session: &str) -> Res<Vec<Followup>> {
        Ok(messaging::queued(store, bare(session))?.into_iter().filter_map(followup).collect())
    }

    pub fn send(&self, store: &Store, session: &str, message: &str) -> Res<()> {
        messaging::enqueue(store, bare(session), message)?;
        let _ = self.wake.send(());
        Ok(())
    }
}

fn followup(q: messaging::Queued) -> Option<Followup> {
    let failed = q.status.strip_prefix("failed").map(|why| why.trim_start_matches(':').trim().to_string());
    (q.status != "sent").then_some(Followup { id: q.id, text: q.text, failed })
}

/// The graph's id for a session, without its prefix, is the agent's own id.
fn bare(session: &str) -> &str {
    session.strip_prefix("session:").unwrap_or(session)
}

fn work(changed: &impl Fn(), live: &Mutex<LiveMap>, woken: &Receiver<()>) -> Res<()> {
    let mut store = Store::open(&graph_path()?)?;
    let (claude, codex) = (folder("CLAUDE_CONFIG_DIR", ".claude")?, folder("CODEX_HOME", ".codex")?);
    let mut ingester = Ingester::new();
    let mut seen = version(&store)?;
    let mut refresh = |store: &Store| -> Res<()> {
        let moved = follow(store, live);
        let now = version(store)?;
        if moved || now != seen {
            seen = now;
            changed();
        }
        Ok(())
    };
    loop {
        refresh(&store)?;
        let mut last = Instant::now();
        for (agent, path) in transcripts(&claude, &codex) {
            if let Err(e) = ingester.file(&mut store, agent, &path) {
                eprintln!("agentmind: skipped {}: {e}", path.display());
            }
            // The first scan can take minutes, so messages and the window must not wait for its end.
            if last.elapsed() > PAUSE {
                refresh(&store)?;
                last = Instant::now();
            }
        }
        refresh(&store)?;
        let _ = woken.recv_timeout(PAUSE);
    }
}

/// Looks at the running agents and delivers what can be delivered. Returns true if an agent changed state.
fn follow(store: &Store, live: &Mutex<LiveMap>) -> bool {
    let now: LiveMap = messaging::live_sessions().into_iter().map(running).collect();
    let moved = std::mem::replace(&mut *live.lock().unwrap(), now.clone()) != now;
    if let Err(e) = messaging::deliver(store) {
        eprintln!("agentmind: could not deliver follow-ups: {e}");
    }
    moved
}

fn running(s: messaging::LiveSession) -> (String, Live) {
    let agent = match s.agent {
        messaging::Agent::Claude => Agent::Claude,
        messaging::Agent::Codex => Agent::Codex,
    };
    let state = match s.busy {
        Some(true) => State::Working,
        Some(false) => State::Free,
        None => State::Running,
    };
    (format!("session:{}", s.session), Live { agent, state, can_send: s.can_send })
}

/// Moves on when this connection or any other, such as `agentmind watch`, writes to the graph.
fn version(store: &Store) -> Res<(u64, i64)> {
    Ok((store.conn.total_changes(), store.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?))
}

/// The same folders as the `agentmind` command.
fn folder(var: &str, default: &str) -> Res<PathBuf> {
    let home = std::env::home_dir().ok_or("cannot find your home folder")?;
    Ok(std::env::var_os(var).map_or_else(|| home.join(default), PathBuf::from))
}

pub fn graph_path() -> Res<PathBuf> {
    let data = folder("AGENTMIND_HOME", ".agentmind")?;
    create_private(&data)?;
    Ok(data.join("graph.db"))
}

/// The graph holds conversations, so only this user may open the folder.
fn create_private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivered_follow_ups_are_hidden_and_failures_say_why() {
        let one = |status: &str| {
            let (id, session, text) = (1, "a".into(), "hi".into());
            followup(messaging::Queued { id, session, text, status: status.into() })
        };
        assert_eq!(one("sent"), None);
        assert_eq!(one("waiting").unwrap().failed, None);
        assert_eq!(one("failed: the session closed").unwrap().failed.unwrap(), "the session closed");
    }
}
