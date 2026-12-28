//! What the add-on in an open session is asked for: a stop, an answer, and the words that wait.

use super::{JOB, asked, live};
use crate::accounts::Own;
use crate::agents::{QUICK, claude, claude_rows};
use crate::{Res, plugin_alive, signal};
use agentmind::live::Answer;
use agentmind::models::is_id;
use agentmind::store::held;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the mod has to take a stop or an answer. It looks five times a second.
const STOPS: Duration = Duration::from_secs(3);
const SILENT: &str = "Claude Code did not answer.";
/// How long a turn has to end after its mod took the stop. Running tools are ended first.
const ENDS: Duration = Duration::from_secs(5);
const UNKNOWN: &str = "Claude Code took the stop, but did not say whether the turn ended. Look there.";
const GOES_ON: &str = "Claude Code took the stop and works on. Press Esc there.";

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
/// That the mod took it does not say that the turn ended. The mod says that in a file of its own, and for an older one the
/// list of Claude Code is asked. A session of the background that works on is put down as a whole: nobody has a window of it
/// that would close, and it goes on with the next follow-up. True then, because no mod says how the turn ended.
pub fn stop(data: &Path, own: Own, session: &str, turn: &str) -> Res<bool> {
    if let Some(pid) = turn.strip_prefix(JOB) {
        let row = open(own, session)?.filter(|row| row["pid"].as_u64() == pid.parse().ok());
        return row.map_or(Ok(false), |row| put_down(own, session, &row));
    }
    let stopped = signal(data, session, "stopped");
    let _ = std::fs::remove_file(&stopped); // Nobody waited for that one.
    let taken = hand(data, session, "stop", turn);
    let began = Instant::now();
    let row = loop {
        std::thread::sleep(Duration::from_millis(300));
        // It ended now, or before the stop came.
        if std::fs::read_to_string(&stopped).is_ok_and(|ended| ended == turn) {
            let _ = std::fs::remove_file(&stopped);
            return Ok(false);
        }
        let late = taken.is_err() || began.elapsed() > ENDS;
        match open(own, session) {
            Ok(Some(row)) if matches!(row["status"].as_str(), Some("busy" | "waiting")) => {
                if late {
                    break row;
                }
            }
            Ok(_) => return Ok(false),
            Err(_) if late => return taken.and(Err(UNKNOWN.into())),
            Err(_) => {}
        }
    };
    if row["kind"] == "background" {
        return put_down(own, session, &row);
    }
    taken.and(Err(GOES_ON.into()))
}

/// Ends a command that goes on in the background, through the mod. An older mod takes it for the name of a turn that does not
/// run, and says something else.
pub fn end_task(data: &Path, session: &str, task: &str) -> Res<()> {
    let stopped = signal(data, session, "stopped");
    let _ = std::fs::remove_file(&stopped);
    hand(data, session, "stop", &format!("task-{task}"))?;
    let began = Instant::now();
    while began.elapsed() < ENDS {
        if std::fs::read_to_string(&stopped).is_ok_and(|ended| ended == format!("ended {task}")) {
            let _ = std::fs::remove_file(&stopped);
            return crate::delivery::not_behind(data, session, task);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("Claude Code did not say that it ended this. Look there.".into())
}

/// What Claude Code says about a session that is open.
fn open(own: Own, session: &str) -> Res<Option<Value>> {
    Ok(claude_rows(own, &[])?.into_iter().find(|row| row["sessionId"] == session && row["pid"].is_u64()))
}

fn put_down(own: Own, session: &str, row: &Value) -> Res<bool> {
    let short =
        row["id"].as_str().filter(|id| row["kind"] == "background" && session.starts_with(id) && !id.is_empty());
    let Some(short) = short else { return Ok(false) };
    claude(own, &["stop", short], QUICK)?.checked().map(|_| true)
}

/// A name for [`stop`] for what a session of the background does when nobody named a turn: its mod is an old one, or it waits
/// before a turn begins, as with the question whose account it belongs to.
pub fn job_turn(session: &str) -> Option<String> {
    held(&JOBS).get(session).map(|(pid, _)| format!("{JOB}{pid}"))
}

/// The program of a session in the background, and the folder of its account when the person added that one.
type Job = (u64, Option<PathBuf>);
/// These sessions, as Claude Code listed them last.
static JOBS: Mutex<BTreeMap<String, Job>> = Mutex::new(BTreeMap::new());

pub(crate) fn note_job(session: &str, job: Option<Job>) {
    let mut jobs = held(&JOBS);
    match job {
        Some(job) => jobs.insert(session.into(), job),
        None => jobs.remove(session),
    };
}

/// The command by which the person opens a session of the background in a terminal, to see what it waits for. Claude Code
/// names it by the beginning of its id.
pub fn attach(session: &str) -> Option<String> {
    let short = session.get(..8).filter(|short| short.bytes().all(|c| c.is_ascii_alphanumeric()))?;
    held(&JOBS).contains_key(session).then(|| format!("claude attach {short}"))
}

/// Answers a question of Claude Code, see `Permission`. Nothing happens when it was answered there meanwhile.
pub fn permit(data: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
    let answer = match answer {
        // Also for a child that is as old as its session.
        Answer::Allow => "allow".into(),
        Answer::Deny => "deny".into(),
        other => serde_json::to_string(other)?,
    };
    hand(data, session, "answer", &format!("{id} {answer}"))
}

/// Runs beside one question for as long as the mod waits for its answer, and prints what Claude Code gets for it. The first
/// line of its input is the question. `plain` is for a mod from before AgentMind 0.5.4, which sends none and takes one word.
pub fn wait_for_answer(data: &Path, session: &str, id: &str, plain: bool) -> Res<()> {
    let mut asked = String::new();
    if !plain {
        std::io::stdin().lock().read_line(&mut asked)?;
    }
    let asked = (!plain).then(|| serde_json::from_str::<Value>(&asked)).transpose()?;
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // Claude Code is gone, also when it was killed.
        std::process::exit(0);
    });
    println!("{}", answered(&signal(data, session, "answer"), id, asked.as_ref()));
    Ok(())
}

pub(super) fn answered(file: &Path, id: &str, asked: Option<&Value>) -> String {
    loop {
        let said = std::fs::read_to_string(file).unwrap_or_default();
        let said = said.strip_prefix(id).and_then(|said| said.strip_prefix(' '));
        // Half of an answer that is still being written is none.
        if let Some(gives) = said.and_then(|said| gives(said, asked))
            && std::fs::remove_file(file).is_ok()
        {
            return gives;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn gives(said: &str, asked: Option<&Value>) -> Option<String> {
    let answer = match said {
        "allow" => Answer::Allow,
        "deny" => Answer::Deny,
        other => serde_json::from_str(other).ok()?,
    };
    match asked {
        Some(asked) => asked::decision(asked, &answer).map(|decision| decision.to_string()),
        None => matches!(answer, Answer::Allow | Answer::Deny).then(|| said.into()),
    }
}

/// Leaves something for a child of the mod, which takes the file away.
pub(super) fn hand(data: &Path, session: &str, name: &str, text: &str) -> Res<()> {
    if !plugin_alive(data, session) {
        return Err(SILENT.into());
    }
    let (file, began) = (signal(data, session, name), Instant::now());
    // Another page has just left something, which would be lost. What a crash left is taken by nobody.
    while file.exists() && began.elapsed() < STOPS {
        std::thread::sleep(Duration::from_millis(50));
    }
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
pub(super) fn says(
    waiting: &Path,
    mut out: impl Write,
    mut rest: impl FnMut(Duration) -> Option<Option<&'static str>>,
) -> Res<()> {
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
