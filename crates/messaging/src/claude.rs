//! Goes on with a finished Claude Code session: starts it again in the background with the follow-up that waits for it.
//!
//! Claude Code never writes to a session that is open somewhere else. It starts a copy instead, reports success, and
//! gives the words to the copy. So its answer is not believed: the id it prints has to be the session's own, and the
//! follow-up counts as arrived only when the session's transcript shows it.

mod live;

pub use live::listen;

use crate::agents::{BUILT_IN, NotFound, QUICK, SLOW, agent, claude_choice, claude_rows, run, signed_in};
use crate::modes::NOT_YOURS;
use crate::{Agent, AgentState, Blocked, CLAUDE_KEEPS, Command, FollowUps, Homes, REFUSED, Res, UNSURE, caught_up, claim, command, free, mod_is_new, next_mode, offered, plugin_alive, set_status, signal};
use agentmind::ingest;
use agentmind::models::{Choice, is_id};
use agentmind::modes::BYPASS;
use agentmind::{attached, modes, pictures};
use agentmind::store::{Store, held};
use agentmind::team::NOT_TYPED;
use agentmind::turns::PAUSED;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a follow-up for a session that is open, but cannot take it, waits before Claude Code is asked again.
const REST: Duration = Duration::from_secs(15);
/// How long the mod has to take a stop or an answer. It looks five times a second.
const STOPS: Duration = Duration::from_secs(3);
const SILENT: &str = "Claude Code did not answer.";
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
        // That it did not answer just now says nothing about the next time.
        _ => claude_rows(&["--all"]).err().and_then(|e| e.downcast_ref().copied()).map_or(Ok(true), Err),
    };
    *last = Some((Instant::now(), now));
    now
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
        Err(e) if e.is::<Blocked>() || e.is::<NotFound>() => {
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
        let give = || go_on(&homes.data, &quiet, rows.next(), &followup.text, followup.sender.as_deref(), &followup.choice);
        let result = free::check(store, homes, Agent::Claude, &quiet.session, &followup).and_then(|()| free::around(&homes.data, &quiet.session, &followup.choice, give));
        match &result {
            Ok(()) if followup.sender.is_none() && command(&followup.text).is_some() => set_status(store, &quiet.session, followup.id, "sent")?, // It leaves no words.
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
        Ok(Quiet { session: r.get(0)?, transcript: path.into(), folder: folder.into(), latest: r.get(3)?, other_mode: false })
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
        Some(row) if row["pid"].is_u64() && !(row["kind"] == "background" && plugin_alive(data, session)) => Err(CLAUDE_KEEPS.into()),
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
            let now = if now == Some(BYPASS) && given.is_none() && !plugin_alive(data, session) { Some(ASKS) } else { now };
            let off = given.is_some_and(|since| last.iter().find(|mode| mode.prompt && mode.at >= since).is_some_and(|mode| mode.name != BYPASS));
            modes::Modes { now: known(now), all, note: if off { SWITCHED_OFF.into() } else { String::new() } }
        }
        Err(why) => {
            // The present one stands there too, so that a choice can be taken back.
            let able = now != Some(PLAN) && mod_is_new(data, session);
            let few = |mode: &modes::Mode| able && mode.id == PLAN || Some(mode.id.as_str()) == now;
            let open = why.to_string() == CLAUDE_KEEPS;
            modes::Modes { now: known(now), all: if open || able { all.into_iter().filter(few).collect() } else { Vec::new() }, note: if open { OPEN_THERE.into() } else { String::new() } }
        }
    }
}

const OPEN_THERE: &str = "Open in Claude Code. Change other modes there with Shift+Tab.";
/// Claude Code says nothing about it and starts in another mode.
const SWITCHED_OFF: &str = "Claude Code did not take Bypass permissions. Your settings or your organization switched it off.";

/// Whether an open session runs in the background, where nobody has a window of it that would close. False without an answer.
pub(crate) fn in_background(session: &str) -> bool {
    jobs().iter().any(|job| job == session)
}

/// All of these.
pub(crate) fn jobs() -> Vec<String> {
    let rows = claude_rows(&[]).unwrap_or_default();
    rows.iter().filter(|row| row["kind"] == "background").filter_map(|row| Some(row["sessionId"].as_str()?.into())).collect()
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
        let (name, value) = flag.split_once('=').map_or((flag.as_str(), None), |(name, value)| (name, Some(value.to_string())));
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
fn go_on(data: &Path, quiet: &Quiet, row: Option<&Value>, text: &str, sender: Option<&str>, choice: &Choice) -> Res<()> {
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
        None => args.extend(carries.iter().map(String::as_str).chain([MODE, mode]).chain(with_mod.iter().chain(&chosen).map(String::as_str))),
        // With any option it would start a copy, so it has to go on with those it was started with.
        Some(row) => {
            let kept = job(&quiet.transcript, row).and_then(|job| flags(&job)).filter(|kept| keeps(kept, &modes, mode)).ok_or(Blocked::OtherRights)?;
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

/// The mode of a session at one moment, and whether it ran in the background then.
struct Mode {
    name: String,
    background: bool,
    /// The row is a prompt, so the mode was used.
    prompt: bool,
    at: i64,
}

/// Every mode that a transcript names, in order. It also notes one that was chosen and never used.
fn modes(transcript: &Path) -> Res<Vec<Mode>> {
    let mut modes = Vec::new();
    for line in ingest::open(transcript, 0)?.split(b'\n') {
        let line = line?;
        if !line.windows(16).any(|part| part == b"\"permissionMode\"") {
            continue;
        }
        let row: Value = serde_json::from_slice(&line).unwrap_or_default();
        // A helper can have a mode of its own.
        if let Some(name) = row["permissionMode"].as_str().filter(|_| row["isSidechain"] != true) {
            modes.push(Mode { name: name.into(), background: row["sessionKind"] == "bg", prompt: row["type"] == "user", at: row["timestamp"].as_str().and_then(agentmind::live::seconds).unwrap_or(0) });
        }
    }
    Ok(modes)
}

/// The mode that a session is in, as its transcript says it.
pub(crate) fn present(transcript: &Path) -> Option<String> {
    modes(transcript).ok()?.pop().map(|mode| mode.name)
}

/// The mode to go on in: the last one. Where that is not known, and instead of the one that allows everything, it asks
/// before each change. `plan` is stricter, but there nothing could be done. `freed` says that the person turned that one on
/// for this session in AgentMind, and that these are their words.
fn mode(modes: &[Mode], freed: bool) -> &str {
    const KNOWN: [&str; 5] = [ASKS, "acceptEdits", "plan", "auto", "dontAsk"];
    modes.last().map(|mode| mode.name.as_str()).filter(|name| KNOWN.contains(name) || freed && *name == BYPASS).unwrap_or(ASKS)
}

pub(crate) fn last_mode(transcript: &Path) -> Res<String> {
    Ok(mode(&modes(transcript)?, false).into())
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

/// Whether a background session that is started again without any option has no more rights than it had last. That holds
/// for the mode in the options it was started with. Without one it gets the mode of new sessions, which it had from the
/// start if it always ran in the background and never changed.
fn keeps(kept: &[String], modes: &[Mode], mode: &str) -> bool {
    if kept.iter().any(|flag| flag.contains("skip-permissions")) {
        return false;
    }
    match kept.iter().position(|flag| flag == MODE) {
        Some(at) => kept.get(at + 1).is_some_and(|kept| [mode, ASKS, "manual"].contains(&kept.as_str())),
        None => modes.iter().filter(|m| m.prompt).all(|m| m.background && m.name == mode) && modes.iter().any(|m| m.prompt),
    }
}

/// Runs beside one open session for as long as the mod in it holds it, and tells the mod when to do something: `beat`
/// every ten seconds, `look` when its follow-ups changed, and `again` every two seconds while one waits.
/// `live` and `quiet` say whether a page follows the session, see [`listen`], and `stop` names a turn to end, see [`stop`].
// shortcut: it looks at one small file five times a second, use the system's file watching when many open sessions make
// that felt.
pub fn follow(data: &Path, session: &str, out: impl Write) -> Res<()> {
    let page = live::Page::new(signal(data, session, "live"));
    let to = page.clone();
    std::thread::spawn(move || {
        for told in std::io::stdin().lock().split(b'\n').map_while(Result::ok) {
            to.pass(&told);
        }
        // Claude Code is gone, also when it was killed.
        std::process::exit(0);
    });
    says(&signal(data, session, "waiting"), out, |pause| {
        std::thread::sleep(pause);
        Some(page.look())
    })
}

/// Hands the name of a turn to the mod, which stops it if it still runs. The child of the mod takes the file away, so
/// one that nobody took is gone again and stops nothing later.
///
/// True when no mod says how the turn ended: then the session itself was put down, see [`job_turn`].
pub fn stop(data: &Path, session: &str, turn: &str) -> Res<bool> {
    let Some(pid) = turn.strip_prefix(JOB) else { return hand(data, session, "stop", turn).map(|()| false) };
    let rows = claude_rows(&[])?;
    let row = rows.iter().find(|row| row["sessionId"] == session && row["kind"] == "background" && row["pid"].as_u64() == pid.parse().ok());
    let Some(short) = row.and_then(|row| row["id"].as_str()).filter(|id| session.starts_with(id) && !id.is_empty()) else { return Ok(false) };
    run("claude", &["stop", short], None, QUICK)?.checked().map(|_| true)
}

const JOB: &str = "job-";

/// The name of the turn that runs in a session of the background, for [`stop`], when its mod is an old one that tells none.
/// It can wait for an answer that nobody sees there, and then it never gets the new mod. Nobody has a window of it that
/// would close, and it goes on with the next follow-up.
pub fn job_turn(data: &Path, session: &str) -> Option<String> {
    held(&JOBS).get(session).filter(|_| !mod_is_new(data, session)).map(|pid| format!("{JOB}{pid}"))
}

/// The sessions of the background with their programs, as Claude Code listed them last.
static JOBS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

pub(crate) fn note_job(session: &str, pid: Option<u64>) {
    let mut jobs = held(&JOBS);
    match pid {
        Some(pid) => jobs.insert(session.into(), pid),
        None => jobs.remove(session),
    };
}

/// Answers a question of Claude Code, see `Permission`. Nothing happens when it was answered there meanwhile.
pub fn permit(data: &Path, session: &str, id: &str, yes: bool) -> Res<()> {
    hand(data, session, "answer", &format!("{id} {}", if yes { "allow" } else { "deny" }))
}

/// Runs beside one question for as long as the mod waits for its answer, and prints that.
pub fn wait_for_answer(data: &Path, session: &str, id: &str) -> Res<()> {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // Claude Code is gone, also when it was killed.
        std::process::exit(0);
    });
    println!("{}", answered(&signal(data, session, "answer"), id));
    Ok(())
}

fn answered(file: &Path, id: &str) -> &'static str {
    loop {
        let said = std::fs::read_to_string(file).unwrap_or_default();
        for answer in ["allow", "deny"] {
            if said.strip_prefix(id) == Some(&format!(" {answer}")) && std::fs::remove_file(file).is_ok() {
                return answer;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Leaves something for a child of the mod, which takes the file away.
fn hand(data: &Path, session: &str, name: &str, text: &str) -> Res<()> {
    if !plugin_alive(data, session) {
        return Err(SILENT.into());
    }
    let file = signal(data, session, name);
    std::fs::write(&file, text)?;
    let began = Instant::now();
    while began.elapsed() < STOPS {
        if !file.exists() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Without a file it was taken in this moment.
    if std::fs::remove_file(&file).is_ok() { Err(SILENT.into()) } else { Ok(()) }
}

/// `rest` waits, and gives what there is to say besides. None ends it.
fn says(waiting: &Path, mut out: impl Write, mut rest: impl FnMut(Duration) -> Option<Option<&'static str>>) -> Res<()> {
    let (mut turn, mut last, stop) = (0, None, waiting.with_extension("stop"));
    loop {
        if turn % 50 == 0 {
            writeln!(out, "beat")?;
        }
        // The file is written anew with each change to the queue.
        let now = waiting.metadata().and_then(|file| file.modified()).ok();
        if now.is_some() && now != last {
            writeln!(out, "look")?;
        } else if now.is_some() && turn % 10 == 0 {
            writeln!(out, "again")?;
        }
        if let Ok(name) = std::fs::read_to_string(&stop)
            && !name.is_empty() // It is being written.
            && std::fs::remove_file(&stop).is_ok()
            && is_id(&name)
        {
            writeln!(out, "stop {name}")?;
        }
        out.flush()?;
        (turn, last) = (turn + 1, now);
        match rest(Duration::from_millis(200)) {
            None => return Ok(()),
            Some(None) => {}
            Some(Some(more)) => writeln!(out, "{more}")?,
        }
    }
}

/// The options that give a new session the mod, also where it is not installed.
pub(crate) fn with_mod(data: &Path, sender: Option<&str>) -> Res<[String; 4]> {
    Ok(["--plugin-dir".into(), mod_copy(data)?, "--settings".into(), settings(data, sender)])
}

/// The same after an update, for sessions that run with the one from before.
pub(crate) fn renew_copy(data: &Path) -> Res<()> {
    if data.join("claude-mod").exists() { mod_copy(data).map(drop) } else { Ok(()) }
}

/// A copy of the mod for sessions that AgentMind starts. Claude Code writes files of its own beside a mod that is given
/// this way, so it cannot be the one inside the app.
fn mod_copy(data: &Path) -> Res<String> {
    let folder = data.join("claude-mod");
    for (name, text) in [
        (".claude-plugin/plugin.json", include_str!("../claude-mod/.claude-plugin/plugin.json")),
        ("hooks/hooks.json", include_str!("../claude-mod/hooks/hooks.json")),
        ("hooks/register.js", include_str!("../claude-mod/hooks/register.js")),
        ("skills/sessions/SKILL.md", include_str!("../claude-mod/skills/sessions/SKILL.md")),
    ] {
        let file = folder.join(name);
        if std::fs::read(&file).is_ok_and(|there| there == text.as_bytes()) {
            continue;
        }
        std::fs::create_dir_all(file.with_file_name(""))?;
        std::fs::write(file, text)?;
    }
    Ok(folder.to_str().ok_or("AgentMind's folder has a name that Claude Code cannot read.")?.into())
}

/// Where the `agentmind` command is: beside this program, in an app that is installed.
fn program() -> PathBuf {
    let beside = std::env::current_exe().map(|me| me.with_file_name(format!("agentmind{}", std::env::consts::EXE_SUFFIX)));
    beside.ok().filter(|program| program.is_file()).unwrap_or("agentmind".into())
}

/// The same for an agent that starts it as its MCP server. None when it is not installed beside this program, because such a
/// server needs a full path.
pub(crate) fn server() -> Option<String> {
    Some(program()).filter(|program| program.is_absolute())?.into_os_string().into_string().ok()
}

/// The same as an agent on this computer writes it, in sh and in PowerShell alike. Git Bash on Windows would take each
/// `\` away. In quotes PowerShell needs an `&` before it.
pub fn in_shell() -> String {
    let path = program().to_string_lossy().into_owned();
    quoted(if cfg!(windows) { path.replace('\\', "/") } else { path })
}

fn quoted(path: String) -> String {
    match () {
        _ if path.chars().all(|c| c.is_alphanumeric() || "/._-:".contains(c)) => path,
        // The two shells do not agree on how to write one.
        _ if path.contains(|c: char| c == '\'' || c.is_control()) => "agentmind".into(),
        _ => format!("'{path}'"),
    }
}

/// Tells the copy of the mod where the `agentmind` command is. The session may also read the pictures and files that go with
/// messages, which are outside of its folder. One that a teammate starts reads only what the same one sent.
fn settings(data: &Path, sender: Option<&str>) -> String {
    let mut settings = json!({ "pluginConfigs": { "agentmind@inline": { "options": { "program": program().to_string_lossy() } } } });
    let folders = [pictures::folder(data), attached::folder(data)].map(|folder| sender.map_or(folder.clone(), |sender| attached::theirs(&folder, sender)));
    settings["permissions"] = json!({ "allow": folders.map(|folder| reads(&folder.to_string_lossy())) });
    settings.to_string()
}

/// The rule that lets Claude Code read a folder without a question. Two slashes begin a path from the root, and a drive of
/// Windows is written like a folder.
fn reads(folder: &str) -> String {
    let folder = folder.replace('\\', "/");
    let folder = match folder.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("{}/{rest}", drive.to_lowercase()),
        _ => folder.trim_start_matches('/').into(),
    };
    format!("Read(//{folder}/**)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rows: &[Value]) -> Vec<Mode> {
        let file = std::env::temp_dir().join(format!("agentmind-modes-{}-{:?}.jsonl", std::process::id(), std::thread::current().id()));
        std::fs::write(&file, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        let modes = modes(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        modes
    }

    fn prompt(mode: &str, kind: Option<&str>) -> Value {
        json!({ "type": "user", "permissionMode": mode, "sessionKind": kind, "message": { "content": "made up" } })
    }

    #[test]
    fn an_answer_reaches_only_the_question_it_is_for() {
        let data = std::env::temp_dir().join(format!("agentmind-answers-{}", std::process::id()));
        std::fs::create_dir_all(data.join("claude")).unwrap();
        assert!(permit(&data, "s", "q1", true).is_err(), "nobody is there");
        std::fs::write(signal(&data, "s", "alive"), "joins 2").unwrap();
        let file = signal(&data, "s", "answer");
        let (one, two) = (file.clone(), file.clone());
        std::thread::spawn(move || answered(&one, "q")); // The beginning of the name of another one.
        let waits = std::thread::spawn(move || answered(&two, "q1"));
        permit(&data, "s", "q1", false).unwrap();
        assert_eq!(waits.join().unwrap(), "deny");
        assert!(permit(&data, "s", "q2", true).is_err() && !file.exists(), "a late answer stays for nobody");

        // Only an old mod in the background is stopped as a whole.
        note_job("s", Some(7));
        assert_eq!(job_turn(&data, "s"), None);
        std::fs::write(signal(&data, "s", "alive"), "joins").unwrap();
        assert_eq!(job_turn(&data, "s").as_deref(), Some("job-7"));
        note_job("s", None);
        assert_eq!(job_turn(&data, "s"), None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn it_goes_on_in_the_last_mode_and_never_without_any_check() {
        let mode = |modes: &[Mode]| super::mode(modes, false).to_string();
        assert_eq!(mode(&[]), "default");
        assert_eq!(mode(&read(&[prompt("auto", None), prompt("acceptEdits", None)])), "acceptEdits");
        // Chosen after the last prompt. What a person writes about modes is not one.
        let chosen = json!({ "type": "permission-mode", "permissionMode": "plan" });
        let said = json!({ "type": "assistant", "message": { "content": r#"{"permissionMode":"auto"}"# } });
        let mut helper = prompt("auto", None);
        helper["isSidechain"] = json!(true);
        assert_eq!(mode(&read(&[prompt("auto", None), chosen, said, helper])), "plan");
        for other in ["bypassPermissions", "somethingNew"] {
            assert_eq!(mode(&read(&[prompt("auto", None), prompt(other, None)])), "default");
        }
        assert_eq!(super::mode(&read(&[prompt(BYPASS, None)]), true), BYPASS, "only after a yes of the person");
    }

    #[test]
    fn a_session_may_read_the_files_of_who_started_it() {
        assert_eq!([reads("/home/me/.agentmind/pictures"), reads(r"C:\Users\me\pictures")], ["Read(//home/me/.agentmind/pictures/**)", "Read(//c/Users/me/pictures/**)"]);
        let rules = |sender| serde_json::from_str::<Value>(&settings(Path::new("/data"), sender)).unwrap()["permissions"]["allow"].take();
        assert_eq!(rules(None), json!(["Read(//data/pictures/**)", "Read(//data/files/**)"]));
        let ana = "00112233445566778899aabbccddeeff";
        assert_eq!(rules(Some(&format!("{ana}0011"))), json!([format!("Read(//data/pictures/from-{ana}/**)"), format!("Read(//data/files/from-{ana}/**)")]));
    }

    #[test]
    fn an_agent_can_run_the_command_wherever_it_is() {
        let quoted = |path: &str| quoted(path.into());
        assert_eq!([quoted("/opt/agentmind"), quoted("C:/Müller/agentmind.exe")], ["/opt/agentmind", "C:/Müller/agentmind.exe"]);
        assert_eq!([quoted("/My Apps/$x/agentmind"), quoted("/it's/agentmind")], ["'/My Apps/$x/agentmind'", "agentmind"]);
    }

    #[test]
    fn the_mod_hears_at_once_when_the_queue_changes() {
        let file = std::env::temp_dir().join(format!("agentmind-says-{}.waiting", std::process::id()));
        let (mut out, mut turn) = (Vec::new(), 0);
        let written = |seconds| {
            let file = std::fs::File::create(&file).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
        };
        says(&file, &mut out, |_| {
            turn += 1;
            match turn {
                3 => written(1),
                5 => written(2),
                7 => std::fs::write(file.with_extension("stop"), "turn-1").unwrap(),
                8 => std::fs::write(file.with_extension("stop"), "turn-1\nlook").unwrap(),
                12 => std::fs::remove_file(&file).unwrap(),
                _ => {}
            }
            (turn < 51).then_some((turn == 1).then_some("live"))
        })
        .unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "beat\nlive\nlook\nlook\nstop turn-1\nagain\nbeat\n");
        assert!(!file.with_extension("stop").exists());
    }

    #[test]
    fn a_stop_that_nobody_takes_is_gone() {
        let data = std::env::temp_dir().join(format!("agentmind-claude-stop-{}", std::process::id()));
        std::fs::create_dir_all(data.join("claude")).unwrap();
        let file = signal(&data, "s", "stop");
        assert!(stop(&data, "s", "t").is_err() && !file.exists(), "there is no add-on");
        std::fs::write(signal(&data, "s", "alive"), "").unwrap();
        assert!(stop(&data, "s", "t").is_err() && !file.exists());
        let taken = file.clone();
        let child = std::thread::spawn(move || while std::fs::remove_file(&taken).is_err() {});
        stop(&data, "s", "t").unwrap();
        child.join().unwrap();
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_background_session_is_not_woken_with_more_rights() {
        let home = std::env::temp_dir().join(format!("agentmind-jobs-{}", std::process::id()));
        std::fs::create_dir_all(home.join("jobs/short")).unwrap();
        let (transcript, row) = (home.join("projects/w/id.jsonl"), json!({ "id": "short" }));
        let wakes = |flags: Value, rows: &[Value]| {
            std::fs::write(home.join("jobs/short/state.json"), json!({ "respawnFlags": flags }).to_string()).unwrap();
            let modes = read(rows);
            keeps(&job(&transcript, &row).and_then(|job| super::flags(&job)).unwrap(), &modes, mode(&modes, false))
        };
        let (bg, saved) = (Some("bg"), |mode: &str| json!(["--permission-mode", mode]));
        assert!(wakes(saved("acceptEdits"), &[prompt("acceptEdits", bg)]));
        assert!(wakes(saved("default"), &[prompt("auto", bg)]), "it gets fewer");
        assert!(!wakes(saved("auto"), &[prompt("default", bg)]) && !wakes(saved("bypassPermissions"), &[prompt("bypassPermissions", bg)]));
        assert!(!wakes(json!(["--dangerously-skip-permissions"]), &[prompt("default", bg)]));
        // Without a saved mode it gets that of new sessions, which is what it had only if it began this way.
        assert!(wakes(json!([]), &[prompt("auto", bg), prompt("auto", bg)]));
        assert!(!wakes(json!([]), &[prompt("default", None), prompt("default", bg)]));
        assert!(!wakes(json!([]), &[prompt("auto", bg), prompt("default", bg)]) && !wakes(json!([]), &[]));
        for text in ["{", "{}"] {
            std::fs::write(home.join("jobs/short/state.json"), text).unwrap();
            assert!(job(&transcript, &row).and_then(|job| flags(&job)).is_none(), "what cannot be read says nothing");
        }
        std::fs::remove_file(home.join("jobs/short/state.json")).unwrap();
        assert!(job(&transcript, &row).and_then(|job| flags(&job)).is_none());
        std::fs::remove_dir_all(home).unwrap();
    }
}
