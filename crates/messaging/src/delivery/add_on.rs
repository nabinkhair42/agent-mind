//! How an open Claude Code session takes its follow-ups: through the add-on, and files that both sides look at.

use super::{UNSURE, change, claim, claim_now, set_status, source};
use crate::queue::{chosen, command};
use crate::{Agent, Res, SCHEMA, claude, data_folder, free};
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::turns;
use agentmind::turns::Why;
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The next message for the Claude plugin in `session`, as JSON. While the session is `busy`, only one that the person wants
/// in the running turn. The plugin sends one at a time, so a row still marked "sending" here was interrupted.
pub fn claude_next(store: &Store, session: &str, busy: bool) -> Res<Option<String>> {
    store.conn.execute_batch(SCHEMA)?;
    // No row has this id, so what comes of it is not noted.
    if !busy && data_folder(store).is_some_and(|data| std::fs::remove_file(signal(data, session, "renew")).is_ok()) {
        return Ok(Some(
            serde_json::json!({ "id": 0, "text": "", "command": "reload-plugins", "args": "" }).to_string(),
        ));
    }
    change(store, session, |db| {
        db.execute(
            &format!("UPDATE follow_up SET status = 'failed: {UNSURE}' WHERE session = ?1 AND status = 'sending'"),
            [session],
        )?;
        // The turn that it went into is over, also when nobody reads the transcripts now.
        if busy {
            Ok(0)
        } else {
            db.execute(
                "UPDATE follow_up SET status = 'sent' WHERE session = ?1 AND status = 'given' AND now = 1",
                [session],
            )
        }
    })?;
    let next = loop {
        match if busy { claim_now(store, session)? } else { claim(store, session)? } {
            Some(c) if !c.by_person() && works_free(store, session)? => {
                set_status(store, session, c.id, &format!("failed: {}", free::KEPT))?
            }
            Some(c) => match holds(store, session, &c.choice)? {
                Holds::Yes => break Some(c),
                Holds::Later => {
                    set_status(store, session, c.id, "waiting")?;
                    break None;
                }
                Holds::No => set_status(store, session, c.id, &format!("failed: {CLAUDE_KEEPS}"))?,
            },
            None => break None,
        }
    };
    Ok(next.map(|c| {
        let (command, args) = command(&c.text).filter(|_| c.sender.is_none()).unzip();
        serde_json::json!({ "id": c.id, "text": c.text, "asUser": c.sender.is_none() && !c.told, "now": c.now, "command": command, "args": args, "model": c.choice.model, "effort": c.choice.effort, "mode": c.choice.mode }).to_string()
    }))
}

fn works_free(store: &Store, session: &str) -> Res<bool> {
    let path = source(store, session)?.unwrap_or_default().0;
    Ok(data_folder(store).is_some_and(|data| free::runs(data, Agent::Claude, session, Path::new(&path))))
}

/// Why an open Claude Code session cannot be changed from here: its mod is an old one, or it is open in a window and would
/// need another mode than Plan.
pub const CLAUDE_KEEPS: &str = "Change its model in Claude Code with /model, and its mode with Shift+Tab.";

enum Holds {
    Yes,
    /// After `claude::deliver` started it again in the other mode.
    Later,
    No,
}

/// Whether an open Claude Code session can work with this choice. Its transcript says the mode, which can change there at
/// any time.
fn holds(store: &Store, session: &str, choice: &Choice) -> Res<Holds> {
    let able = data_folder(store).is_some_and(|data| mod_is_new(data, session));
    if let Some(mode) = &choice.mode {
        let now = source(store, session)?.and_then(|(path, _)| claude::present(Path::new(&path)));
        if now.as_ref() != Some(mode) && !(able && mode == claude::PLAN) {
            return Ok(if data_folder(store).is_some_and(|data| claude::in_background(data, session)) {
                Holds::Later
            } else {
                Holds::No
            });
        }
    }
    let last = if able || choice.model.is_none() && choice.effort.is_none() {
        return Ok(Holds::Yes);
    } else {
        given_last(store, session)?
    };
    Ok(if (&choice.model, &choice.effort) == (&last.model, &last.effort) { Holds::Yes } else { Holds::No })
}

/// The choice that the session was started with. Then what waits behind that follow-up, for the same model, may go too.
// shortcut: a `/model` that somebody types there in between is not seen, use the session's own record when it is quick enough.
fn given_last(store: &Store, session: &str) -> Res<Choice> {
    let sql = "SELECT choice FROM follow_up WHERE session = ?1 AND computer IS NULL AND choice IS NOT NULL AND status IN ('given', 'sent') ORDER BY claimed_at DESC, id DESC LIMIT 1";
    Ok(chosen(store.conn.query_row(sql, [session], |r| r.get(0)).optional()?))
}

/// Records what Claude Code did with a message. Returns true when the plugin should wait for the user's next
/// turn before it asks again.
pub fn claude_done(store: &Store, id: i64, outcome: &str, reason: &str) -> Res<bool> {
    // Claude Code's documented words for "this never ran, and may be accepted later".
    const LATER: [&str; 5] = [
        "the session was stopped and nobody has sent input since",
        "was removed from the queue before it ran",
        "the host has ended its input",
        "--max-turns limit",
        "--max-budget-usd limit",
    ];
    // The reader never finds a text that begins with `<`, see `arrived`.
    let sql = "SELECT session, now IS NOT NULL AND trim(text) NOT LIKE '<%' FROM follow_up WHERE id = ?1";
    let row = store.conn.query_row(sql, [id], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).optional()?;
    // It was given up on, and then the person removed it.
    let Some((session, joins)) = row else { return Ok(false) };
    let later = outcome == "dropped" && LATER.iter().any(|known| reason.contains(known));
    let status = match outcome {
        // Claude reads it only after its present step, which can take minutes. Its transcript shows when.
        "sent" if joins => "given".into(),
        "sent" => "sent".into(),
        "dropped" if later => "waiting".into(),
        "dropped" => format!("failed: Claude Code did not accept this follow-up: {reason}"),
        _ => format!("failed: {UNSURE}"),
    };
    set_status(store, &session, id, &status)?;
    if later && reason.contains(LATER[0]) {
        change(store, &session, |db| turns::stops(db, &session, Why::Stopped))?;
    }
    Ok(later)
}

/// Is another one whenever the plugin starts in a Claude Code session, or says that it does something else now or has ended. What it
/// does, `live_sessions` knows.
pub fn signs(data: &Path) -> (usize, Option<SystemTime>) {
    let files = std::fs::read_dir(data.join("claude")).into_iter().flatten().flatten();
    files.fold((0, None), |(count, last), file| match file.path().extension().and_then(|end| end.to_str()) {
        Some("state") => (count + 1, last.max(file.metadata().and_then(|file| file.modified()).ok())),
        // It is written every ten seconds, so only that it is there says something: the plugin has started.
        Some("alive") => (count + 1, last),
        _ => (count, last),
    })
}

/// The files the Claude plugin shares with AgentMind: `.waiting`, `.alive`, `.state`, `.commands`, `.live`, `.stop`,
/// `.stopped`, `.tasks`, `.answer` and `.renew`.
pub(crate) fn signal(data: &Path, session: &str, name: &str) -> PathBuf {
    data.join("claude").join(format!("{session}.{name}"))
}

/// The plugin rewrites this file every ten seconds while it runs.
pub(crate) fn plugin_alive(data: &Path, session: &str) -> bool {
    let written = signal(data, session, "alive").metadata().and_then(|m| m.modified());
    written.is_ok_and(|at| at.elapsed().is_ok_and(|age| age < Duration::from_secs(30)))
}

/// What the mod last said that the session does: `busy`, `waiting` or `idle`. None without a mod, or with
/// an older one.
pub(crate) fn mod_says(data: &Path, session: &str) -> Option<String> {
    let said = std::fs::read_to_string(signal(data, session, "state")).ok()?;
    (plugin_alive(data, session) && !said.is_empty()).then_some(said)
}

/// The commands that go on in the background of a session, as its mod said it at the end of the last turn.
pub(crate) fn behind(data: &Path, session: &str) -> Vec<String> {
    let said = std::fs::read(signal(data, session, "tasks")).ok().filter(|_| plugin_alive(data, session));
    let tasks: Vec<serde_json::Value> = said.and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    crate::claude::commands_behind(&tasks)
}

/// Those of them that were ended from here. Claude Code does not write that down.
pub fn tasks_ended(data: &Path, session: &str) -> Vec<String> {
    std::fs::read_to_string(signal(data, session, "ended")).unwrap_or_default().lines().map(String::from).collect()
}

/// One of them was ended from here. The mod itself says it only at the end of the next turn.
pub(crate) fn not_behind(data: &Path, session: &str, task: &str) -> Res<()> {
    let file = signal(data, session, "tasks");
    let mut tasks: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(&file).unwrap_or_default()).unwrap_or_default();
    tasks.retain(|one| one["id"] != task);
    std::fs::write(file, serde_json::to_vec(&tasks)?)?;
    let all = tasks_ended(data, session).into_iter().chain([task.into()]).collect::<Vec<_>>().join("\n");
    Ok(std::fs::write(signal(data, session, "ended"), all)?)
}

/// Whether that is one which names its turns and takes a model, see `beat` in the mod.
pub(crate) fn mod_is_new(data: &Path, session: &str) -> bool {
    plugin_alive(data, session) && std::fs::read(signal(data, session, "alive")).is_ok_and(|says| says == b"joins 2")
}

/// How long an open session has to see that its mod was taken out. It looks at its settings every few seconds, and tells
/// nobody: 4 seconds were enough when tried.
const LETS_GO: Duration = Duration::from_secs(8);

/// Waits until each open session has let go of the mod that was taken out.
pub(crate) fn let_go(data: &Path) {
    if with_mod(data).iter().any(|session| plugin_alive(data, session)) {
        std::thread::sleep(LETS_GO);
    }
}

/// The sessions whose mod said that it runs, also long ago.
fn with_mod(data: &Path) -> Vec<String> {
    let files = std::fs::read_dir(data.join("claude")).into_iter().flatten().flatten();
    files.filter_map(|file| Some(file.file_name().to_string_lossy().strip_suffix(".alive")?.to_string())).collect()
}

/// Lets each session of the background that still runs the mod of an older AgentMind load it again as soon as it is free.
/// Claude Code does that only when told, and `move_mod` reaches the others.
pub fn renew_mods(data: &Path) -> Res<()> {
    claude::renew_copy(data)?;
    let old: Vec<_> = with_mod(data)
        .into_iter()
        .filter(|session| plugin_alive(data, session) && !mod_is_new(data, session))
        .collect();
    let jobs = if old.is_empty() { Vec::new() } else { claude::jobs(data) };
    // In a window the command would only be refused, and stand in the conversation.
    for session in old.iter().filter(|session| jobs.contains(session)) {
        std::fs::write(signal(data, session, "renew"), "")?;
        std::fs::write(signal(data, session, "waiting"), "")?;
    }
    Ok(())
}
