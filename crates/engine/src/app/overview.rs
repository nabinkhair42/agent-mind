//! Everything the first screen shows at once.

use super::begin::starts_there;
use super::work::shown_path;
use super::{App, Followup, Reply, text};
use crate::graph::{self, Agent, Paused, Session, State, Worktree};
use crate::states::note_blocked;
use crate::team::{last_open_on, worktrees_on};
use crate::worktrees;
use agentmind::pictures::{self};
use agentmind::store::Store;
use agentmind::team::from_computer;
use agentmind::turns::{self, Rights};
use agentmind_messaging as messaging;
use agentmind_messaging::Blocked;
use agentmind_sync::Link;
use agentmind_sync::Near;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Overview {
    /// Latest activity first.
    pub sessions: Vec<Arc<Session>>,
    /// Sessions of computers that this one is not connected to any more. No list has them, but one can be open on the page.
    pub apart: Vec<Arc<Session>>,
    pub projects: Vec<String>,
    /// The local date, to leave it out of today's times.
    pub today: String,
    /// The numbers of the other computers that the person called their own.
    pub own: Vec<i64>,
}

impl Overview {
    /// Whether a session runs on a computer of this person, and not on a teammate's.
    pub fn is_mine(&self, session: &Session) -> bool {
        from_computer(&session.id).is_none_or(|n| self.own.contains(&n))
    }
}

impl App {
    pub fn overview(&self) -> Reply<Overview> {
        let graph = self.graph()?;
        let silent = self.agents.silent();
        let (live, near) = self.live()?;
        let mut sessions = graph.sessions(&live).map_err(text)?;
        let store = graph.list();
        let agents_working = graph::agents_working(&store.conn, &live).map_err(text)?;
        let computers = store.computers().map_err(text)?;
        let mut queues = self.agents.queues(&store).map_err(text)?;
        let rights = turns::rights(&store.conn).map_err(text)?;
        let (paused, resumes) = (self.agents.paused(&store, &live).map_err(text)?, self.agents.resumes());
        let removed = store.removed().map_err(text)?;
        let mut teammates = Teammates {
            store: &store,
            computers: &computers,
            near: &near,
            removed: &removed,
            last_open: HashMap::new(),
            worktrees: HashMap::new(),
        };
        // Many sessions share a few folders.
        let mut there: HashMap<PathBuf, bool> = HashMap::new();
        let homes = self.folders.homes();
        let trees = worktrees::removed(&store).map_err(text)?;
        for session in &mut sessions {
            if let Some(tree) = &mut session.worktree {
                tree.ours = self.made(&tree.root);
            }
            let theirs = live
                .get(&session.id)
                .and_then(|open| open.paused.as_ref())
                .and_then(|p| Some((turns::Why::named(&p.why)?, p.until)));
            let pause = paused.get(&session.id).map(|p| (p.why, p.until)).or(theirs);
            session.paused =
                pause.map(|(why, until)| Paused::new(&store.conn, why, until)).transpose().map_err(text)?;
            session.resumes = resumes.contains_key(session.id.trim_start_matches("session:"));
            session.agents_working = agents_working.get(&session.id).copied().unwrap_or(0);
            if from_computer(&session.id).and_then(|n| computers.get(&n)).is_some() {
                teammates.describe(session);
            } else if session.state == State::Finished
                && let Some(last) = session.agent.and_then(|agent| silent.get(agent.name()))
            {
                session.state = if last.is_some() { State::Unknown } else { State::Looking };
                session.was_open = last.as_ref().is_some_and(|last| last.contains_key(&session.id));
            } else if let (State::Finished, Some(agent)) = (session.state, session.agent) {
                self.finished_here(session, agent, &store, &rights, &mut there)?;
            }
            if session.state == State::Finished && session.computer.is_none() {
                session.removed = session.folder.as_deref().and_then(|folder| worktrees::left_of(&trees, folder));
            }
            if session.computer.is_none()
                && let Some(agent) =
                    session.agent.filter(|agent| !matches!(agent, Agent::Claude | Agent::Codex | Agent::OpenCode))
            {
                let open = live.contains_key(&session.id);
                session.copies =
                    messaging::copies(&store, &homes, agent, session.id.trim_start_matches("session:"), open)
                        .map_err(text)?;
            }
            show_queue(session, &queues.remove(&session.id).unwrap_or_default());
        }
        if let Err(e) = note_blocked(&store, &sessions) {
            eprintln!("agentmind: why sessions cannot go on was not noted: {e}");
        }
        let sessions = graph.chats(&store.conn, sessions).map_err(text)?;
        let projects = graph::projects(&store.conn).map_err(text)?;
        let today = graph::today(&store.conn).map_err(text)?;
        let apart = apart(&computers, &removed, &near);
        let (apart, sessions) =
            sessions.into_iter().map(Arc::new).partition(|s| from_computer(&s.id).is_some_and(|n| apart.contains(&n)));
        let called_own = |id: &String| near.iter().any(|near| near.mine && near.peer.id == *id);
        let own = computers.iter().filter(|(_, (id, _))| called_own(id)).map(|(n, _)| *n).collect();
        Ok(Overview { sessions, apart, projects, today, own })
    }

    /// Whether a finished session of this computer goes on with a follow-up, or why it does not. Until its agent has said
    /// that, nobody may read a "no" from it. `there` remembers which folders exist.
    fn finished_here(
        &self,
        session: &mut Session,
        agent: Agent,
        store: &Store,
        rights: &HashMap<String, Rights>,
        there: &mut HashMap<PathBuf, bool>,
    ) -> Reply<()> {
        let id = session.id.trim_start_matches("session:");
        let itself = messaging::runs_itself(store, id).map_err(text)?;
        if !itself && !matches!(agent, Agent::Claude | Agent::Codex) {
            session.goes_on = messaging::starts_again(store, id).map_err(text)?;
            session.needs_app = session.goes_on && agent == Agent::Copilot && !self.agents.vscode_runs();
            return Ok(());
        }
        let Some(goes_on) = self.agents.goes_on(agent) else {
            session.state = State::Looking;
            return Ok(());
        };
        match goes_on {
            Ok(true)
                if session
                    .folder
                    .as_ref()
                    .is_some_and(|folder| !*there.entry(folder.clone()).or_insert_with(|| folder.is_dir())) =>
            {
                session.blocked = Some(Blocked::FolderGone.to_string());
            }
            Ok(true) if agent == Agent::Claude && !messaging::has_transcript(store, id).map_err(text)? => {
                session.blocked = Some(Blocked::TranscriptGone.to_string());
            }
            Ok(goes_on) => session.goes_on = goes_on,
            Err(why) => session.blocked = Some(why.to_string()),
        }
        session.rights = rights.get(id).copied().filter(|_| session.goes_on);
        Ok(())
    }
}

fn show_queue(session: &mut Session, queue: &[Followup]) {
    session.queued = queue.iter().filter(|q| q.failed.is_none()).count();
    session.failed = queue.last().and_then(|q| q.failed.clone());
    let shown = if session.failed.is_some() { queue.last() } else { queue.iter().find(|q| q.failed.is_none()) };
    session.followup = shown.map(|q| pictures::words(&pictures::noted(&q.text)).into());
}

/// What this computer knows of the others, to say how their sessions stand.
struct Teammates<'a> {
    store: &'a Store,
    computers: &'a HashMap<i64, (String, String)>,
    near: &'a [Near],
    removed: &'a [String],
    /// By computer, what `last_open_on` and `worktrees_on` said.
    last_open: HashMap<&'a str, Option<BTreeMap<String, Option<String>>>>,
    worktrees: HashMap<&'a str, BTreeMap<String, Option<String>>>,
}

impl<'a> Teammates<'a> {
    /// Fills in where a session of another computer runs, and whether it takes a follow-up.
    fn describe(&mut self, session: &mut Session) {
        let Some((computer, name)) = from_computer(&session.id).and_then(|n| self.computers.get(&n)) else { return };
        let near = self.near.iter().find(|near| near.peer.id == *computer);
        let own = own_id(&session.id);
        let branch = self.worktrees.entry(computer).or_insert_with(|| worktrees_on(self.store, computer)).get(own);
        session.worktree = branch.map(|branch| Worktree {
            root: PathBuf::new(),
            main: None,
            branch: branch.as_deref().map(shown_path),
            ours: false,
        });
        if session.state == State::Elsewhere {
            match near.filter(|near| near.link.online()) {
                Some(near) => finished_there(session, near),
                None => session.blocked = self.out_of_reach(own, computer, name, near.map(|near| &near.link)),
            }
        }
        if let Some(near) = near.filter(|near| near.mine && near.link.online()) {
            session.others = starts_there(near);
        }
        session.computer = Some(name.clone());
    }

    /// Why nothing can be sent to a session on a computer that is not online.
    fn out_of_reach(&mut self, own: &str, computer: &'a str, name: &str, link: Option<&Link>) -> Option<String> {
        match link {
            _ if self.removed.iter().any(|removed| removed == computer) => Some(format!("{name} is no longer in the team.")),
            Some(link) if link.apart() || matches!(link, Link::Stopped(_)) => link.problem(name),
            // What is not known does not keep anybody from writing.
            _ => self.last_open.entry(computer).or_insert_with(|| last_open_on(self.store, computer)).as_ref().and_then(|open| {
                open.get(own).cloned().unwrap_or_else(|| {
                    Some(format!("Closed there. This session was finished when {name} was last online. Open it again there to send a follow-up."))
                })
            }),
        }
    }
}

/// A session that is not open on its computer, which is online: whether it goes on with a follow-up, or why it does not.
pub(super) fn finished_there(session: &mut Session, near: &Near) {
    let own = own_id(&session.id);
    let agent = session.agent.or(numbered(&session.id));
    if agent.is_some_and(|agent| near.live.looks.iter().any(|name| name == agent.name())) {
        session.state = State::Looking;
        return;
    }
    session.state = State::Finished;
    session.goes_on = agent.is_some_and(|agent| near.live.goes_on.iter().any(|name| name == agent.name()));
    if session.goes_on && near.live.refuses.iter().any(|refused| refused == own) {
        (session.goes_on, session.blocked) = (false, Some(messaging::REFUSED.into()));
    }
    let stuck = near.live.stuck.iter().find(|(_, stuck)| stuck.iter().any(|stuck| stuck == own));
    if let Some(why) = stuck.and_then(|(why, _)| Blocked::named(why)).filter(|_| session.goes_on) {
        (session.goes_on, session.blocked) = (false, Some(why.to_string()));
    }
    session.goes_on |= near.mine && near.live.again.iter().any(|again| again == own);
}

/// The id that a teammate's session has on its own computer.
fn own_id(session: &str) -> &str {
    session.split_once('/').map_or("", |(_, there)| there)
}

/// The numbers of the computers that were removed or disconnected, here or there.
pub(super) fn apart(computers: &HashMap<i64, (String, String)>, removed: &[String], near: &[Near]) -> HashSet<i64> {
    let apart = |id: &String| removed.contains(id) || near.iter().any(|near| near.peer.id == *id && near.link.apart());
    computers.iter().filter(|(_, (id, _))| apart(id)).map(|(n, _)| *n).collect()
}

/// The agent of a teammate's finished session, which its computer does not name: only Codex numbers its sessions by time.
// shortcut: this tells Codex from all others and no more, have the computers send the agent when others go on too.
fn numbered(session: &str) -> Option<Agent> {
    let id = session.rsplit('/').next().unwrap_or_default().as_bytes();
    (id.len() == 36 && id[14] == b'7').then_some(Agent::Codex)
}
