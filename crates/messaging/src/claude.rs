//! Claude Code. A task that AgentMind starts and a finished session that it goes on with run in a program of its own
//! (`line.rs`). A session that is open in a window of the person, or in Claude Code's own background, takes its follow-ups
//! through the add-on.

pub mod account;
mod asked;
pub mod line;
mod live;
mod mode;
mod open;
mod settings;
mod trust;

use crate::accounts::{Own, own, owns};
use crate::agents::{BUILT_IN, QUICK, agent, claude, claude_choice, claude_rows, claude_sessions as theirs, signed_in};
use crate::delivery::{Claimed, deliver_to, waiting, with_pictures};
use crate::modes::NOT_YOURS;
use crate::{
    Agent, AgentState, Blocked, CLAUDE_KEEPS, Command, Error, FollowUps, Homes, LiveSession, Res, Tell, caught_up,
    claim, free, mod_is_new, next_mode, offered, plugin_alive, set_status, signal, source,
};
use agentmind::accounts::note_copy;
use agentmind::models::Choice;
use agentmind::modes;
use agentmind::modes::BYPASS;
use agentmind::store::{Store, held};
use agentmind::team::NOT_TYPED;
use agentmind::turns::PAUSED;
use line::{Opens, Rights, Session, in_mode};
pub(crate) use mode::{last_mode, present};
use mode::{mode, modes};
pub(crate) use open::note_job;
pub use open::{attach, follow, job_turn, wait_for_answer};
use serde_json::Value;
pub use settings::in_shell;
pub(crate) use settings::{renew_copy, server, with_mod};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use trust::trusted;

/// How long a follow-up for a session that is open, but cannot take it, waits before Claude Code is asked again.
const REST: Duration = Duration::from_secs(15);
/// Claude Code's name for the mode in which it asks before it changes anything.
const ASKS: &str = "default";
/// The one mode that the mod can turn on in a session that is open.
pub(crate) const PLAN: &str = "plan";
pub(crate) const MODE: &str = "--permission-mode";

/// As `messaging::listen`.
pub fn listen(data: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    match () {
        _ if line::has(session) => line::listen(session, tell),
        _ if account::asks(session) => account::listen(session, tell),
        _ => live::listen(data, session, tell),
    }
}

/// As `messaging::stop`. True when nobody else says how the turn ended.
pub fn stop(data: &Path, own: Own, session: &str, turn: &str) -> Res<bool> {
    if line::has(session) { line::stop(session, turn) } else { open::stop(data, own, session, turn) }
}

pub fn permit(store: &Store, data: &Path, session: &str, id: &str, answer: &agentmind::live::Answer) -> Res<()> {
    match () {
        _ if line::has(session) => line::permit(session, id, answer),
        _ if account::asks(session) => account::permit(store, data, session, id, answer),
        _ => open::permit(data, session, id, answer),
    }
}

/// What Claude Code lists for each account, by its folder.
fn listed(data: &Path) -> Res<Vec<(Option<PathBuf>, Vec<Value>)>> {
    let ask = |own: Option<PathBuf>| match claude_rows(own.as_deref(), &[]) {
        // It does not say what else is open, and never will.
        Err(Error::NoCommand(_) | Error::Blocked(_)) => Ok((own, Vec::new())),
        rows => rows.map(|rows| (own, rows)),
    };
    std::thread::scope(|scope| {
        let asked: Vec<_> = owns(data, Agent::Claude).into_iter().map(|own| scope.spawn(|| ask(own))).collect();
        asked.into_iter().map(|one| one.join().unwrap_or_else(|_| Err("Claude Code was not asked.".into()))).collect()
    })
}

/// The open sessions: those that AgentMind runs, those that wait for a word about the account, and what Claude Code lists.
pub fn sessions(store: &Store, data: &Path) -> Res<Vec<LiveSession>> {
    let ours = line::programs();
    let mut rows = listed(data);
    let known = |row: &Value| ours.iter().any(|(id, pid)| row["sessionId"] == id.as_str() && row["pid"] == *pid);
    // They are known better, also those that end now.
    rows.iter_mut().flatten().for_each(|(_, rows)| rows.retain(|row| !known(row)));
    let elsewhere = rows.iter().flatten().flat_map(|(_, rows)| rows);
    let elsewhere: Vec<_> =
        elsewhere.filter_map(|row| Some((row["sessionId"].as_str()?.to_string(), row["pid"].as_u64()?))).collect();
    let mut found = line::sessions(store, &elsewhere)?;
    let rows = rows?;
    let listed = rows.iter().flat_map(|(own, rows)| theirs(rows, data, own.as_deref()));
    for session in account::sessions().into_iter().chain(listed) {
        if found.iter().all(|known| known.session != session.session) {
            found.push(session);
        }
    }
    Ok(found)
}

/// Whether a finished session goes on with a follow-up here, or why Claude Code cannot do that. False without Claude Code.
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

/// A session that has follow-ups and does not answer through the mod.
struct Quiet {
    session: String,
    transcript: PathBuf,
    folder: PathBuf,
    latest: i64,
    /// Its mod answers, but the next follow-up is for a mode that no mod can turn on.
    other_mode: bool,
}

/// Hands each session that AgentMind runs its next follow-up, and starts a program for each finished one that has any. One that
/// is free in Claude Code's own background is taken over when a follow-up needs another mode. Returns how many took one.
pub fn deliver(store: &Store, homes: &Homes) -> Res<usize> {
    let waiting = waiting(store)?;
    account::tidy(&waiting);
    let ours = waiting.iter().filter_map(|session| line::ours(session));
    let mut live = Vec::new();
    for session in ours {
        line::settle(store, &session)?;
        live.push(session.live());
    }
    let new = quiet(store, &homes.data)?.into_iter().filter(|q| !line::has(&q.session) && !account::asks(&q.session));
    let (quiet, mut jobs, mut listed) = (due(new.collect()), HashMap::new(), BTreeMap::new());
    for quiet in quiet {
        let own = own(&homes.data, &quiet.transcript).map_err(Error::from);
        let rows = own
            .as_ref()
            .map(|own| listed.entry(own.clone()).or_insert_with(|| claude_rows(own.as_deref(), &["--all"])).as_ref());
        let rows = match rows.and_then(|rows| rows) {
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
        let mut rows = rows.iter().filter(|row| row["sessionId"] == quiet.session.as_str());
        let free = |row: &Value| quiet.other_mode && row["kind"] == "background" && row["status"] == "idle";
        if rows.clone().any(|row| row["pid"].is_u64() && !free(row)) {
            continue;
        }
        jobs.extend(rows.next().map(|row| (quiet.session.clone(), row.clone())));
        live.push(LiveSession {
            agent: Agent::Claude,
            session: quiet.session,
            cwd: quiet.folder.to_string_lossy().into_owned(),
            busy: Some(false),
            started_at: None,
            needs_you: None,
            can_send: true,
            blocked: None,
            joins: false,
        });
    }
    deliver_ours(store, homes, live, &jobs)
}

/// `jobs` has what Claude Code keeps of those that ran in its background before.
fn deliver_ours(store: &Store, homes: &Homes, mut live: Vec<LiveSession>, jobs: &HashMap<String, Value>) -> Res<usize> {
    live.retain(|session| caught_up(store, &session.session));
    deliver_to(store, &live, |live, followup| {
        if !followup.by_person() && followup.choice.mode.is_some() {
            return Err(NOT_YOURS.into());
        }
        free::check(store, homes, Agent::Claude, &live.session, followup)?;
        let job = jobs.get(&live.session);
        let done = free::around(&homes.data, &live.session, &followup.choice, || {
            go_on(store, &homes.data, live, job, followup)
        });
        if let Some(session) = line::ours(&live.session) {
            line::settle(store, &session)?;
        }
        done
    })
}

fn quiet(store: &Store, data: &Path) -> Res<Vec<Quiet>> {
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT s.session, s.path, s.cwd, max(f.id) FROM follow_up f JOIN source s ON s.session = f.session
         WHERE f.status = 'waiting' AND f.computer IS NULL
           AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = s.session AND {PAUSED}) GROUP BY s.path",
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

/// The sessions that were looked at a moment ago, and the last follow-up that each had then.
static ASKED: Mutex<Option<HashMap<String, (i64, Instant)>>> = Mutex::new(None);

/// Lets the engine ask at once what a session does. It looks at these files, see `signs`.
fn wake(data: &Path, session: &str) {
    let file = signal(data, session, "state");
    let _ = std::fs::create_dir_all(data.join("claude")).and_then(|()| std::fs::write(file, ""));
}

/// Something changed for a session that Claude Code does not know.
fn look_again(session: &str) {
    held(&ASKED).get_or_insert_default().remove(session);
}

/// Leaves out those that were looked at a moment ago for the same follow-ups, because each question starts a program.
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

/// Whether a follow-up can choose a model for a session: the mod in an open one takes it, and else the start of a finished one.
pub fn can_choose(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if plugin_alive(data, session) {
        return if mod_is_new(data, session) { Ok(()) } else { Err(CLAUDE_KEEPS.into()) };
    }
    can_start(data, session, transcript)
}

/// Whether a session can be started, or started again, with other options. One that AgentMind runs takes all of them.
fn can_start(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if line::has(session) {
        return Ok(());
    }
    if let Err(why) = goes_on() {
        return Err(why.into());
    }
    let rows = claude_rows(own(data, transcript)?.as_deref(), &["--all"])?;
    match rows.iter().filter(|row| row["sessionId"] == session).max_by_key(|row| row["pid"].is_u64()) {
        // The start of a session without the mod could not tell whether it is free.
        Some(row) if row["pid"].is_u64() && !(row["kind"] == "background" && plugin_alive(data, session)) => {
            Err(CLAUDE_KEEPS.into())
        }
        Some(row) => carried(data, transcript, row, &Choice::default()).map(drop),
        None => Ok(()),
    }
}

/// The mode of a session, and those that a follow-up can choose.
pub fn choices(data: &Path, session: &str, transcript: &Path) -> modes::Modes {
    let (all, last) = (modes::offered(Agent::Claude), modes(transcript).unwrap_or_default());
    let runs = line::ours(session).and_then(|session| session.mode());
    let now = runs.as_deref().or(last.last().map(|mode| mode.name.as_str()));
    let known = |id: Option<&str>| id.and_then(|id| modes::known(Agent::Claude, id));
    let given = free::since(data, session);
    match can_start(data, session, transcript) {
        Ok(()) => {
            // Without a yes in AgentMind a finished one does not go on in that mode, see `mode`.
            let now =
                if now == Some(BYPASS) && given.is_none() && !plugin_alive(data, session) { Some(ASKS) } else { now };
            let off = given.is_some_and(|since| {
                last.iter().find(|mode| mode.prompt && mode.at >= since).is_some_and(|mode| mode.name != BYPASS)
            });
            modes::Modes { now: known(now), all, note: if off { SWITCHED_OFF.into() } else { String::new() } }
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
            }
        }
    }
}

const OPEN_THERE: &str = "Open in Claude Code. Change other modes there with Shift+Tab.";
/// Claude Code says nothing about it and starts in another mode.
const SWITCHED_OFF: &str =
    "Claude Code did not take Bypass permissions. Your settings or your organization switched it off.";

/// Whether an open session runs in the background, where nobody has a window of it that would close. False without an answer.
pub(crate) fn in_background(data: &Path, session: &str) -> bool {
    jobs(data).iter().any(|job| job == session)
}

/// All of these.
pub(crate) fn jobs(data: &Path) -> Vec<String> {
    let rows = listed(data).unwrap_or_default();
    rows.iter()
        .flat_map(|(_, rows)| rows)
        .filter(|row| row["kind"] == "background")
        .filter_map(|row| Some(row["sessionId"].as_str()?.into()))
        .collect()
}

/// The options that a session from the background was started with, as far as they still count: the mode is always given anew.
/// An error where it would lose something that forbids it things.
fn carried(data: &Path, transcript: &Path, row: &Value, choice: &Choice) -> Res<Vec<String>> {
    if row["kind"] != "background" {
        return Ok(Vec::new());
    }
    let flags = job(transcript, row).and_then(|job| flags(&job)).ok_or(Blocked::OtherRights)?;
    let (mut flags, mut kept, ours) = (flags.into_iter(), Vec::new(), data.join("claude-mod"));
    while let Some(flag) = flags.next() {
        let (name, value) =
            flag.split_once('=').map_or((flag.as_str(), None), |(name, value)| (name, Some(value.to_string())));
        if name.contains("skip-permissions") {
            continue;
        }
        if !["--plugin-dir", "--settings", MODE, "--model", "--effort"].contains(&name) {
            kept.push(flag);
            continue;
        }
        let (name, value) = (name.to_string(), value.or_else(|| flags.next()).ok_or(Blocked::OtherRights)?);
        match name.as_str() {
            "--plugin-dir" if Path::new(&value) != ours => kept.push(format!("{name}={value}")),
            // Claude Code takes only one of them, and theirs can forbid something.
            "--settings" if !value.contains("agentmind@inline") => return Err(Blocked::OtherRights.into()),
            "--model" if choice.model.is_none() => kept.push(format!("{name}={value}")),
            "--effort" if choice.effort.is_none() => kept.push(format!("{name}={value}")),
            _ => {}
        }
    }
    Ok(kept)
}

/// Ends a session in Claude Code's own background. Its conversation stays, and it goes on in a program of ours.
fn put_down(own: Own, session: &str, row: &Value) -> Res<()> {
    let short =
        row["id"].as_str().filter(|id| session.starts_with(id) && !id.is_empty()).ok_or(Blocked::OpenElsewhere)?;
    claude(own, &["stop", short], QUICK)?.checked().map(drop)
}

/// Gives a session a follow-up, and starts its program first when it has none. `job` is what Claude Code keeps of one that ran
/// in its background before. An error says that nothing was sent, or that nobody knows.
fn go_on(store: &Store, data: &Path, live: &LiveSession, job: Option<&Value>, followup: &Claimed) -> Res<()> {
    let Claimed { text, sender, choice, .. } = followup;
    let (id, sender, folder) = (live.session.as_str(), sender.as_deref(), Path::new(&live.cwd));
    let mut runs = line::ours(id);
    let built_in = || BUILT_IN.map(|name| Command { name: name.into(), about: String::new() }).into();
    offered(text, || runs.as_ref().map_or_else(built_in, |session| session.commands()))?;
    let (text, pictures) = with_pictures(data, text, sender)?;
    if let Some(session) = runs.as_ref().filter(|session| followup.now && session.busy()) {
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
    let own = own(data, &transcript)?;
    let signed = signed_in(own.as_deref())?;
    trusted(own.as_deref(), folder)?;
    let (agreed, other) =
        (account::agreed(data, id, signed.as_deref()), account::differs(&transcript, signed.as_deref()));
    if other && !agreed {
        account::ask(data, id, &live.cwd, signed)?;
        return Err(Error::OtherAccount);
    }
    let modes = modes(&transcript)?;
    // What another session here wrote gives no right to read what a person sent: nothing is from "".
    let reader = sender.or(text.starts_with(NOT_TYPED).then_some(""));
    let freed = reader.is_none() && free::since(data, id).is_some();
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
            && (session.rights.reader == rights.reader || session.works_behind())
    };
    if let Some(other) = runs.take_if(|session| !fits(session)) {
        other.close();
        line::settle(store, &other)?;
    }
    let session = match runs {
        Some(session) => {
            session.choose(choice)?;
            session
        }
        None => {
            let kept = job.map(|job| carried(data, &transcript, job, choice)).transpose()?;
            if let Some(job) = job.filter(|job| job["pid"].is_u64()) {
                put_down(rights.own.as_deref(), id, job)?;
            }
            let mode = match choice.mode.as_deref().unwrap_or(mode(&modes, freed)) {
                // Limits such as `--disallowedTools` are lost with this start, and the person does not see a teammate's words.
                "acceptEdits" | "auto" if sender.is_some() && job.is_none() => ASKS,
                mode => mode,
            };
            let options =
                [kept.unwrap_or_default(), in_mode(mode).into(), with_mod(data, reader)?.into(), claude_choice(choice)]
                    .concat();
            let open = |rights| Session::open(data, folder, id, Opens::Old, rights, &options);
            // Claude Code has the last word: not every session names its account.
            let session = match open(rights.clone()) {
                Err(Error::OtherAccount) if agreed && !other => open(Rights { switched: true, ..rights }),
                Err(Error::OtherAccount) => {
                    account::ask(data, id, &live.cwd, signed)?;
                    Err(Error::OtherAccount)
                }
                session => session,
            }?;
            line::keep(&session);
            session
        }
    };
    session.say(&text, &pictures, &followup.key, false)
}

/// What a new session begins from.
#[derive(Clone, Copy, Default)]
pub struct Begins<'a> {
    /// It is a copy of this one, which is named by its transcript when it is of another account.
    pub from: Option<&'a str>,
    /// The teammate who starts it.
    pub sender: Option<&'a str>,
    /// The folder of its account, when the person added that one.
    pub own: Own<'a>,
}

/// Starts a session with a task, or a copy of another one, and returns its id. Can take a minute.
pub fn start(data: &Path, folder: &Path, begins: Begins, text: &str, choice: &Choice) -> Res<String> {
    let Begins { from, sender, own } = begins;
    signed_in(own)?;
    trusted(own, folder)?;
    let (id, key) = (crate::local::uuid()?, crate::local::uuid()?.replace('-', ""));
    let (text, pictures) = with_pictures(data, text, sender)?;
    let free = free::frees(choice);
    if free {
        free::note(data, &id, true)?;
    }
    let mode = choice.mode.as_deref().map(|mode| in_mode(mode).to_vec()).unwrap_or_default();
    let options = [mode, with_mod(data, sender)?.into(), claude_choice(choice)].concat();
    // Of a copy for another account Anthropic can refuse the conversation.
    let switched = from.is_some_and(|from| Path::new(from).is_absolute());
    if switched {
        note_copy(data, &id)?;
    }
    let rights = Rights { reader: sender.map(String::from), free, switched, own: own.map(PathBuf::from) };
    let begun = Session::open(data, folder, &id, from.map_or(Opens::New, Opens::Copy), rights, &options);
    let begun = begun.and_then(|session| {
        line::keep(&session);
        session.say(&text, &pictures, &key, false)
    });
    if begun.is_err() {
        line::end(data, &id);
        free::note(data, &id, false)?;
    }
    begun.map(|()| id)
}

/// What Claude Code says when it cannot go on, as far as somebody can do something about it.
pub fn refused(err: &str) -> Option<Blocked> {
    let says = |words: &str| err.contains(words);
    match () {
        _ if says("is disabled by") => Some(Blocked::BackgroundOff),
        _ if says("is running in the background") => Some(Blocked::OpenElsewhere),
        _ if says("No conversation found") => Some(Blocked::TranscriptGone),
        _ => None,
    }
}

/// What Claude Code notes of a session in the background (tried with 2.1.352).
// shortcut: that file is not documented. When it changes, such a session has to be opened in Claude Code.
fn job(transcript: &Path, row: &Value) -> Option<Value> {
    let folder = transcript.ancestors().nth(3)?; // `<folder>/projects/<project>/<id>.jsonl`
    let state = std::fs::read(folder.join("jobs").join(row["id"].as_str()?).join("state.json")).ok()?;
    serde_json::from_slice(&state).ok()
}

/// The options that it was started with. Empty when there were none.
fn flags(job: &Value) -> Option<Vec<String>> {
    Some(job["respawnFlags"].as_array()?.iter().filter_map(Value::as_str).map(String::from).collect())
}

const JOB: &str = "job-";

#[cfg(test)]
mod tests;
