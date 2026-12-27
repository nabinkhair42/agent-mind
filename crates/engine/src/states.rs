//! What the commands of agents, which are programs of their own, get to know from the engine: the graph has a note of it.

use crate::agents::Agents;
use crate::error::Res;
use crate::graph::{self, Session};
use agentmind::ingest::Agent;
use agentmind::secrets::clean;
use agentmind::steps::transcript;
use agentmind::store::{Does, States, Store, does, held};
use agentmind::todo::checked;
use agentmind_sync::{LiveSession, Near};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What every session of the team does now. Once a minute also when nothing changed, because a note counts only while the
/// engine runs.
pub(crate) fn note_states(
    store: &Store,
    agents: &Agents,
    near: &[Near],
    noted: &mut Option<(States, Instant)>,
) -> Res<()> {
    let state = |open: &LiveSession| match open.busy {
        _ if open.needs_you.is_some() => "Needs you",
        Some(true) => "Working",
        Some(false) => "Ready",
        None => "Open",
    };
    let mut now = States { silent: agents.silent().into_keys().map(String::from).collect(), ..States::default() };
    let note = |now: &mut States, id: String, open: &LiveSession| {
        now.waits.extend(open.needs_you.as_deref().map(|why| (id.clone(), clean(why))));
        now.blocked.extend(graph::refusal(open).map(|why| (id.clone(), clean(&why))));
        now.open.insert(id, state(open).into());
    };
    agents.live().iter().for_each(|(id, open)| note(&mut now, id.clone(), open));
    for (n, (computer, _)) in store.computers()? {
        match near.iter().find(|near| near.peer.id == computer && near.link.online()) {
            Some(near) => {
                let looks = near.live.looks.iter().filter_map(|name| Agent::named(name));
                now.silent.extend(looks.map(|agent| format!("@{n} {}", agent.name())));
                for open in &near.live.sessions {
                    let id = format!("session:@{n}/{}", open.session);
                    note(&mut now, id.clone(), open);
                    if open.does != Does::default() {
                        now.does.insert(
                            id,
                            Does { now: open.does.now.as_deref().map(clean), to_do: checked(&open.does.to_do) },
                        );
                    }
                }
            }
            None => drop(now.silent.insert(format!("@{n}"))),
        }
    }
    if noted.as_ref().is_none_or(|(before, at)| *before != now || at.elapsed() > Duration::from_secs(60)) {
        store.note_states(&now)?;
        *noted = Some((now, Instant::now()));
    }
    Ok(())
}

/// Why finished sessions cannot go on, as the board shows it.
pub(crate) fn note_blocked(store: &Store, sessions: &[Session]) -> rusqlite::Result<()> {
    let mut all: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (session, why) in sessions.iter().filter_map(|session| Some((session, session.blocked.as_deref()?))) {
        all.entry(clean(why)).or_default().push(&session.id);
    }
    store.note_blocked(&all)
}

/// How long what a session does is told to the team before its transcript is looked at again: every device asks each second.
const AGAIN: Duration = Duration::from_secs(10);

/// What a transcript said when it was looked at.
struct Look {
    at: Instant,
    size: Option<u64>,
    does: Does,
}

/// What the open sessions here do, for the other devices, which cannot read their transcripts.
#[derive(Default)]
pub(crate) struct Works(Mutex<HashMap<String, Look>>);

impl Works {
    /// Takes the graph only for a moment, because a long transcript takes longer.
    pub fn of<'a>(&self, store: &Mutex<Store>, open: impl Iterator<Item = &'a String>) -> HashMap<String, Does> {
        let paths: Vec<(String, String)> = {
            let store = held(store);
            open.filter_map(|id| Some((id.clone(), transcript(&store.conn, id).ok()?.0?))).collect()
        };
        let mut known = held(&self.0);
        let mut before = std::mem::take(&mut *known);
        for (id, path) in paths {
            // The database of OpenCode is no file of one session.
            let size = std::fs::metadata(&path).ok().map(|about| about.len());
            let same =
                before.remove(&id).filter(|last| last.at.elapsed() < AGAIN || size.is_some() && last.size == size);
            known.insert(
                id,
                same.unwrap_or_else(|| Look { at: Instant::now(), size, does: does(Agent::of_source(&path), &path) }),
            );
        }
        known.iter().map(|(id, look)| (id.clone(), look.does.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::store::put_node;

    #[test]
    fn an_agent_that_another_device_still_looks_for_is_noted_as_silent() {
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.update_team(&["ben".into()], &[]).unwrap();
        let near = Near {
            peer: agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() },
            mine: false,
            link: agentmind_sync::Link::Online,
            live: agentmind_sync::Live { looks: vec!["codex".into(), "made up".into()], ..Default::default() },
        };
        let mut noted = None;
        note_states(&store, &Agents::default(), &[near], &mut noted).unwrap();
        let there: Vec<String> = noted.unwrap().0.silent.into_iter().filter(|name| name.starts_with('@')).collect();
        assert_eq!(there, ["@1 codex"]);
    }

    #[test]
    fn other_devices_hear_what_an_open_session_does() {
        let folder = std::env::temp_dir().join(format!("agentmind-does-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let log = folder.join("a.jsonl");
        let uses = |name: &str, input: serde_json::Value| {
            serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":name,"name":name,"input":input}]}}).to_string()
        };
        let list = serde_json::json!({"todos":[{"content":"Docs password=zebrafish1","status":"in_progress"}]});
        std::fs::write(
            &log,
            [uses("TodoWrite", list), uses("Bash", serde_json::json!({"command":"make password=zebrafish1"}))]
                .join("\n")
                + "\n",
        )
        .unwrap();
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, "session:a", "session", "Cart", "", "").unwrap();
        tx.execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'a', '', '', 0)",
            [log.to_str().unwrap()],
        )
        .unwrap();
        tx.commit().unwrap();
        let (store, works) = (Mutex::new(store), Works::default());
        let does = works.of(&store, ["session:a".to_string()].iter()).remove("session:a").unwrap();
        assert_eq!(does.now.as_deref(), Some("runs make password=[secret removed: password]"));
        assert_eq!(does.to_do[0].text, "Docs password=[secret removed: password]");
        assert!(works.of(&store, [].iter()).is_empty());

        let mut told = serde_json::to_value(LiveSession { does, ..LiveSession::default() }).unwrap();
        told.as_object_mut().unwrap().remove("does");
        assert_eq!(
            serde_json::from_value::<LiveSession>(told).unwrap().does,
            Does::default(),
            "an older AgentMind does not say it"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
