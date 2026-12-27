//! Goes on with a finished Claude Code session: starts it again in the background with the follow-up that waits for it.
//!
//! Claude Code never writes to a session that is open somewhere else. It starts a copy instead, reports success, and
//! gives the words to the copy. So its answer is not believed: the id it prints has to be the session's own, and the
//! follow-up counts as arrived only when the session's transcript shows it.

mod asked;
mod live;
mod mode;
mod open;
mod settings;

pub use live::listen;

use crate::agents::{BUILT_IN, QUICK, SLOW, agent, claude_choice, claude_rows, run, signed_in};
use crate::modes::NOT_YOURS;
use crate::{
    Agent, AgentState, Blocked, CLAUDE_KEEPS, Command, Error, FollowUps, Homes, REFUSED, Res, UNSURE, caught_up, claim,
    command, free, mod_is_new, next_mode, offered, plugin_alive, set_status,
};
use agentmind::models::Choice;
use agentmind::modes;
use agentmind::modes::BYPASS;
use agentmind::store::{Store, held};
use agentmind::team::NOT_TYPED;
use agentmind::turns::PAUSED;
use mode::{keeps, mode, modes};
pub(crate) use mode::{last_mode, present};
pub(crate) use open::note_job;
pub use open::{attach, follow, job_turn, permit, stop, wait_for_answer};
use serde_json::Value;
pub use settings::in_shell;
pub(crate) use settings::{renew_copy, server, with_mod};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a follow-up for a session that is open, but cannot take it, waits before Claude Code is asked again.
const REST: Duration = Duration::from_secs(15);
/// Claude Code's name for the mode in which it asks before it changes anything.
const ASKS: &str = "default";
/// The one mode that the mod can turn on in a session that is open.
pub(crate) const PLAN: &str = "plan";
pub(crate) const MODE: &str = "--permission-mode";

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
        _ => allowed(claude_rows(&["--all"])),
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

/// Starts each finished session that a follow-up waits for, and returns how many took one. The mod in the session then
/// collects the others. One that is free in the background is started again as well when a follow-up needs another mode.
pub fn deliver(store: &Store, homes: &Homes) -> Res<usize> {
    let quiet = due(quiet(store, &homes.data)?);
    if quiet.is_empty() {
        return Ok(0);
    }
    let rows = match claude_rows(&["--all"]) {
        Ok(rows) => rows,
        // It says so each time, so nothing would ever arrive.
        Err(e @ (Error::Blocked(_) | Error::NoCommand(_))) => {
            for Quiet { session, .. } in &quiet {
                while let Some(followup) = claim(store, session)? {
                    set_status(store, session, followup.id, &format!("failed: {e}"))?;
                }
            }
            return Ok(0);
        }
        // It may be open, so nothing may be started.
        Err(_) => return Ok(0),
    };
    let mut given = 0;
    for quiet in quiet {
        let mut rows = rows.iter().filter(|row| row["sessionId"] == quiet.session.as_str());
        let free = |row: &Value| quiet.other_mode && row["kind"] == "background" && row["status"] == "idle";
        if rows.clone().any(|row| row["pid"].is_u64() && !free(row)) {
            continue;
        }
        if !caught_up(store, &quiet.session) {
            continue;
        }
        let Some(followup) = claim(store, &quiet.session)? else { continue };
        // Before it starts: the mod in the session can ask for the next one while Claude Code is still starting, and it
        // takes one that is "sending" for one that it lost. After that, the transcript has the last word, see `confirm`.
        set_status(store, &quiet.session, followup.id, "given")?;
        let give =
            || go_on(&homes.data, &quiet, rows.next(), &followup.text, followup.sender.as_deref(), &followup.choice);
        let result = free::check(store, homes, Agent::Claude, &quiet.session, &followup)
            .and_then(|()| free::around(&homes.data, &quiet.session, &followup.choice, give));
        match &result {
            Ok(()) if followup.sender.is_none() && command(&followup.text).is_some() => {
                set_status(store, &quiet.session, followup.id, "sent")?
            } // It leaves no words.
            Ok(()) => {}
            Err(e) => set_status(store, &quiet.session, followup.id, &format!("failed: {e}"))?,
        }
        given += result.is_ok() as usize;
    }
    Ok(given)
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

/// Leaves out those that were looked at a moment ago for the same follow-ups, because each question starts a program.
fn due(quiet: Vec<Quiet>) -> Vec<Quiet> {
    static ASKED: Mutex<Option<HashMap<String, (i64, Instant)>>> = Mutex::new(None);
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

const KEEPS_MODEL: &str = "Claude Code keeps the model and the mode of this session. Open it there to change them.";

/// Whether a follow-up can choose a model for a session: the mod in an open one takes it, and else the start of a finished one.
pub fn can_choose(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if plugin_alive(data, session) {
        return if mod_is_new(data, session) { Ok(()) } else { Err(CLAUDE_KEEPS.into()) };
    }
    can_start(data, session, transcript)
}

/// Whether a session can be started, or started again, with other options.
fn can_start(data: &Path, session: &str, transcript: &Path) -> Res<()> {
    if let Err(why) = goes_on() {
        return Err(why.into());
    }
    let rows = claude_rows(&["--all"])?;
    match rows.iter().filter(|row| row["sessionId"] == session).max_by_key(|row| row["pid"].is_u64()) {
        // The start of a session without the mod could not tell whether it is free.
        Some(row) if row["pid"].is_u64() && !(row["kind"] == "background" && plugin_alive(data, session)) => {
            Err(CLAUDE_KEEPS.into())
        }
        Some(row) => carried(data, transcript, row, &Choice::default()).map(drop).ok_or(KEEPS_MODEL.into()),
        None => Ok(()),
    }
}

/// The mode of a session, and those that a follow-up can choose.
pub fn choices(data: &Path, session: &str, transcript: &Path) -> modes::Modes {
    let (all, last) = (modes::offered(Agent::Claude), modes(transcript).unwrap_or_default());
    let now = last.last().map(|mode| mode.name.as_str());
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
pub(crate) fn in_background(session: &str) -> bool {
    jobs().iter().any(|job| job == session)
}

/// All of these.
pub(crate) fn jobs() -> Vec<String> {
    let rows = claude_rows(&[]).unwrap_or_default();
    rows.iter()
        .filter(|row| row["kind"] == "background")
        .filter_map(|row| Some(row["sessionId"].as_str()?.into()))
        .collect()
}

/// The options that a session from the background was started with and keeps when it goes on with others. None where it would
/// lose something: Claude Code deletes a worktree that it made for the session, and settings of the person can forbid what is
/// allowed without them.
fn carried(data: &Path, transcript: &Path, row: &Value, choice: &Choice) -> Option<Vec<String>> {
    let job = job(transcript, row)?;
    let (mut flags, mut kept, ours) = (flags(&job)?.into_iter(), Vec::new(), data.join("claude-mod"));
    if job["worktreePath"].is_string() {
        return None;
    }
    while let Some(flag) = flags.next() {
        let (name, value) =
            flag.split_once('=').map_or((flag.as_str(), None), |(name, value)| (name, Some(value.to_string())));
        if name.contains("skip-permissions") {
            return None;
        }
        if !["--plugin-dir", "--settings", MODE, "--model", "--effort"].contains(&name) {
            kept.push(flag);
            continue;
        }
        let (name, value) = (name.to_string(), value.or_else(|| flags.next())?);
        match name.as_str() {
            "--plugin-dir" if Path::new(&value) != ours => return None,
            "--settings" if !value.contains("agentmind@inline") => return None,
            "--model" if choice.model.is_none() => kept.push(format!("{name}={value}")),
            "--effort" if choice.effort.is_none() => kept.push(format!("{name}={value}")),
            _ => {}
        }
    }
    Some(kept)
}

/// Takes a session out of Claude Code's list of those in the background. Only then does it go on under its own id with other
/// options. Its conversation stays.
fn put_down(session: &str, row: &Value) -> Res<()> {
    let short = row["id"].as_str().filter(|id| session.starts_with(id) && !id.is_empty()).ok_or(KEEPS_MODEL)?;
    if row["pid"].is_u64() {
        run("claude", &["stop", short], None, QUICK)?.checked()?;
    }
    run("claude", &["rm", short], None, QUICK)?.checked().map(drop)
}

/// `row` is what Claude Code keeps of a session that ran in the background before. `sender` is the teammate whose follow-up it is.
fn go_on(
    data: &Path,
    quiet: &Quiet,
    row: Option<&Value>,
    text: &str,
    sender: Option<&str>,
    choice: &Choice,
) -> Res<()> {
    if sender.is_some() && choice.mode.is_some() {
        return Err(NOT_YOURS.into());
    }
    // No mod says here what the session has besides.
    offered(text, || BUILT_IN.map(|name| Command { name: name.into(), about: String::new() }).into())?;
    if !quiet.folder.is_dir() {
        return Err(Blocked::FolderGone.into());
    }
    if !quiet.transcript.exists() {
        return Err(Blocked::TranscriptGone.into());
    }
    if let Err(why) = goes_on() {
        return Err(why.into());
    }
    modes::check(Agent::Claude, choice.mode.as_deref())?;
    signed_in()?;
    let modes = modes(&quiet.transcript)?;
    // What another session here wrote gives no right to read what a person sent: nothing is from "".
    let reader = sender.or(text.starts_with(NOT_TYPED).then_some(""));
    let freed = reader.is_none() && free::since(data, &quiet.session).is_some();
    // It would wake without checks again, and the person turned that on only in Claude Code.
    let lowers = reader.is_none() && !freed && modes.last().is_some_and(|mode| mode.name == BYPASS);
    let mut carries = Vec::new();
    let row = match row {
        Some(row) if *choice != Choice::default() || lowers => {
            carries = carried(data, &quiet.transcript, row, choice).ok_or(KEEPS_MODEL)?;
            put_down(&quiet.session, row)?;
            None
        }
        row => row,
    };
    let mode = match choice.mode.as_deref().unwrap_or(mode(&modes, freed)) {
        // Limits such as `--disallowedTools` are lost with this start, and the person does not see a teammate's words.
        "acceptEdits" | "auto" if sender.is_some() && row.is_none() => ASKS,
        mode => mode,
    };
    let (with_mod, chosen) = (with_mod(data, reader)?, claude_choice(choice));
    let mut args = vec!["--resume", &quiet.session, "--bg"];
    match row {
        // Without the mode, a second start would go on in the one of new sessions, which can allow more. The mod comes
        // along for the next follow-up: the only other way in needs a terminal. When it is installed as well, one runs.
        None => args.extend(
            carries
                .iter()
                .map(String::as_str)
                .chain([MODE, mode])
                .chain(with_mod.iter().chain(&chosen).map(String::as_str)),
        ),
        // With any option it would start a copy, so it has to go on with those it was started with.
        Some(row) => {
            let kept = job(&quiet.transcript, row)
                .and_then(|job| flags(&job))
                .filter(|kept| keeps(kept, &modes, mode))
                .ok_or(Blocked::OtherRights)?;
            // It wakes in the person's present default mode, which can be the one without any check.
            if sender.is_some() && !kept.iter().any(|flag| flag == MODE) {
                return Err(REFUSED.into());
            }
        }
    }
    // Everything after `--` is the prompt, even if it looks like an option.
    args.extend(["--", text]);
    let done = run("claude", &args, Some(&quiet.folder), SLOW)?;
    if !done.ok {
        return Err(refused(&done.err).map_or_else(|| done.checked().map(drop).expect_err("it failed"), Into::into));
    }
    match crate::agents::short(&done.out) {
        "" => Err(UNSURE.into()),
        short if quiet.session.starts_with(short) => Ok(()),
        copy => match run("claude", &["stop", copy], None, QUICK) {
            Ok(done) if done.ok => Err(Blocked::OpenElsewhere.into()),
            _ => Err(UNSURE.into()), // The copy may go on working with the words.
        },
    }
}

/// What Claude Code says when it cannot go on, as far as somebody can do something about it.
pub fn refused(err: &str) -> Option<Blocked> {
    let says = |words: &str| err.contains(words);
    match () {
        _ if says("requires accepting the disclaimer") => Some(Blocked::WarningFirst),
        _ if says("Workspace not trusted") => Some(Blocked::FolderNotTrusted),
        _ if says("is disabled by") => Some(Blocked::BackgroundOff),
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
