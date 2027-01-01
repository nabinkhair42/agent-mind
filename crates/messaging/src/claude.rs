//! A task that AgentMind starts and a finished session that it goes on with run in a program of its own (`line.rs`). A
//! session that is open elsewhere takes its follow-ups through the add-on.

pub mod account;
mod asked;
mod background;
mod closed;
pub mod line;
mod live;
mod mode;
mod open;
mod settings;
mod trust;

use crate::accounts::{Account, Own, WORKS, go_on_with, home, named, own, owns, went_on};
use crate::agents::{
    BUILT_IN, agent, claude_choice, claude_rows, claude_sessions as theirs, last_commands, signed_in, works,
};
use crate::delivery::{Claimed, deliver_to, waiting, with_pictures};
use crate::facts::{Fact, Heard, Source, account_fact, fact, own_fact};
use crate::line::{Line as _, end, has, keep};
use crate::queue::STARTS;
use crate::ready::Starts;
use crate::{
    Agent, AgentState, Blocked, CLAUDE_KEEPS, Command, Error, FollowUps, Homes, LiveSession, Res, Tell, caught_up,
    claim, cut_off, free, here, last_used, mod_is_new, next_mode, offered, plugin_alive, set_status, signal, source,
};
use agentmind::models::Choice;
use agentmind::modes;
use agentmind::modes::BYPASS;
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use agentmind::team::NOT_TYPED;
use agentmind::turns::PAUSED;
use background::carried;
pub(crate) use closed::{closes, in_app};
use line::{Opens, Rights, Session, in_mode};
pub(crate) use mode::{last_mode, present};
use mode::{mode, modes};
pub(crate) use open::note_job;
pub use open::{attach, follow, job_turn, stop, wait_for_answer};
use serde_json::Value;
pub use settings::in_shell;
pub(crate) use settings::{renew_copy, server, with_mod};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
pub(crate) use trust::person;
use trust::trusted;
pub use trust::{note_made, trust};

/// Before Claude Code is asked again.
const REST: Duration = Duration::from_secs(15);
const ASKS: &str = "default";
/// The one mode that the mod can turn on in a session that is open.
pub(crate) const PLAN: &str = "plan";
pub(crate) const MODE: &str = "--permission-mode";

pub fn listen(data: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    if account::asks(session) { account::listen(session, tell) } else { live::listen(data, session, tell) }
}

pub fn end_task(data: &Path, session: &str, task: &str) -> Res<()> {
    crate::check_session(session)?;
    if !agentmind::models::is_id(task) {
        return Err("There is no such command.".into());
    }
    match crate::line::own::<Session>(session) {
        Some(line) => line.end_task(task),
        None => open::end_task(data, session, task),
    }
}

pub fn permit(store: &Store, data: &Path, session: &str, id: &str, answer: &agentmind::live::Answer) -> Res<()> {
    match () {
        _ if account::asks(session) => account::permit(store, data, session, id, answer),
        _ => open::permit(data, session, id, answer),
    }
}

/// By account. None is the usual one.
static LISTED: Mutex<BTreeMap<Option<PathBuf>, Vec<Value>>> = Mutex::new(BTreeMap::new());

/// The account in whose list the session was open last.
pub(crate) fn listed_by(session: &str) -> Option<Option<PathBuf>> {
    let open = |row: &Value| row["sessionId"] == session && row["pid"].is_u64();
    held(&LISTED).iter().find(|(_, rows)| rows.iter().any(open)).map(|(own, _)| own.clone())
}

/// One that does not answer counts as it was, so it hides nothing of the others.
fn remembered(own: &Option<PathBuf>, rows: Res<Vec<Value>>) -> Res<Vec<Value>> {
    let mut listed = held(&LISTED);
    match rows {
        Ok(rows) => {
            listed.insert(own.clone(), rows.clone());
            Ok(rows)
        }
        Err(_) if own.is_some() => Ok(listed.get(own).cloned().unwrap_or_default()),
        rows => rows,
    }
}

fn listed(data: &Path) -> Res<Vec<(Option<PathBuf>, Vec<Value>)>> {
    let ask = |own: Option<PathBuf>| match claude_rows(own.as_deref(), &[]) {
        // It does not say what else is open, and never will.
        Err(Error::NoCommand(_) | Error::Blocked(_)) => Ok((own, Vec::new())),
        rows => remembered(&own, rows).map(|rows| (own, rows)),
    };
    std::thread::scope(|scope| {
        let asked: Vec<_> = owns(data, Agent::Claude).into_iter().map(|own| scope.spawn(|| ask(own))).collect();
        asked.into_iter().map(|one| one.join().unwrap_or_else(|_| Err("Claude Code was not asked.".into()))).collect()
    })
}

pub fn sessions(store: &Store, data: &Path) -> Res<Vec<LiveSession>> {
    let Heard { facts, error } = facts(store, data);
    if let Some(error) = error {
        return Err(error);
    }
    let mut found: Vec<LiveSession> = Vec::new();
    for Fact { live, .. } in facts {
        if found.iter().all(|known| known.session != live.session) {
            found.push(live);
        }
    }
    Ok(found)
}

/// The best first.
pub fn facts(store: &Store, data: &Path) -> Heard {
    let ours = line::programs();
    let mut rows = listed(data);
    let known = |row: &Value| ours.iter().any(|(id, pid)| row["sessionId"] == id.as_str() && row["pid"] == *pid);
    // They are known better, also those that end now.
    let (mut theirs_too, mut elsewhere) = (Vec::new(), Vec::new());
    for (_, rows) in rows.iter_mut().flatten() {
        theirs_too.extend(rows.extract_if(.., |row| known(row)));
        elsewhere.extend(rows.iter().filter_map(|row| Some((row["sessionId"].as_str()?.into(), row["pid"].as_u64()?))));
    }
    let own = match line::sessions(store, &elsewhere) {
        Ok(own) => own,
        Err(error) => return Heard { facts: Vec::new(), error: Some(error) },
    };
    let mut facts: Vec<Fact> = own.into_iter().map(own_fact).collect();
    facts.extend(account::sessions().into_iter().map(account_fact));
    // What the list says of ours is only for the log.
    let twice = |row: &Value| {
        let own = facts.iter().find(|fact| row["sessionId"] == fact.live.session.as_str())?;
        let live = LiveSession { busy: works(row), needs_you: None, ..own.live.clone() };
        Some(Fact { from: Source::List, live, ..own.clone() })
    };
    let twice: Vec<_> = theirs_too.iter().filter_map(twice).collect();
    facts.extend(twice);
    match rows {
        Ok(rows) => {
            let homes = Homes { data: data.into(), ..Homes::default() };
            let listed = rows.iter().flat_map(|(own, rows)| theirs(rows, data, own.as_deref()));
            facts.extend(listed.map(|live| fact(&homes, live)));
            Heard { facts, error: None }
        }
        Err(error) => Heard { facts, error: Some(error) },
    }
}

/// A sub-agent has a place of its own. The mod and the input of a program of ours name the fields a little differently.
pub(crate) fn commands_behind(tasks: &[Value]) -> Vec<String> {
    let runs = |task: &&Value| {
        let kind = task["type"].as_str().or(task["task_type"].as_str()).unwrap_or_default();
        kind.contains("shell") || kind.contains("bash") || kind.contains("monitor")
    };
    let words = |task: &Value| {
        let about = ["description", "command"].into_iter().filter_map(|key| task[key].as_str()).map(str::trim);
        few_words(about.into_iter().find(|about| !about.is_empty()).unwrap_or("A command"))
    };
    tasks.iter().filter(runs).take(20).map(words).collect()
}

/// As a card shows it, on other computers too.
pub(crate) fn few_words(command: &str) -> String {
    clip(&clean(command.lines().next().unwrap_or_default()), 120)
}

/// False without Claude Code.
pub fn goes_on() -> Result<bool, Blocked> {
    static LAST: Mutex<Option<(Instant, Result<bool, Blocked>)>> = Mutex::new(None);
    let mut last = held(&LAST);
    // It asks three things, and what works does not stop working soon.
    let kept = |known: &Result<bool, Blocked>| Duration::from_secs(if *known == Ok(true) { 600 } else { 30 });
    if let Some((at, known)) = *last
        && at.elapsed() < kept(&known)
    {
        return known;
    }
    let now = match agent(Agent::Claude, false) {
        AgentState::Found { follow_ups: FollowUps::UpdateNeeded, .. } => Err(Blocked::UpdateClaude), // It would start a copy.
        AgentState::NotFound => Ok(false),
        _ => allowed(claude_rows(None, &["--all"])),
    };
    *last = Some((Instant::now(), now));
    now
}

/// That it did not answer just now says nothing about the next time.
fn allowed(rows: Res<Vec<Value>>) -> Result<bool, Blocked> {
    if let Err(Error::Blocked(why)) = rows { Err(why) } else { Ok(true) }
}

struct Quiet {
    session: String,
    transcript: PathBuf,
    folder: PathBuf,
    latest: i64,
    /// Its mod answers, but the next follow-up is for a mode that no mod can turn on.
    other_mode: bool,
}

/// One that is free in Claude Code's own background is taken over when a follow-up needs another mode.
pub fn deliver(store: &Store, homes: &Homes, graph: &mut Option<Store>) -> Res<usize> {
    let waiting = waiting(store)?;
    account::tidy(&waiting);
    // A program that starts for the person's words takes them.
    waiting.iter().for_each(|session| drop(Starts::after(session)));
    let ours = waiting.iter().filter_map(|session| line::ours(session));
    let mut live = Vec::new();
    for session in ours {
        session.settle(store)?;
        live.push(session.live());
    }
    let new = quiet(store, &homes.data)?.into_iter().filter(|q| !has(&q.session) && !account::asks(&q.session));
    let (quiet, mut jobs, mut listed) = (due(new.collect()), HashMap::new(), BTreeMap::new());
    for quiet in quiet {
        let places = places(&homes.data, &quiet.transcript);
        for own in places.iter().flatten() {
            listed.entry(own.clone()).or_insert_with(|| claude_rows(own.as_deref(), &["--all"]));
        }
        let rows: Result<Vec<&Vec<Value>>, &Error> = match &places {
            Ok(places) => places.iter().map(|own| listed[own].as_ref()).collect(),
            Err(removed) => Err(removed),
        };
        let rows = match rows {
            Ok(rows) => rows,
            // It says so each time, so nothing would ever arrive.
            Err(e @ (Error::Blocked(_) | Error::NoCommand(_) | Error::AccountRemoved(_))) => {
                while let Some(followup) = claim(store, &quiet.session)? {
                    set_status(store, &quiet.session, followup.id, &format!("failed: {e}"))?;
                }
                continue;
            }
            // It may be open, so nothing may be started.
            Err(_) => continue,
        };
        let mut rows = rows.into_iter().flatten().filter(|row| row["sessionId"] == quiet.session.as_str());
        let free = |row: &Value| quiet.other_mode && row["kind"] == "background" && row["status"] == "idle";
        if rows.clone().any(|row| row["pid"].is_u64() && !free(row)) {
            continue;
        }
        jobs.extend(rows.next().map(|row| (quiet.session.clone(), row.clone())));
        live.push(LiveSession::free(Agent::Claude, quiet.session, quiet.folder.to_string_lossy()));
    }
    deliver_ours(store, homes, graph, live, &jobs)
}

/// The folders in which Claude Code can have a session open: one that went on with another account also in those of the
/// others.
fn places(data: &Path, transcript: &Path) -> Res<Vec<Option<PathBuf>>> {
    let (own, home) = (own(data, transcript)?, home(data, transcript));
    Ok(if own == home { vec![own] } else { owns(data, Agent::Claude) })
}

/// The first of them where it is open, for a stop.
pub(crate) fn place(data: &Path, transcript: &Path, session: &str) -> Res<Option<PathBuf>> {
    let mut places = places(data, transcript)?;
    if places.len() > 1 {
        for own in &places {
            if claude_rows(own.as_deref(), &[])?.iter().any(|row| row["sessionId"] == session) {
                return Ok(own.clone());
            }
        }
    }
    Ok(places.swap_remove(0))
}

/// What Claude Code keeps of a session that no program of it has open any more, by the lists of all accounts: `--resume`
/// opens it from any of them. None while one has it, or when nobody knows. Can take ten seconds.
pub(crate) fn left(data: &Path, session: &str) -> Res<Option<Option<Value>>> {
    if plugin_alive(data, session) {
        return Ok(None); // Its mod still says something, so no program has to be started for that question.
    }
    let mut kept = None;
    for own in owns(data, Agent::Claude) {
        let rows = match claude_rows(own.as_deref(), &["--all"]) {
            Err(why @ (Error::Blocked(_) | Error::NoCommand(_))) => return Err(why),
            Err(_) => return Ok(None),
            Ok(rows) => rows,
        };
        for row in rows.into_iter().filter(|row| row["sessionId"] == session) {
            if row["pid"].is_u64() {
                return Ok(None);
            }
            kept = Some(row);
        }
    }
    Ok(Some(kept))
}

fn deliver_ours(
    store: &Store,
    homes: &Homes,
    graph: &mut Option<Store>,
    mut live: Vec<LiveSession>,
    jobs: &HashMap<String, Value>,
) -> Res<usize> {
    live.retain(|session| caught_up(store, graph, &session.session));
    deliver_to(store, &live, |live, followup| {
        crate::lead::may_choose(store, &live.session, followup)?;
        free::check(store, homes, Agent::Claude, &live.session, followup)?;
        let job = jobs.get(&live.session);
        let _starts = Starts::after(&live.session);
        let done = free::around(&homes.data, &live.session, &followup.choice, || {
            go_on(store, &homes.data, live, job, followup)
        });
        if let Some(session) = line::ours(&live.session) {
            session.settle(store)?;
        }
        done
    })
}

fn quiet(store: &Store, data: &Path) -> Res<Vec<Quiet>> {
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT s.session, s.path, s.cwd, max(f.id) FROM follow_up f JOIN source s ON s.session = f.session
         WHERE f.status = 'waiting' AND f.computer IS NULL AND {STARTS}
           AND NOT {} AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = s.session AND {PAUSED}) GROUP BY s.path",
        here::waits("s.session")
    ))?;
    let rows = stmt.query_map([], |r| {
        let (path, folder): (String, String) = (r.get(1)?, r.get(2)?);
        Ok(Quiet {
            session: r.get(0)?,
            transcript: path.into(),
            folder: folder.into(),
            latest: r.get(3)?,
            other_mode: false,
        })
    })?;
    let mut found = rows.collect::<Result<Vec<_>, _>>()?;
    // The transcript of a helper can carry the session's id too.
    let own = |q: &Quiet| q.transcript.file_stem().is_some_and(|name| name == q.session.as_str());
    found.retain(|q| Agent::of_source(&q.transcript.to_string_lossy()) == Agent::Claude && own(q));
    for q in found.iter_mut().filter(|q| plugin_alive(data, &q.session)) {
        let mode = next_mode(store, &q.session)?.filter(|mode| mode != PLAN || !mod_is_new(data, &q.session));
        q.other_mode = mode.is_some_and(|mode| present(&q.transcript).as_ref() != Some(&mode));
    }
    found.retain(|q| q.other_mode || !plugin_alive(data, &q.session));
    // One session can have had two, and the first of them can be gone.
    found.sort_by_cached_key(|q| (q.session.clone(), !q.transcript.exists()));
    found.dedup_by(|next, first| next.session == first.session);
    Ok(found)
}

/// With the last follow-up that each had then.
static ASKED: Mutex<Option<HashMap<String, (i64, Instant)>>> = Mutex::new(None);

/// The engine looks at the time of these files, see `signs`. Windows takes it from a clock that moves in steps of up to
/// 16 ms, so without an exact one two signs could have the same.
fn wake(data: &Path, session: &str) {
    let file = signal(data, session, "state");
    let _ = std::fs::create_dir_all(data.join("claude"))
        .and_then(|()| std::fs::File::create(file)?.set_modified(std::time::SystemTime::now()));
}

/// Claude Code does not know what changed.
pub(crate) fn look_again(session: &str) {
    held(&ASKED).get_or_insert_default().remove(session);
}

/// Each question starts a program, so one that was looked at a moment ago for the same follow-ups waits.
fn due(quiet: Vec<Quiet>) -> Vec<Quiet> {
    let mut asked = held(&ASKED);
    let asked = asked.get_or_insert_default();
    asked.retain(|_, (_, at)| at.elapsed() < REST);
    quiet
        .into_iter()
        .filter(|q| {
            let due = asked.get(&q.session).is_none_or(|(latest, _)| *latest != q.latest);
            if due {
                asked.insert(q.session.clone(), (q.latest, Instant::now()));
            }
            due
        })
        .collect()
}

/// The mod in an open one takes it, and else the start of a finished one.
pub fn can_choose(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if plugin_alive(data, session) {
        return if mod_is_new(data, session) { Ok(()) } else { Err(CLAUDE_KEEPS.into()) };
    }
    can_start(data, session, transcript)
}

/// With other options. One that AgentMind runs takes all of them.
fn can_start(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if has(session) {
        return Ok(());
    }
    if let Err(why) = goes_on() {
        return Err(why.into());
    }
    let rows = places(data, transcript)?.into_iter().map(|own| claude_rows(own.as_deref(), &["--all"]));
    let rows = rows.collect::<Res<Vec<_>>>()?.concat();
    match rows.iter().filter(|row| row["sessionId"] == session).max_by_key(|row| row["pid"].is_u64()) {
        // The start of a session without the mod could not tell whether it is free.
        Some(row) if row["pid"].is_u64() && !(row["kind"] == "background" && plugin_alive(data, session)) => {
            Err(CLAUDE_KEEPS.into())
        }
        Some(row) => carried(data, transcript, row, &Choice::default()).map(drop),
        None => Ok(()),
    }
}

pub fn choices(data: &Path, session: &str, transcript: &Path) -> modes::Modes {
    let (all, last) = (modes::offered(Agent::Claude), modes(transcript).unwrap_or_default());
    // One that rests after somebody else's words does not take the person's.
    let runs = line::ours(session).filter(|session| session.rights.reader.is_none() || session.busy());
    let runs = runs.and_then(|session| session.mode());
    let free = runs.is_none() && goes_on_in(data, session, &last) == BYPASS;
    let now = if free { Some(BYPASS) } else { runs.as_deref().or(last.last().map(|mode| mode.name.as_str())) };
    let known = |id: Option<&str>| id.and_then(|id| modes::known(Agent::Claude, id));
    let given = free::since(data, session);
    match can_start(data, session, transcript) {
        Ok(()) => {
            let off = now != Some(BYPASS)
                && given.is_some_and(|since| {
                    last.iter().find(|mode| mode.prompt && mode.at >= since).is_some_and(|mode| mode.name != BYPASS)
                });
            modes::Modes {
                now: known(now),
                all,
                note: if off { SWITCHED_OFF.into() } else { String::new() },
                ..modes::Modes::default()
            }
        }
        Err(why) => {
            // The present one stands there too, so that a choice can be taken back.
            let able = now != Some(PLAN) && mod_is_new(data, session);
            let few = |mode: &modes::Mode| able && mode.id == PLAN || Some(mode.id.as_str()) == now;
            let open = why.to_string() == CLAUDE_KEEPS;
            modes::Modes {
                now: known(now),
                all: if open || able { all.into_iter().filter(few).collect() } else { Vec::new() },
                note: if open { OPEN_THERE.into() } else { String::new() },
                ..modes::Modes::default()
            }
        }
    }
}

const OPEN_THERE: &str = "Open in Claude Code. Change other modes there with Shift+Tab.";
/// Claude Code says nothing about it and starts in another mode.
const SWITCHED_OFF: &str =
    "Claude Code did not take Bypass permissions. Your settings or your organization switched it off.";

/// Nobody has a window of such a one that would close. False without an answer.
pub(crate) fn in_background(data: &Path, session: &str) -> bool {
    jobs(data).iter().any(|job| job == session)
}

pub(crate) fn jobs(data: &Path) -> Vec<String> {
    let rows = listed(data).unwrap_or_default();
    rows.iter()
        .flat_map(|(_, rows)| rows)
        .filter(|row| row["kind"] == "background")
        .filter_map(|row| Some(row["sessionId"].as_str()?.into()))
        .collect()
}

/// `job` is what Claude Code keeps of one that ran in its background before. An error says that nothing was sent, or
/// that nobody knows.
pub(crate) fn go_on(
    store: &Store,
    data: &Path,
    live: &LiveSession,
    job: Option<&Value>,
    followup: &Claimed,
) -> Res<()> {
    let runs = line::ours(&live.session);
    match go_on_by(store, data, live, job, followup, runs.clone(), false) {
        // Its program ended after the look, as one that rests does, before anything went to it. A new one takes it, once.
        Err(e) if e.to_string() == line::ENDED && runs.is_some() => {
            if let Some(ended) = runs {
                ended.close();
                ended.settle(store)?;
            }
            go_on_by(store, data, live, job, followup, None, false)
        }
        done => done,
    }
}

/// The program of a session that nobody has open, before the person's words, as they would start it: one that would ask
/// them something starts only with the words.
pub(crate) fn ready(store: &Store, data: &Path, live: &LiveSession, job: Option<&Value>) -> Res<()> {
    go_on_by(store, data, live, job, &Claimed::nothing(), None, true)
}

/// `runs` is the program of AgentMind that it had.
fn go_on_by(
    store: &Store,
    data: &Path,
    live: &LiveSession,
    job: Option<&Value>,
    followup: &Claimed,
    mut runs: Option<Arc<Session>>,
    ready: bool,
) -> Res<()> {
    let Claimed { text, sender, choice, .. } = followup;
    let (id, sender, folder) = (live.session.as_str(), sender.as_deref(), Path::new(&live.cwd));
    // What the program lists counts, once it runs. A name that nobody ever saw starts none.
    let known = || {
        let built_in = BUILT_IN.map(|name| Command { name: name.into(), about: String::new() });
        [last_commands(store, data, folder, None).unwrap_or_default(), built_in.into()].concat()
    };
    offered(text, || runs.as_ref().map_or_else(known, |session| session.commands()))?;
    let (text, pictures) = with_pictures(data, text, sender)?;
    if let Some(session) = runs.as_ref().filter(|session| followup.now && session.busy()) {
        // The person can have chosen another since `send_now` compared them.
        if session.mode().is_some_and(|now| choice.mode.as_ref().is_some_and(|mode| *mode != now)) {
            return Err(crate::queue::KEEPS.into());
        }
        session.choose(&Choice { mode: None, ..choice.clone() })?;
        if free::frees(choice) {
            session.stays_free();
        }
        return session.say(&text, &pictures, &followup.key, true);
    }
    let transcript = PathBuf::from(source(store, id)?.unwrap_or_default().0);
    if !folder.is_dir() {
        return Err(Blocked::FolderGone.into());
    }
    if !transcript.exists() {
        return Err(Blocked::TranscriptGone.into());
    }
    goes_on()?;
    modes::check(Agent::Claude, choice.mode.as_deref())?;
    let (own, home) = (own(data, &transcript)?, home(data, &transcript));
    let signed = signed_in(own.as_deref())?;
    trusted(data, own.as_deref(), folder)?;
    let chosen = went_on(data, &transcript).is_some_and(|yes| yes.signed == signed);
    let agreed = chosen || account::agreed(data, id, signed.as_deref());
    let other = own != home || account::differs(&transcript, signed.as_deref());
    if other && !agreed {
        if ready {
            return Err(Error::OtherAccount);
        }
        account::ask(data, id, &live.cwd, signed)?;
        return Err(Error::OtherAccount);
    }
    let modes = modes(&transcript)?;
    // What another session here wrote gives no right to read what a person sent: nothing is from "".
    // The control room of the person leads it as it is, in the mode that they gave it.
    let reader = sender.or((text.starts_with(NOT_TYPED) && !followup.pushed).then_some(""));
    let present = if reader.is_none() { goes_on_in(data, id, &modes) } else { mode(&modes, false) };
    let freed = present == BYPASS;
    if freed && choice.mode.is_none() {
        // From now on nobody else gets a word in.
        free::note(data, id, true)?;
    }
    let rights = Rights {
        reader: reader.map(String::from),
        free: choice.mode.as_deref().map_or(freed, |mode| mode == BYPASS),
        switched: other,
        own,
    };
    // Another program for other rights. What goes on in the background keeps the one it has, like a session that is open
    // elsewhere, unless the person chose what that one cannot do.
    let fits = |session: &Session| {
        (session.rights.free || !rights.free)
            && (session.rights.switched || !rights.switched)
            && session.rights.own == rights.own
            && (session.rights.reader == rights.reader || session.works_behind())
    };
    if let Some(other) = runs.take_if(|session| !fits(session)) {
        other.close();
        other.settle(store)?;
    }
    let session = match runs {
        Some(session) => {
            session.choose(&Choice { mode: choice.mode.clone().or_else(|| session.before()), ..choice.clone() })?;
            session
        }
        None => {
            // With the model Claude Code goes on by itself, but not with the effort.
            let last = if choice.model.is_none() { last_used(store, id)?.effort } else { None };
            let choice = &Choice { effort: choice.effort.clone().or(last), ..choice.clone() };
            let kept = job.map(|job| carried(data, &transcript, job, choice)).transpose()?;
            if let Some(job) = job.filter(|job| job["pid"].is_u64())
                && !open::put_down(home.as_deref(), id, job)?
            {
                return Err(Blocked::OpenElsewhere.into());
            }
            let mode = match choice.mode.as_deref().unwrap_or(present) {
                // Limits such as `--disallowedTools` are lost with this start, and the person does not see a teammate's words.
                "acceptEdits" | "auto" if sender.is_some() && job.is_none() => ASKS,
                mode => mode,
            };
            let options =
                [kept.unwrap_or_default(), in_mode(mode).into(), with_mod(data, reader)?.into(), claude_choice(choice)]
                    .concat();
            let transcript = transcript.to_string_lossy();
            let name = named(data, rights.own.as_deref(), &transcript, id);
            let open = |rights| Session::open(data, folder, id, Opens::Old(name), rights, &options);
            // Claude Code has the last word: not every session names its account.
            let session = match open(rights.clone()) {
                Err(Error::OtherAccount) if agreed && !other => open(Rights { switched: true, ..rights }),
                Err(Error::OtherAccount) if ready => Err(Error::OtherAccount),
                Err(Error::OtherAccount) => {
                    account::ask(data, id, &live.cwd, signed)?;
                    Err(Error::OtherAccount)
                }
                session => session,
            }?;
            keep(session.clone());
            session
        }
    };
    if text.is_empty() && pictures.is_empty() {
        return Ok(());
    }
    // Not `text`: without its pictures it can begin with a name that is none.
    offered(&followup.text, || session.commands())?;
    session.say(&text, &pictures, &followup.key, false)
}

/// Without checks when they had it there, in Claude Code or here, or turned it on after the last prompt.
fn goes_on_in<'a>(data: &Path, session: &str, modes: &'a [mode::Mode]) -> &'a str {
    let last = modes.iter().rfind(|mode| mode.prompt && mode.at > 0);
    let runs = line::ours(session).map(|session| session.free());
    let since = if runs == Some(true) { Some(i64::MAX) } else { free::since(data, session) };
    // What was chosen for a program that runs can be newer than its transcript.
    if since.zip(last).is_some_and(|(since, last)| since > last.at) { BYPASS } else { mode(modes, runs != Some(false)) }
}

/// False when the next message has to do it, see `Session::turn_to`.
pub(crate) fn turn_to(session: &str, mode: &str, clicked: Option<Instant>) -> Res<bool> {
    let Some(session) = line::ours(session) else { return Ok(false) };
    modes::check(Agent::Claude, Some(mode))?;
    session.turn_to(mode, clicked)
}

/// From the next step of the turn that runs. False when AgentMind runs none, and then the next message does it.
pub(crate) fn turn_model(session: &str, choice: &Choice) -> Res<bool> {
    let runs = line::ours(session).filter(|session| session.busy());
    runs.map_or(Ok(false), |session| session.choose(choice).map(|()| true))
}

/// Whether the words of other sessions wait for the end of its turn.
pub(crate) fn lent(session: &str) -> bool {
    line::ours(session).is_some_and(|session| session.lent())
}

pub(crate) fn is_free(session: &str) -> bool {
    line::ours(session).is_some_and(|session| session.free())
}

#[derive(Clone, Copy, Default)]
pub struct Begins<'a> {
    /// It is a copy of this one.
    pub from: Option<&'a str>,
    pub sender: Option<&'a str>,
    pub own: Own<'a>,
}

/// Can take a minute.
pub fn start(data: &Path, folder: &Path, begins: Begins, text: &str, choice: &Choice) -> Res<String> {
    let Begins { from, sender, own } = begins;
    signed_in(own)?;
    trusted(data, own, folder)?;
    let (id, key) = (crate::local::uuid()?, crate::local::uuid()?.replace('-', ""));
    let (words, pictures) = with_pictures(data, text, sender)?;
    let free = free::frees(choice);
    if free {
        free::note(data, &id, true)?;
    }
    let mode = choice.mode.as_deref().map(|mode| in_mode(mode).to_vec()).unwrap_or_default();
    let options = [mode, with_mod(data, sender)?.into(), claude_choice(choice)].concat();
    let rights = Rights { reader: sender.map(String::from), free, switched: false, own: own.map(PathBuf::from) };
    let begun = Session::open(data, folder, &id, from.map_or(Opens::New, Opens::Copy), rights, &options);
    let begun = begun.and_then(|session| {
        keep(session.clone());
        offered(text, || session.commands())?;
        session.say(&words, &pictures, &key, false)
    });
    if begun.is_err() {
        end(&id);
        cut_off::over(data, Agent::Claude, &id);
        free::note(data, &id, false)?;
    }
    begun.map(|()| id)
}

/// None is the usual account. From now on it works on the session, which stays the same one. Can take half a minute.
pub fn switch(data: &Path, session: &str, folder: &Path, account: Option<&Account>) -> Res<()> {
    let own = account.map(|account| &*account.folder);
    goes_on()?;
    if line::ours(session).is_some_and(|session| session.busy() || session.works_behind()) {
        return Err(WORKS.into());
    }
    let pid = line::ours(session).and_then(|session| session.pid());
    let is_open = |row: &Value| row["sessionId"] == session && row["pid"].is_u64() && row["pid"].as_u64() != pid;
    if listed(data)?.iter().flat_map(|(_, rows)| rows).any(is_open) {
        return Err(Blocked::OpenElsewhere.into());
    }
    trusted(data, own, folder)?;
    let signed = signed_in(own)?;
    go_on_with(data, session, account.map(|account| &*account.id), signed.as_deref())?;
    end(session);
    Ok(())
}

pub fn refused(err: &str) -> Option<Blocked> {
    let says = |words: &str| err.contains(words);
    match () {
        _ if says("is disabled by") => Some(Blocked::BackgroundOff),
        _ if says("is running in the background") => Some(Blocked::OpenElsewhere),
        _ if says("No conversation found") => Some(Blocked::TranscriptGone),
        _ => None,
    }
}

const JOB: &str = "job-";

#[cfg(test)]
mod tests;
