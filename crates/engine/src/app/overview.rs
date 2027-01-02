use super::accounts::accounts_there;
use super::begin::starts_there;
use super::suggested::on;
use super::wishes::{Wishes, wishes};
use super::work::shown_path;
use super::{App, Followup, HERE, Reply, SessionMarks, hide, text};
use crate::graph::{self, Agent, Coming, Paused, Session, Starter, State, Waits, Worktree};
use crate::keeper::{self, About, Asked};
use crate::states::note_blocked;
use crate::team::{began_here, began_on, last_open_on, system_of, worktrees_on};
use crate::worktrees;
use agentmind::store::{Store, Waiting, held};
use agentmind::team::from_computer;
use agentmind::turns::{self, Rights};
use agentmind::{attached, pictures};
use agentmind_messaging::{self as messaging, Approval, Blocked, facts::GoesOn};
use agentmind_sync::{Began, Link, LiveSession, Near, Wants};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Overview {
    pub sessions: Vec<Arc<Session>>,
    /// No list has them, but one can be open on the page.
    pub apart: Vec<Arc<Session>>,
    pub projects: Vec<String>,
    /// In local time.
    pub today: String,
    /// Of local time, in seconds east of UTC.
    pub offset: i64,
    /// What agents want and only a person can allow, here and on the other devices, the oldest first.
    pub approvals: Vec<Approval>,
    pub wishes: Wishes,
    /// Names, moved projects and the archive, of the sessions of every device. None until they were read.
    pub marks: Option<SessionMarks>,
}

impl App {
    /// None before the first one. Waits for nothing, so the window can ask while it opens.
    pub fn seen(&self) -> Option<Overview> {
        held(&self.seen).clone()
    }

    /// Who asks while it is being read gets that one.
    pub fn first(&self) -> Reply<Overview> {
        let _opening = held(&self.opening);
        self.seen().map_or_else(|| self.overview(), Ok)
    }

    pub fn overview(&self) -> Reply<Overview> {
        let graph = self.graph()?;
        let silent = self.agents.keeper.silent();
        let (live, near) = self.live()?;
        let mut sessions = graph.sessions(&live).map_err(text)?;
        let store = graph.list();
        self.load_skills(&store);
        let agents_working = graph::agents_working(&store.conn, &live).map_err(text)?;
        let computers = store.computers().map_err(text)?;
        *held(&self.numbers) = computers.iter().map(|(n, (id, _))| (*n, id.clone())).collect();
        let mut left = HashMap::from([(HERE.to_string(), self.subscriptions_on(&store.conn, None)?)]);
        for near in &near {
            left.insert(near.peer.id.clone(), self.subscriptions_on(&store.conn, Some(&near.peer.id))?);
        }
        *held(&self.left) = left;
        let mut queues = self.agents.queues(&store).map_err(text)?;
        let rights = turns::rights(&store.conn).map_err(text)?;
        let (paused, resumes) = (self.agents.paused(&store, &live).map_err(text)?, self.agents.resumes());
        let removed = store.removed().map_err(text)?;
        let coming = messaging::coming(&store).map_err(text)?;
        let mut teammates = Teammates {
            store: &store,
            computers: &computers,
            near: &near,
            removed: &removed,
            last_open: HashMap::new(),
            worktrees: HashMap::new(),
            began: HashMap::new(),
            systems: HashMap::new(),
        };
        // Many sessions share a few folders.
        let mut there: HashMap<PathBuf, bool> = HashMap::new();
        let homes = self.folders.homes();
        let trees = worktrees::removed(&store).map_err(text)?;
        let mut leads = store.leads().map_err(text)?;
        let always = messaging::always(&store).map_err(text)?;
        let starters = messaging::starters(&store).map_err(text)?;
        // A starter that is not here, or not shown, is none, so never a wrong one.
        let titles: HashMap<_, _> =
            sessions.iter().map(|session| (session.id.clone(), session.title.clone())).collect();
        for session in &mut sessions {
            session.lead = leads.remove(&session.id);
            let by = starters.get(&session.id).cloned().or_else(|| teammates.began(&session.id));
            session.started_by = by.and_then(|id| Some(Starter { title: titles.get(&id)?.clone(), id }));
            session.starts |= always.contains(session.id.trim_start_matches("session:"));
            if let Some(tree) = &mut session.worktree {
                tree.ours = self.made(&tree.root);
            }
            let open = live.get(&session.id);
            let theirs =
                open.and_then(|open| open.paused.as_ref()).and_then(|p| Some((turns::Why::named(&p.why)?, p.until, 0)));
            let pause = paused.get(&session.id).map(|p| (p.why, p.until, p.since)).or(theirs);
            session.paused =
                pause.map(|(why, until, _)| Paused::new(&store.conn, why, until)).transpose().map_err(text)?;
            let bare = session.id.trim_start_matches("session:").to_string();
            session.resumes = resumes.contains_key(&bare);
            session.agents_working = agents_working.get(&session.id).copied().unwrap_or(0);
            session.waits_there = match (open, pause, session.agent) {
                (Some(open), Some((turns::Why::Stopped, _, since)), Some(agent)) => {
                    messaging::facts::waits_there(agent, &bare, open.started_at, since)
                }
                _ => false,
            };
            let mut asked = Asked::Yes;
            if from_computer(&session.id).and_then(|n| computers.get(&n)).is_some() {
                asked = teammates.describe(session, open);
            } else if let (true, Some(agent)) = (session.closed, session.agent) {
                match silent.get(agent.name()) {
                    Some(None) => asked = Asked::NotYet,
                    Some(Some(last)) => {
                        asked = Asked::Silent;
                        session.was = last.get(&session.id).map(was);
                    }
                    None => asked = self.finished_here(session, agent, &store, &rights, &mut there)?,
                }
            } else if session.state == State::Elsewhere {
                asked = Asked::Away;
            }
            if session.computer.is_none() {
                session.moves &= self.agents.moves(session.agent);
                session.coming = coming.get(&bare).map(come);
                // The next message uses the login of the program that has it open.
                if let (Some(agent), Some(_), Some(_)) = (session.agent, open, &session.account)
                    && let Some(there) =
                        messaging::accounts::login_there(&store, &self.folders.data, &bare).map_err(text)?
                {
                    session.account = held(&self.accounts).login(agent, there.as_deref());
                }
                if open.is_none() && asked == Asked::Yes {
                    session.removed = session.folder.as_deref().and_then(|folder| worktrees::left_of(&trees, folder));
                }
                if let Some(agent) = session.agent {
                    session.copies = messaging::copies(&store, &homes, agent, &bare, open.is_some()).map_err(text)?;
                }
            }
            if session.agent == Some(Agent::Copilot) {
                session.in_vscode = match open {
                    Some(open) => !open.ours,
                    None if session.computer.is_none() => !messaging::says_who(&store, &bare).map_err(text)?,
                    None => false,
                };
            }
            let queue = queues.remove(&session.id).unwrap_or_default();
            let about = About {
                open,
                asked,
                starts: queue.iter().any(|q| q.sending && q.given.is_none() && q.to.is_none()),
                paused: pause.map(|(why, ..)| why),
                helpers: session.agents_working,
                works: self.agents.keeper.page(&session.id),
            };
            session.state = keeper::state(&about);
            session.closed = open.is_none();
            session.needs_you.take_if(|_| session.state != State::NeedsYou);
            show_queue(session, &queue);
            // Those of some agents are only found to be open when a message goes.
            let refused = session.failed.as_deref().is_some_and(messaging::facts::is_elsewhere);
            session.moves |= refused && session.goes_on && teammates.moves(session);
            session.in_app = (refused || session.comes()) && messaging::facts::in_app(&store, &bare);
        }
        self.choices.settle(&sessions);
        if let Err(e) = graph.note_shown(&store, || note_blocked(&store, &sessions)) {
            eprintln!("agentmind: the list of sessions was not noted: {e}");
        }
        let mut sessions = graph.chats(&store.conn, sessions).map_err(text)?;
        show_waits(&mut sessions, store.waiting().map_err(text)?);
        let projects = graph::projects(&store.conn).map_err(text)?;
        let (today, offset) = (graph::today(&store.conn).map_err(text)?, graph::offset(&store.conn).map_err(text)?);
        let apart = apart(&computers, &removed, &near);
        let (apart, sessions): (Vec<_>, Vec<_>) =
            sessions.into_iter().map(Arc::new).partition(|s| from_computer(&s.id).is_some_and(|n| apart.contains(&n)));
        let mut approvals = messaging::approvals(&store).map_err(text)?;
        for near in near.iter().filter(|near| near.link.online()) {
            // Without an id here, it was removed from the team a moment ago.
            approvals.extend(near.live.approvals.iter().take(50).filter_map(|one| approval_there(&store, near, one)));
        }
        approvals.sort_by(|a, b| a.at.cmp(&b.at));
        let marks = &self.team.marks;
        marks.load(&store, &self.folders.data);
        marks.follow(&sessions);
        let numbers = computers.iter().map(|(n, (id, _))| (id.clone(), *n)).collect();
        let marks = marks.said(&numbers);
        let overview = Overview { sessions, apart, projects, today, offset, approvals, wishes: wishes(&store)?, marks };
        *held(&self.seen) = Some(overview.clone());
        Ok(overview)
    }

    /// Until its agent has said whether it goes on, nobody may read a "no" from it. `there` remembers which folders
    /// exist.
    fn finished_here(
        &self,
        session: &mut Session,
        agent: Agent,
        store: &Store,
        rights: &HashMap<String, Rights>,
        there: &mut HashMap<PathBuf, bool>,
    ) -> Reply<Asked> {
        let id = session.id.trim_start_matches("session:");
        let itself = messaging::runs_itself(store, id).map_err(text)?;
        let needs_file = match messaging::facts::way_on(agent, itself) {
            GoesOn::Alone(in_vscode) => {
                session.goes_on = messaging::starts_again(store, id).map_err(text)?;
                session.needs_app = session.goes_on && in_vscode && !self.agents.vscode_runs();
                return Ok(Asked::Yes);
            }
            GoesOn::Together(needs_file) => needs_file,
        };
        let Some(goes_on) = self.agents.goes_on(agent) else { return Ok(Asked::NotYet) };
        match goes_on {
            Ok(true)
                if session
                    .folder
                    .as_ref()
                    .is_some_and(|folder| !*there.entry(folder.clone()).or_insert_with(|| folder.is_dir())) =>
            {
                session.blocked = Some(Blocked::FolderGone.to_string());
            }
            Ok(true) if needs_file && !messaging::has_transcript(store, id).map_err(text)? => {
                session.blocked = Some(Blocked::TranscriptGone.to_string());
            }
            Ok(goes_on) => session.goes_on = goes_on,
            Err(why) => session.blocked = Some(why.to_string()),
        }
        session.rights = rights.get(id).copied().filter(|_| session.goes_on);
        Ok(Asked::Yes)
    }
}

/// What a session waits for says more than who waits for it.
pub(super) fn show_waits(sessions: &mut [Session], mut waiting: Vec<Waiting>) {
    waiting.retain(|one| !one.read || sessions.iter().any(|session| session.is(&one.whom) && session.works()));
    for session in sessions {
        let waits = waiting.iter().find(|one| session.is(&one.who)).map(|one| Waits::For(one.whom.clone()));
        let by = || waiting.iter().find(|one| session.is(&one.whom)).map(|one| Waits::By(one.who.clone()));
        session.waits = waits.or_else(by);
    }
}

/// Only what the person and their teammates wrote is counted: words of an agent are in no queue of theirs, so the board
/// and the sidebar never count them and never say that one of them failed. The sign tells the page all the same that
/// the queue changed, because otherwise nothing of such a row would reach it (issue 118).
pub(super) fn show_queue(session: &mut Session, queue: &[Followup]) {
    session.queue_sign = sign(queue);
    let queue: Vec<&Followup> = queue.iter().filter(|q| q.by.is_none()).collect();
    session.queued = queue.iter().filter(|q| q.failed.is_none()).count();
    session.failed = queue.last().and_then(|q| q.failed.clone());
    let shown = if session.failed.is_some() { queue.last() } else { queue.iter().find(|q| q.failed.is_none()) };
    session.followup = shown.map(|q| attached::brief(pictures::words(&pictures::noted(&q.text))).into_owned());
}

/// Every row with what a person can see of its state. The words themselves are in the detail, which the page reads again
/// once this is another one.
fn sign(queue: &[Followup]) -> u64 {
    let mut sign = std::hash::DefaultHasher::new();
    for q in queue {
        let now = q.given.map(|given| given == messaging::Given::Now);
        (q.id, q.failed.as_deref(), q.sending, now, q.text.len()).hash(&mut sign);
    }
    sign.finish()
}

/// Its session is named as the graph here knows it, and so `App::answer_approval` finds the device.
fn approval_there(store: &Store, near: &Near, one: &Wants) -> Option<Approval> {
    let session = store.theirs(&near.peer.id, &one.session).ok()?;
    let what = match &one.leads {
        Some(student) => messaging::Wants::Lead { student: student.clone() },
        // The plan says all of it.
        None => messaging::Wants::Start(Box::default()),
    };
    Some(Approval {
        id: one.id,
        session: session.trim_start_matches("session:").into(),
        what,
        plan: one.plan.clone().map(|plan| on(&near.peer, plan)),
        program: String::new(),
        known: false,
        waits: true,
        at: one.at.clone(),
    })
}

/// None for a device with an older AgentMind.
fn coming_there(near: &Near) -> Option<&BTreeMap<String, Option<String>>> {
    near.live.coming.as_ref().filter(|_| near.link.online())
}

fn come(why: &Option<String>) -> Coming {
    why.as_deref().map_or(Coming::Waits, |why| Coming::Failed(hide(why)))
}

struct Teammates<'a> {
    store: &'a Store,
    computers: &'a HashMap<i64, (String, String)>,
    near: &'a [Near],
    removed: &'a [String],
    last_open: HashMap<&'a str, Option<BTreeMap<String, Option<String>>>>,
    worktrees: HashMap<&'a str, BTreeMap<String, Option<String>>>,
    began: HashMap<&'a str, BTreeMap<String, Began>>,
    systems: HashMap<&'a str, Option<String>>,
}

impl<'a> Teammates<'a> {
    fn began(&mut self, session: &str) -> Option<String> {
        let (n, own) = session.strip_prefix("session:@")?.split_once('/')?;
        let n = n.parse().ok()?;
        let (computer, _) = self.computers.get(&n)?;
        let began = self.began.entry(computer).or_insert_with(|| began_on(self.store, computer));
        began_here(began, n, own, self.computers)
    }

    fn describe(&mut self, session: &mut Session, open: Option<&LiveSession>) -> Asked {
        let found = from_computer(&session.id).and_then(|n| self.computers.get(&n));
        let Some((computer, name)) = found else { return Asked::Away };
        let near = self.near.iter().find(|near| near.peer.id == *computer);
        let id = session.id.clone();
        let own = own_id(&id);
        let branch = self.worktrees.entry(computer).or_insert_with(|| worktrees_on(self.store, computer)).get(own);
        session.worktree = branch.map(|branch| Worktree {
            root: PathBuf::new(),
            main: None,
            branch: branch.as_deref().map(shown_path),
            ours: false,
        });
        let mut asked = Asked::Yes;
        if open.is_none() {
            match near.filter(|near| near.link.online()) {
                Some(near) if near.live.unknown.iter().any(|unknown| unknown == own) => {
                    (asked, session.was) = (Asked::Silent, Some(State::Ready));
                }
                Some(near) => asked = finished_there(session, near),
                None => {
                    asked = Asked::Away;
                    session.blocked = self.out_of_reach(own, computer, name, near.map(|near| &near.link));
                }
            }
        }
        // An older AgentMind takes neither an answer nor a mode from everybody.
        session.answers &= near.is_some_and(|near| near.live.modes);
        if let Some(near) = near.filter(|near| near.link.online()) {
            let live = &near.live;
            session.older = !live.does_all;
            session.others = starts_there(near);
            session.starts = live.starts_alone.iter().any(|id| id == own);
            if let Some(agent) = session.agent {
                let copies = messaging::facts::copies_there(agent, open.is_some());
                session.copies = live.does_all && copies.unwrap_or_else(|| live.copies.iter().any(|id| id == own));
                let account = live.whose.get(own);
                session.account =
                    account.and_then(|id| accounts_there(near, agent).into_iter().find(|login| login.id == *id));
            }
        }
        session.coming = near.and_then(coming_there).and_then(|coming| coming.get(own_id(&session.id))).map(come);
        let able = self.moves(session);
        (session.moves, session.ours) = (session.moves && able, session.ours && able);
        session.shows = near.is_some_and(|near| near.live.shows == Some(true));
        // An older AgentMind that calls this device its own takes a mode from it. One before that lets everything wait.
        session.foreign = near.is_some_and(|near| near.live.joined.is_some() && !near.live.modes);
        session.system = self
            .systems
            .entry(computer)
            .or_insert_with(|| {
                match near.filter(|near| near.link.online()) {
                    // Empty from an older AgentMind that opens no terminal for this device.
                    Some(near) => near.live.system.clone().filter(|system| !system.is_empty()),
                    None => system_of(self.store, computer).or(Some(String::new())),
                }
            })
            .clone();
        session.computer = Some(name.clone());
        asked
    }

    /// Whether its device lets this one say where a session goes on.
    fn moves(&self, session: &Session) -> bool {
        let there = from_computer(&session.id).and_then(|n| self.computers.get(&n));
        there.is_none_or(|(id, _)| self.near.iter().find(|near| near.peer.id == *id).and_then(coming_there).is_some())
    }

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

pub(super) fn finished_there(session: &mut Session, near: &Near) -> Asked {
    let own = own_id(&session.id);
    let agent = session.agent.or(numbered(&session.id));
    if agent.is_some_and(|agent| near.live.looks.iter().any(|name| name == agent.name())) {
        return Asked::NotYet;
    }
    session.goes_on = agent.is_some_and(|agent| near.live.goes_on.iter().any(|name| name == agent.name()));
    if session.goes_on && near.live.refuses.iter().any(|refused| refused == own) {
        (session.goes_on, session.blocked) = (false, Some(messaging::REFUSED.into()));
    }
    let stuck = near.live.stuck.iter().find(|(_, stuck)| stuck.iter().any(|stuck| stuck == own));
    if let Some(why) = stuck.and_then(|(why, _)| Blocked::named(why)).filter(|_| session.goes_on) {
        (session.goes_on, session.blocked) = (false, Some(why.to_string()));
    }
    if stuck.is_some_and(|(why, _)| why == messaging::facts::NO_COPILOT) {
        session.blocked = Some(messaging::facts::NO_COPILOT.into());
    }
    session.goes_on |= near.live.again.iter().any(|again| again == own);
    Asked::Yes
}

fn was(last: &LiveSession) -> State {
    keeper::state(&About { open: Some(last), asked: Asked::Yes, starts: false, paused: None, helpers: 0, works: None })
}

pub(super) fn own_id(session: &str) -> &str {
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
    (id.len() == 36 && id[14] == b'7').then_some(messaging::facts::NUMBERS)
}
