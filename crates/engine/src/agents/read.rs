//! Reads what is new in the transcripts, again and again.

use super::folders::Folders;
use super::{Agents, LONG, LOOK, PAUSE, SOON, safely, wait};
use crate::error::Res;
use crate::graph::Agent;
use crate::import::{self, Failed, RETRY};
use agentmind::ingest::Ingester;
use agentmind::opencode::{Database, Session};
use agentmind::store::{Store, held};
use agentmind::usage;
use agentmind_messaging as messaging;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

/// For others that want to write into the graph: SQLite looks every 100 ms whether it can.
const LET_IN: Duration = Duration::from_millis(110);

/// One thing to read. Sessions are separate too, so that the engine can stop or let others write between them.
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

/// What one look at all transcripts brought.
struct Look {
    /// The agents that did something.
    updated: Vec<Agent>,
    /// It ended before its end, so that what open sessions say does not wait.
    more: bool,
    took: Duration,
}

/// `worked` hears which agents did something, and whether more says so than a line in a transcript.
pub(super) fn read(
    folders: &Folders,
    agents: &Agents,
    worked: &impl Fn(&[Agent], bool),
    changed: &impl Fn(),
    woken: &Receiver<()>,
) -> Res<()> {
    let mut reader = Reader::new(folders, agents)?;
    loop {
        let Some(Look { mut updated, more, took }) = reader.look(woken)? else { return Ok(()) };
        let first = reader.note_end(more)?;
        if !updated.is_empty() || first {
            changed();
        }
        let signs = messaging::signs(&folders.data);
        let signed = std::mem::replace(&mut reader.signs, signs) != signs;
        if signed && !updated.contains(&Agent::Claude) {
            updated.push(Agent::Claude);
        }
        if !updated.is_empty() || first {
            worked(if first { &messaging::ASKED } else { &updated }, signed || first);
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

struct Reader<'a> {
    folders: &'a Folders,
    agents: &'a Agents,
    store: Store,
    ingester: Ingester,
    /// The agents that brought something since the import was last noted.
    new: HashSet<&'static str>,
    ask_opencode: Instant,
    /// What the Claude Code mod left when it was last looked at.
    signs: (usize, Option<SystemTime>),
    /// When to count more tokens of old sessions. None when all are counted.
    count_at: Option<Instant>,
    /// Old sessions whose tokens could not be counted.
    unread: HashSet<String>,
}

impl<'a> Reader<'a> {
    fn new(folders: &'a Folders, agents: &'a Agents) -> Res<Self> {
        let mut store = Store::open(&folders.graph())?;
        let mut ingester = folders.reader();
        if let Err(e) = safely(|| Ok(ingester.move_quiet(&mut store)?)) {
            eprintln!("agentmind: sessions stay under the old names of their projects until the next start: {e}");
            ingester = folders.reader();
        }
        let (ask_opencode, signs) = (Instant::now(), messaging::signs(&folders.data));
        Ok(Self {
            folders,
            agents,
            store,
            ingester,
            new: HashSet::new(),
            ask_opencode,
            signs,
            count_at: Some(Instant::now()),
            unread: HashSet::new(),
        })
    }

    /// Looks at every transcript once. None when the engine stops.
    fn look(&mut self, woken: &Receiver<()>) -> Res<Option<Look>> {
        let (mut updated, mut last) = (Vec::new(), Instant::now());
        if held(&self.agents.reading).asked {
            self.begin_again(last)?;
        }
        let db = self.folders.opencode.join("opencode.db");
        let opencode = self.open_opencode(&db, last);
        // Claude Code keeps sub-agents in a folder of this name. They come last, because there can be thousands, and after
        // an update all of them are read again.
        let helper = |path: &Path| path.iter().any(|part| part == "subagents");
        let files = self.folders.transcripts().into_iter().map(|(agent, path)| (path, Source::File(agent)));
        let (helpers, files): (Vec<_>, Vec<_>) = files.partition(|(path, _)| helper(path));
        let (begun, mut more, mut checked) = (Instant::now(), false, 0);
        self.note_files(&files, &helpers);
        let sessions =
            opencode.iter().flat_map(|open| open.sessions.iter().map(|s| (db.join(&s.id), Source::Session(open, s))));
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

    /// The person asked for another look at every file.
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

    /// OpenCode's sessions, when it is time to ask for them.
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
                let open =
                    held(&self.agents.said).get(Agent::OpenCode.name()).is_some_and(|said| !said.live.is_empty());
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

    /// Forgets the failures of files that were deleted, and tells how many files there are to check.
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

    /// Tells how many files were checked, and whether this one failed and is not read again yet.
    fn waits(&self, path: &Path, checked: usize) -> bool {
        let mut reading = held(&self.agents.reading);
        if let Some((shown, _)) = &mut reading.progress {
            // After a break for the open sessions it begins again, and soon gets to where it was.
            *shown = checked.max(*shown);
        }
        reading.failed.get(path).is_some_and(|failed| failed.waits(path))
    }

    /// Reads what is new in one transcript, and says whether there was anything.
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

    /// Tells how the import stands after a look, and what the sub-agents do. Returns whether this was the first look at
    /// everything.
    fn note_end(&mut self, more: bool) -> Res<bool> {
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
        Ok(first)
    }

    fn counts_now(&self) -> bool {
        self.count_at.is_some_and(|at| at <= Instant::now())
    }

    /// Counts the tokens of old sessions for about a second.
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
                None
            }
        };
    }

    /// Until the next look, when the last one took so long.
    fn rest(&self, took: Duration) -> Res<Duration> {
        let works = held(&self.agents.said)
            .values()
            .any(|said| said.known && said.live.values().any(|open| open.busy == Some(true)));
        // One that just took a follow-up may not say yet that it works.
        let works = works
            || messaging::standing(&self.store)?.iter().any(|one| matches!(one.status.as_str(), "sending" | "given"));
        // With very many transcripts a look takes longer, and must not become all that this computer does.
        Ok(if works { SOON.max(took * 10).min(LOOK) } else { LOOK })
    }
}
