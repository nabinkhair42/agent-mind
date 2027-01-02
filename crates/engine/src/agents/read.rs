use super::folders::Folders;
use super::{Agents, LONG, LOOK, PAUSE, SELDOM, SOON, safely, wait};
use crate::error::Res;
use crate::graph::Agent;
use crate::import::{self, Failed, RETRY};
use agentmind::ingest::{Ingester, newest_first, session_of};
use agentmind::opencode::{Database, Session};
use agentmind::store::{Store, held};
use agentmind::usage;
use agentmind_messaging as messaging;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// For others that want to write into the graph: SQLite looks every 100 ms whether it can.
const LET_IN: Duration = Duration::from_millis(110);

/// Sessions are separate too, so that the engine can stop or let others write between them.
enum Source<'a> {
    File(Agent),
    Session(&'a Database, &'a Session),
}

impl Source<'_> {
    fn agent(&self) -> Agent {
        match self {
            Self::File(agent) => *agent,
            Self::Session(..) => Agent::OpenCode,
        }
    }
}

pub(super) struct Look {
    updated: Vec<Agent>,
    /// It ended before its end, so that what open sessions say does not wait.
    more: bool,
    took: Duration,
}

/// `worked` also hears whether more says so than a line in the middle of a turn.
pub(super) fn read(
    folders: &Folders,
    agents: &Agents,
    worked: &impl Fn(&[Agent], bool),
    changed: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let mut reader = Reader::new(folders, agents)?;
    loop {
        let Some(Look { updated, more, took }) = reader.look(woken)? else { return Ok(()) };
        // Before the window hears of it, so that it reads the new messages with the follow-ups that they are (issue 110).
        if !updated.is_empty()
            && let Err(e) = messaging::link(&reader.store)
        {
            eprintln!("agentmind: could not find the follow-ups in the record: {e}");
        }
        let (first, ended) = reader.note_end(more)?;
        // The window holds its list until it hears that an import ended.
        if !updated.is_empty() || first || ended {
            changed();
        }
        if !updated.is_empty() || first {
            let ended = updated.contains(&Agent::Claude) && reader.ended()?;
            worked(if first { &messaging::ASKED } else { &updated }, ended || first);
        }
        // After all else, and a little each time, so that what happens now is still read at once.
        if !more && reader.counts_now() {
            reader.count_tokens();
        }
        let rest = reader.rest(took)?;
        if !more && !wait(woken, if reader.counts_now() { LET_IN } else { rest }) {
            return Ok(());
        }
    }
}

pub(super) struct Reader<'a> {
    folders: &'a Folders,
    agents: &'a Agents,
    store: Store,
    ingester: Ingester,
    /// Since the import was last noted.
    new: HashSet<&'static str>,
    ask_opencode: Instant,
    /// When the last turn of each session of Claude Code ended that counted as working.
    ends: HashMap<String, String>,
    /// None when all are counted.
    count_at: Option<Instant>,
    unread: HashSet<String>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(folders: &'a Folders, agents: &'a Agents) -> Res<Self> {
        let mut store = Store::open(&folders.graph())?;
        let mut ingester = folders.reader();
        if let Err(e) = safely(|| Ok(ingester.move_quiet(&mut store)?)) {
            eprintln!("agentmind: sessions stay under the old names of their projects until the next start: {e}");
            ingester = folders.reader();
        }
        Ok(Self {
            folders,
            agents,
            store,
            ingester,
            new: HashSet::new(),
            ask_opencode: Instant::now(),
            ends: HashMap::new(),
            count_at: Some(Instant::now()),
            unread: HashSet::new(),
        })
    }

    /// None when the engine stops.
    pub(super) fn look(&mut self, woken: &Receiver<()>) -> Res<Option<Look>> {
        let (mut updated, mut last) = (Vec::new(), Instant::now());
        if held(&self.agents.reading).asked {
            self.begin_again(last)?;
        }
        let mut all = self.folders.transcripts();
        // A thread that Codex archived or unarchived has its file in the other place now, see `follow_moves`.
        match agentmind::follow_moves(&self.store.conn) {
            Ok(moved) => {
                let new: Vec<_> =
                    moved.into_iter().filter(|path| !all.iter().any(|(_, known)| known == path)).collect();
                all.extend(new.into_iter().map(|path| (Agent::Codex, path)));
            }
            Err(e) => eprintln!("agentmind: the files that Codex moved were not followed: {e}"),
        }
        // Only while much is read: afterwards hardly one changes in a look, and the order does not matter.
        if held(&self.agents.reading).before.is_some() || !self.agents.caught_up() {
            newest_first(&mut all);
        }
        let here = self.folders.found(&all);
        let found: Vec<Agent> = here.iter().map(|(agent, _)| *agent).collect();
        held(&self.agents.reading).here = here;
        // Only what the person said yes to, and what they began or went on with here (issue 90).
        let allowed = import::allowed(&self.store.conn, &found)?;
        let ours = messaging::begun_here(&self.store)?;
        let wanted = |agent: Agent, session: &str| allowed.contains(&agent) || ours.contains(session);
        let db = self.folders.opencode.join("opencode.db");
        let opencode = (allowed.contains(&Agent::OpenCode) || !ours.is_empty()).then(|| self.open_opencode(&db, last));
        let opencode = opencode.flatten();
        // Claude Code keeps sub-agents in a folder of this name. They come last, because there can be thousands, and after
        // an update all of them are read again.
        let helper = |path: &Path| path.iter().any(|part| part == "subagents");
        let all = all.into_iter().filter(|(agent, path)| wanted(*agent, &session_of(*agent, path)));
        let files = all.map(|(agent, path)| (path, Source::File(agent)));
        let (helpers, files): (Vec<_>, Vec<_>) = files.partition(|(path, _)| helper(path));
        let (begun, mut more, mut checked) = (Instant::now(), false, 0);
        self.note_files(&files, &helpers);
        let sessions = opencode.iter().flat_map(|open| {
            let sessions = open.sessions.iter().filter(|s| wanted(Agent::OpenCode, &s.id));
            sessions.map(|s| (db.join(&s.id), Source::Session(open, s)))
        });
        for (path, source) in files.into_iter().chain(sessions).chain(helpers) {
            if woken.try_recv() == Err(TryRecvError::Disconnected) {
                return Ok(None);
            }
            checked += matches!(source, Source::File(_)) as usize;
            if self.waits(&path, checked) {
                continue;
            }
            if self.read_one(&path, &source) {
                if !updated.contains(&source.agent()) {
                    updated.push(source.agent());
                }
                // What open sessions say must not wait for all of them.
                more = helper(&path) && begun.elapsed() > LONG;
            }
            // The first scan can take minutes, so this lets others in.
            if last.elapsed() > Duration::from_secs(1) {
                import::note(&self.store.conn, &mut self.new)?;
                sleep(LET_IN);
                last = Instant::now();
            }
            if more {
                break;
            }
        }
        import::note(&self.store.conn, &mut self.new)?;
        Ok(Some(Look { updated, more, took: begun.elapsed() }))
    }

    fn begin_again(&mut self, now: Instant) -> Res<()> {
        let before = import::sessions(&self.store.conn)?;
        import::forget_looks(&self.store.conn)?;
        self.ingester = self.folders.reader(); // It remembers the same in memory.
        self.ask_opencode = now;
        let mut reading = held(&self.agents.reading);
        (reading.asked, reading.before) = (false, Some(before));
        reading.failed.values_mut().for_each(|failed| failed.tried = None);
        Ok(())
    }

    fn open_opencode(&mut self, db: &Path, now: Instant) -> Option<Database> {
        if self.ask_opencode > now {
            return None;
        }
        // Version 1 has no quick way to say what changed: with 3,000 sessions it takes a fifth of a second.
        let (opencode, rest) = match safely(|| Ok(Database::open(db)?)) {
            Ok(opencode) => {
                let there: HashSet<PathBuf> =
                    opencode.iter().flat_map(|open| &open.sessions).map(|s| db.join(&s.id)).collect();
                held(&self.agents.reading).failed.retain(|path, _| there.contains(path) || !path.starts_with(db));
                // While somebody works with it, what it does matters more.
                let open = self.agents.keeper.live().values().any(|open| open.agent == Agent::OpenCode.name());
                (opencode, (now.elapsed() * if open { 10 } else { 100 }).min(10 * PAUSE))
            }
            Err(e) => {
                eprintln!("agentmind: skipped OpenCode's database: {e}");
                held(&self.agents.reading).failed.insert(db.into(), Failed::new(db, "Its database cannot be read."));
                (None, RETRY)
            }
        };
        self.ask_opencode = Instant::now() + rest;
        opencode
    }

    fn note_files(&self, files: &[(PathBuf, Source)], helpers: &[(PathBuf, Source)]) {
        let all = files.len() + helpers.len();
        let mut reading = held(&self.agents.reading);
        if !reading.failed.is_empty() {
            // OpenCode's sessions are in no file, and not looked at each time.
            let there: HashSet<&Path> = files.iter().chain(helpers).map(|(path, _)| path.as_path()).collect();
            reading.failed.retain(|path, _| there.contains(path.as_path()) || path.starts_with(&self.folders.opencode));
        }
        let progress = reading.progress.map_or(0, |(checked, _)| checked.min(all));
        reading.progress = (reading.before.is_some() || !self.agents.caught_up()).then_some((progress, all));
    }

    /// `checked` is how many files were.
    fn waits(&self, path: &Path, checked: usize) -> bool {
        let mut reading = held(&self.agents.reading);
        if let Some((shown, _)) = &mut reading.progress {
            // After a break for the open sessions it begins again, and soon gets to where it was.
            *shown = checked.max(*shown);
        }
        reading.failed.get(path).is_some_and(|failed| failed.waits(path))
    }

    fn read_one(&mut self, path: &Path, source: &Source) -> bool {
        let done = safely(|| {
            Ok(match source {
                Source::File(agent) => self.ingester.file(&mut self.store, *agent, path),
                Source::Session(open, session) => open.read(&mut self.ingester, &mut self.store, session),
            })
        });
        if done.is_err() {
            self.ingester = self.folders.reader(); // It may be left half changed by the panic.
        }
        match done.and_then(|done| Ok(done?)) {
            Ok(some) => {
                held(&self.agents.reading).failed.remove(path);
                if some {
                    self.new.insert(source.agent().name());
                }
                some
            }
            Err(e) => {
                eprintln!("agentmind: skipped {:?}: {e}", path.file_name().unwrap_or_default());
                if let Some(why) = import::why(&e) {
                    let failed = Failed::new(path, why);
                    held(&self.agents.reading).failed.insert(path.into(), failed);
                }
                false
            }
        }
    }

    /// Returns whether this was the first look at everything, and whether an import that the person asked for ended.
    fn note_end(&mut self, more: bool) -> Res<(bool, bool)> {
        let agents = self.agents;
        let found = if !more && held(&agents.reading).before.is_some() {
            Some(import::sessions(&self.store.conn)?)
        } else {
            None
        };
        let first = !more && !agents.caught_up.swap(true, Ordering::Relaxed);
        if !more {
            let mut reading = held(&agents.reading);
            reading.progress = None;
            if let Some((now, before)) = found.zip(reading.before.take()) {
                reading.found = Some(now.saturating_sub(before));
            }
        }
        *held(&agents.doing) = self.ingester.doing();
        Ok((first, found.is_some()))
    }

    /// Whether a session that its list calls working wrote down the end of a turn since the last look. Without the
    /// add-on nothing else says so.
    fn ended(&mut self) -> Res<bool> {
        let live = self.agents.keeper.live();
        let works = live.iter().filter(|(_, open)| open.agent == Agent::Claude.name() && open.busy == Some(true));
        let sql = "SELECT coalesce(max(ended), '') FROM turn_time WHERE owner = ?1";
        let mut stmt = self.store.conn.prepare_cached(sql)?;
        let now = works.map(|(id, _)| Ok((id.clone(), stmt.query_row([id], |r| r.get(0))?)));
        let now: HashMap<String, String> = now.collect::<Res<_>>()?;
        let new = now.iter().any(|(id, end)| !end.is_empty() && self.ends.get(id).is_some_and(|last| last != end));
        self.ends = now;
        Ok(new)
    }

    fn counts_now(&self) -> bool {
        self.count_at.is_some_and(|at| at <= Instant::now())
    }

    fn count_tokens(&mut self) {
        self.count_at = match safely(|| Ok(usage::fill(&mut self.store, Duration::from_secs(1), &mut self.unread)?)) {
            Ok(true) => self.count_at,
            Ok(false) if self.unread.is_empty() => None,
            Ok(false) => {
                self.unread.clear();
                Some(Instant::now() + RETRY)
            }
            Err(e) => {
                eprintln!("agentmind: could not count the tokens of old sessions: {e}");
                Some(Instant::now() + RETRY)
            }
        };
    }

    fn rest(&self, took: Duration) -> Res<Duration> {
        let works = self.agents.keeper.live().values().any(|open| open.busy == Some(true));
        // One that just took a follow-up may not say yet that it works.
        let works = works
            || messaging::standing(&self.store)?.iter().any(|one| matches!(one.status.as_str(), "sending" | "given"));
        // With very many transcripts a look takes longer, and must not become all that this computer does.
        Ok(if works { SOON.max(took * 10) } else { LOOK.max(took * 20) }.min(SELDOM))
    }
}
