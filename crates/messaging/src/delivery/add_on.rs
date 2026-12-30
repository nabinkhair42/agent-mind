use super::{Claimed, UNSURE, change, claim, claim_now, set_status, source};
use crate::queue::{chosen, command};
use crate::{Agent, Blocked, Res, SCHEMA, accounts, claude, data_folder, free, lead};
use agentmind::accounts::Accounts;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::turns;
use agentmind::turns::Why;
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// As JSON. While the session is `busy`, only one that the person wants in the running turn. The plugin sends one at a
/// time, so a row still marked "sending" here was interrupted.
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
            Some(c) if !c.by_person() && !c.pushed && works_free(store, session)? => {
                set_status(store, session, c.id, &format!("failed: {}", free::KEPT))?
            }
            Some(c) if let Err(why) = lead::may_choose(store, session, &c) => {
                lead::without_choice(store, session, &c, &why.to_string())?
            }
            Some(c) => match holds(store, session, &c)? {
                Holds::Yes => {
                    lead::note_choice(store, session, &c, agentmind::live::now())?;
                    break Some(c);
                }
                Holds::Later => {
                    set_status(store, session, c.id, "waiting")?;
                    break None;
                }
                Holds::No if c.chosen_by_agent() => lead::without_choice(store, session, &c, CLAUDE_KEEPS)?,
                Holds::No => set_status(store, session, c.id, &format!("failed: {CLAUDE_KEEPS}"))?,
                Holds::OtherAccount(name) => set_status(
                    store,
                    session,
                    c.id,
                    &format!("failed: This is for {name}. {}", Blocked::OpenElsewhere),
                )?,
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

/// Its mod is an old one, or it is open in a window and would need another mode than Plan.
pub const CLAUDE_KEEPS: &str = "Change its model in Claude Code with /model, and its mode with Shift+Tab.";

enum Holds {
    Yes,
    Later,
    No,
    /// The person chose that account for this one, and has the session open in Claude Code with another login.
    OtherAccount(String),
}

/// Its transcript says the mode, which can change there at any time.
fn holds(store: &Store, session: &str, followup: &Claimed) -> Res<Holds> {
    let choice = &followup.choice;
    if followup.login
        && let Some((data, (path, _))) = data_folder(store).zip(source(store, session)?)
    {
        // Claude Code gives its own folder to what it starts.
        let program = accounts::variable(Agent::Claude).and_then(std::env::var_os).map(PathBuf::from);
        let Ok(chosen) = accounts::of(data, Path::new(&path)) else {
            return Ok(Holds::OtherAccount("an account that was removed".into()));
        };
        if accounts::own(data, &program.unwrap_or_default()).ok() != Some(chosen.as_ref().map(|one| one.folder.clone()))
        {
            let login = Accounts::read(data).login(Agent::Claude, chosen.as_ref().map(|one| &*one.id));
            return Ok(Holds::OtherAccount(login.map_or("another account".into(), |login| login.full())));
        }
    }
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

/// What waits behind that follow-up, for the same model, may go too.
// shortcut: a `/model` that somebody types there in between is not seen, use the session's own record when it is quick enough.
fn given_last(store: &Store, session: &str) -> Res<Choice> {
    let sql = "SELECT choice FROM follow_up WHERE session = ?1 AND computer IS NULL AND choice IS NOT NULL AND status IN ('given', 'sent') ORDER BY claimed_at DESC, id DESC LIMIT 1";
    Ok(chosen(store.conn.query_row(sql, [session], |r| r.get(0)).optional()?))
}

/// True when the plugin should wait for the user's next turn before it asks again.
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

/// Changes when the plugin starts in a session, ends, or says that the session does something else.
pub fn signs(data: &Path) -> (usize, Option<SystemTime>) {
    let files = std::fs::read_dir(data.join("claude")).into_iter().flatten().flatten();
    files.fold((0, None), |(count, last), file| match file.path().extension().and_then(|end| end.to_str()) {
        // Not `file.metadata()`: on Windows that is what the folder lists, which can be older than the file itself.
        Some("state") => (count + 1, last.max(std::fs::metadata(file.path()).and_then(|file| file.modified()).ok())),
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

/// `busy`, `waiting` or `idle`. None without a mod, or with an older one.
pub(crate) fn mod_says(data: &Path, session: &str) -> Option<String> {
    let said = std::fs::read_to_string(signal(data, session, "state")).ok()?;
    (plugin_alive(data, session) && !said.is_empty()).then_some(said)
}

/// As its mod said it at the end of the last turn.
pub(crate) fn behind(data: &Path, session: &str) -> Vec<String> {
    let said = std::fs::read(signal(data, session, "tasks")).ok().filter(|_| plugin_alive(data, session));
    let tasks: Vec<serde_json::Value> = said.and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    crate::claude::commands_behind(&tasks)
}

/// Claude Code does not write that down.
pub fn tasks_ended(data: &Path, session: &str) -> Vec<String> {
    std::fs::read_to_string(signal(data, session, "ended")).unwrap_or_default().lines().map(String::from).collect()
}

/// The mod itself says it only at the end of the next turn.
pub(crate) fn not_behind(data: &Path, session: &str, task: &str) -> Res<()> {
    let file = signal(data, session, "tasks");
    let mut tasks: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(&file).unwrap_or_default()).unwrap_or_default();
    tasks.retain(|one| one["id"] != task);
    std::fs::write(file, serde_json::to_vec(&tasks)?)?;
    let all = tasks_ended(data, session).into_iter().chain([task.into()]).collect::<Vec<_>>().join("\n");
    Ok(std::fs::write(signal(data, session, "ended"), all)?)
}

/// It names its turns and takes a model, see `beat` in the mod.
pub(crate) fn mod_is_new(data: &Path, session: &str) -> bool {
    plugin_alive(data, session) && std::fs::read(signal(data, session, "alive")).is_ok_and(|says| says == b"joins 2")
}

/// An open session looks at its settings every few seconds, and tells nobody: 4 seconds were enough when tried.
const LETS_GO: Duration = Duration::from_secs(8);

pub(crate) fn let_go(data: &Path) {
    if with_mod(data).iter().any(|session| plugin_alive(data, session)) {
        std::thread::sleep(LETS_GO);
    }
}

/// Also those whose mod ran long ago.
fn with_mod(data: &Path) -> Vec<String> {
    let files = std::fs::read_dir(data.join("claude")).into_iter().flatten().flatten();
    files.filter_map(|file| Some(file.file_name().to_string_lossy().strip_suffix(".alive")?.to_string())).collect()
}

/// Claude Code loads a newer mod in the background only when told. `move_mod` reaches the others.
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
