//! Reads what is new in the transcripts, again and again.

use super::{Agents, LONG, LOOK, PAUSE, Res, SOON, safely, wait};
use super::folders::Folders;
use crate::graph::Agent;
use crate::import::{self, Failed, RETRY};
use agentmind::opencode::{Database, Session};
use agentmind::store::{Store, held};
use agentmind::usage;
use agentmind_messaging as messaging;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// One thing to read. Sessions are separate too, so that the engine can stop or let others write between them.
enum Source<'a> {
    File(Agent),
    Session(&'a Database, &'a Session),
}

/// `worked` hears which agents did something.
pub(super) fn read(folders: &Folders, agents: &Agents, worked: &impl Fn(&[Agent]), changed: &impl Fn(), woken: &Receiver<()>) -> Res<()> {
    let mut store = Store::open(&folders.graph())?;
    let (mut ingester, mut new) = (folders.reader(), HashSet::new());
    if let Err(e) = safely(|| Ok(ingester.move_quiet(&mut store)?)) {
        eprintln!("agentmind: sessions stay under the old names of their projects until the next start: {e}");
        ingester = folders.reader();
    }
    let (mut ask_opencode, mut seen) = (Instant::now(), messaging::signs(&folders.data));
    // When to count more tokens of old sessions. None when all are counted.
    let (mut count_at, mut unread) = (Some(Instant::now()), HashSet::new());
    loop {
        let (mut updated, mut last) = (Vec::new(), Instant::now());
        if held(&agents.reading).asked {
            let before = import::sessions(&store.conn)?;
            import::forget_looks(&store.conn)?;
            ingester = folders.reader(); // It remembers the same in memory.
            ask_opencode = last;
            let mut reading = held(&agents.reading);
            (reading.asked, reading.before) = (false, Some(before));
            reading.failed.values_mut().for_each(|failed| failed.tried = None);
        }
        let (mut opencode, db) = (None, folders.opencode.join("opencode.db"));
        if ask_opencode <= last {
            // Version 1 has no quick way to say what changed: with 3,000 sessions it takes a fifth of a second.
            let rest = match safely(|| Ok(Database::open(&db)?)) {
                Ok(open) => {
                    let there: HashSet<PathBuf> = open.iter().flat_map(|open| &open.sessions).map(|s| db.join(&s.id)).collect();
                    held(&agents.reading).failed.retain(|path, _| there.contains(path) || !path.starts_with(&db));
                    opencode = open;
                    // While somebody works with it, what it does matters more.
                    let open = held(&agents.said).get(Agent::OpenCode.name()).is_some_and(|said| !said.live.is_empty());
                    (last.elapsed() * if open { 10 } else { 100 }).min(10 * PAUSE)
                }
                Err(e) => {
                    eprintln!("agentmind: skipped OpenCode's database: {e}");
                    held(&agents.reading).failed.insert(db.clone(), Failed::new(&db, "Its database cannot be read."));
                    RETRY
                }
            };
            ask_opencode = Instant::now() + rest;
        }
        // Claude Code keeps sub-agents in a folder of this name. They come last, because there can be thousands, and after
        // an update all of them are read again.
        let helper = |path: &Path| path.iter().any(|part| part == "subagents");
        let files = folders.transcripts().into_iter().map(|(agent, path)| (path, Source::File(agent)));
        let (helpers, files): (Vec<_>, Vec<_>) = files.partition(|(path, _)| helper(path));
        let (begun, mut more) = (Instant::now(), false);
        let (mut checked, all) = (0, files.len() + helpers.len());
        {
            let mut reading = held(&agents.reading);
            if !reading.failed.is_empty() {
                // Those that were deleted. OpenCode's sessions are in no file, and not looked at each time.
                let there: HashSet<&Path> = files.iter().chain(&helpers).map(|(path, _)| path.as_path()).collect();
                reading.failed.retain(|path, _| there.contains(path.as_path()) || path.starts_with(&folders.opencode));
            }
            reading.progress = (reading.before.is_some() || !agents.caught_up()).then(|| (reading.progress.map_or(0, |(checked, _)| checked.min(all)), all));
        }
        let sessions = opencode.iter().flat_map(|open| open.sessions.iter().map(|s| (db.join(&s.id), Source::Session(open, s))));
        for (path, source) in files.into_iter().chain(sessions).chain(helpers) {
            if woken.try_recv() == Err(TryRecvError::Disconnected) {
                return Ok(());
            }
            let (agent, file) = match source {
                Source::File(agent) => (agent, true),
                Source::Session(..) => (Agent::OpenCode, false),
            };
            checked += file as usize;
            {
                let mut reading = held(&agents.reading);
                if let Some((shown, _)) = &mut reading.progress {
                    // After a break for the open sessions it begins again, and soon gets to where it was.
                    *shown = checked.max(*shown);
                }
                if reading.failed.get(&path).is_some_and(|failed| failed.waits(&path)) {
                    continue;
                }
            }
            let done = safely(|| {
                Ok(match source {
                    Source::File(agent) => ingester.file(&mut store, agent, &path),
                    Source::Session(open, session) => open.read(&mut ingester, &mut store, session),
                })
            });
            if done.is_err() {
                ingester = folders.reader(); // It may be left half changed by the panic.
            }
            match done.and_then(|done| Ok(done?)) {
                Ok(some) => {
                    held(&agents.reading).failed.remove(&path);
                    if some {
                        new.insert(agent.name());
                    }
                    if some && !updated.contains(&agent) {
                        updated.push(agent);
                    }
                    // What open sessions say must not wait for all of them.
                    more = some && helper(&path) && begun.elapsed() > LONG;
                }
                Err(e) => {
                    eprintln!("agentmind: skipped {:?}: {e}", path.file_name().unwrap_or_default());
                    if let Some(why) = import::why(&*e) {
                        let failed = Failed::new(&path, why);
                        held(&agents.reading).failed.insert(path, failed);
                    }
                }
            }
            // The first scan can take minutes. SQLite looks every 100 ms whether it can write, so this lets others in.
            if last.elapsed() > Duration::from_secs(1) {
                import::note(&store.conn, &mut new)?;
                sleep(Duration::from_millis(110));
                last = Instant::now();
            }
            if more {
                break;
            }
        }
        import::note(&store.conn, &mut new)?;
        let looked = begun.elapsed();
        let found = if !more && held(&agents.reading).before.is_some() { Some(import::sessions(&store.conn)?) } else { None };
        let first = !more && !agents.caught_up.swap(true, Ordering::Relaxed);
        if !more {
            let mut reading = held(&agents.reading);
            reading.progress = None;
            if let Some((now, before)) = found.zip(reading.before.take()) {
                reading.found = Some(now.saturating_sub(before));
            }
        }
        *held(&agents.doing) = ingester.doing();
        if !updated.is_empty() || first {
            changed();
        }
        let signs = messaging::signs(&folders.data);
        if std::mem::replace(&mut seen, signs) != signs {
            updated.push(Agent::Claude);
        }
        if !updated.is_empty() || first {
            worked(if first { &messaging::ASKED } else { &updated });
        }
        // After all else, and a little each time, so that what happens now is still read at once.
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
        if !more && due(count_at) {
            count_at = match safely(|| Ok(usage::fill(&mut store, Duration::from_secs(1), &mut unread)?)) {
                Ok(true) => count_at,
                Ok(false) if unread.is_empty() => None,
                Ok(false) => {
                    unread.clear();
                    Some(Instant::now() + RETRY)
                }
                Err(e) => {
                    eprintln!("agentmind: could not count the tokens of old sessions: {e}");
                    None
                }
            };
        }
        let works = held(&agents.said).values().any(|said| said.known && said.live.values().any(|open| open.busy == Some(true)));
        // One that just took a follow-up may not say yet that it works.
        let works = works || messaging::standing(&store)?.iter().any(|(status, ..)| matches!(status.as_str(), "sending" | "given"));
        // With very many transcripts a look takes longer, and must not become all that this computer does.
        let rest = if works { SOON.max(looked * 10).min(LOOK) } else { LOOK };
        if !more && !wait(woken, if due(count_at) { Duration::from_millis(110) } else { rest }) {
            return Ok(());
        }
    }
}
