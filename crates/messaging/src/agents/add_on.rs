use super::{KEPT, QUICK, STATES, ask_agent, claude, older};
use crate::accounts::{Own, owns};
use crate::delivery;
use crate::{Agent, AgentState, Blocked, FollowUps, Res};
use agentmind::accounts::Accounts;
use agentmind::store::held;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CHANGE: Duration = Duration::from_secs(60);
const ADD_ON: &str = "agentmind@agentmind";
/// The first Claude Code whose open sessions load a new add-on by themselves.
const LOADS_ALONE: &str = "2.1.339";
type ByAccount<T> = Mutex<BTreeMap<Option<PathBuf>, (Instant, T)>>;
static NO_MOD: ByAccount<Blocked> = Mutex::new(BTreeMap::new());
static MODS: ByAccount<FollowUps> = Mutex::new(BTreeMap::new());
/// So that two changes never mix.
static CHANGING: Mutex<()> = Mutex::new(());

pub(super) fn claude_mod(own: Own) -> Res<FollowUps> {
    mod_in(&claude(own, &["plugin", "list", "--json"], QUICK)?.checked()?)
}

pub(super) fn add_on_of(own: Own) -> Res<FollowUps> {
    let own = own.map(PathBuf::from);
    if let Some((at, known)) = held(&MODS).get(&own)
        && at.elapsed() < KEPT
    {
        return Ok(*known);
    }
    let now = claude_mod(own.as_deref())?;
    held(&MODS).insert(own, (Instant::now(), now));
    Ok(now)
}

pub(super) fn mod_in(listed: &str) -> Res<FollowUps> {
    let plugins: Vec<Value> = serde_json::from_str(listed)
        .map_err(|_| "Claude Code did not list its plugins in a form AgentMind can read.")?;
    Ok(match plugins.iter().find(|p| p["id"] == ADD_ON) {
        Some(plugin) if plugin["enabled"] == true => FollowUps::Ready,
        Some(_) => FollowUps::ModOff,
        None => FollowUps::ModMissing,
    })
}

/// Before that version a person has to say so in each open session.
pub fn loads_alone(version: &str) -> bool {
    !older(version, LOADS_ALONE)
}

/// Only after a click of the person, whose settings change. `place` is the folder of the mod and the `agentmind`
/// program, which Claude Code keeps. Twice is harmless.
pub fn add_mod(data: &Path, place: Option<(&Path, &Path)>) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let done = owns(data, Agent::Claude)
        .iter()
        .try_for_each(|own| add_to(own.as_deref(), place).and_then(|()| no_move(data, own.as_deref())));
    forget();
    done
}

fn add_to(own: Own, place: Option<(&Path, &Path)>) -> Res<()> {
    match claude_mod(own)? {
        FollowUps::ModOff => change(own, &["enable", ADD_ON]),
        FollowUps::ModMissing => {
            let (folder, program) = place
                .ok_or("AgentMind cannot find its add-on. Install AgentMind on this computer first, then try again.")?;
            install(own, folder, program)
        }
        _ => Ok(()),
    }
}

/// Only when the usual account has it: the person said yes to it there, and this folder is new.
pub fn add_mod_to_new(own: &Path, place: Option<(&Path, &Path)>) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let done = if claude_mod(None)? == FollowUps::Ready { add_to(Some(own), place) } else { Ok(()) };
    forget();
    done
}

/// When Claude Code still has the mod of an AgentMind elsewhere, whose folder may be gone, or an older one. Never adds
/// it for someone who does not have it, and leaves one that is off.
pub fn move_mod(data: &Path, folder: &Path, program: &Path) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    // One that fails keeps no other from it.
    let done: Vec<_> =
        owns(data, Agent::Claude).iter().map(|own| move_in(own.as_deref(), data, folder, program)).collect();
    done.into_iter().collect()
}

/// Says that a move took the add-on out and did not add it again yet. Between the two AgentMind can end, and then the next one
/// goes on there. It must not outlive that, or the add-on comes back to a person who removed it.
fn note_of_move(data: &Path, own: Own) -> PathBuf {
    let account = own.and_then(Path::file_name).map(|id| format!("-{}", id.to_string_lossy())).unwrap_or_default();
    data.join(format!("claude-mod-moves{account}"))
}

fn no_move(data: &Path, own: Own) -> Res<()> {
    match std::fs::remove_file(note_of_move(data, own)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn move_in(own: Own, data: &Path, folder: &Path, program: &Path) -> Res<()> {
    let list = |args: &[&str]| claude(own, &[&["plugin"], args, &["list", "--json"]].concat(), QUICK)?.checked();
    let plugins: Vec<Value> = serde_json::from_str(&list(&[])?)?;
    let moves = note_of_move(data, own);
    if plugins.iter().any(|p| p["id"] == ADD_ON) {
        no_move(data, own)?;
    } else if moves.exists() {
        let done = install(own, folder, program).and_then(|_| no_move(data, own));
        forget();
        return done;
    }
    let Some(plugin) = plugins.iter().find(|p| p["id"] == ADD_ON && p["enabled"] == true) else { return Ok(()) };
    let markets: Vec<Value> = serde_json::from_str(&list(&["marketplace"])?)?;
    // One that does not come from a folder was not added by AgentMind.
    let Some(from) = markets.iter().find(|m| m["name"] == "agentmind").and_then(|m| m["path"].as_str()) else {
        return Ok(());
    };
    let same =
        Path::new(from).canonicalize().is_ok_and(|from| folder.canonicalize().is_ok_and(|folder| from == folder));
    if same && !older(plugin["version"].as_str().unwrap_or_default(), env!("CARGO_PKG_VERSION")) {
        return Ok(());
    }
    std::fs::write(moves, "")?;
    // An open session loads the new one only when it saw the old one go, also while it waits for an answer.
    let done = take_out(own).and_then(|_| {
        delivery::let_go(data);
        install(own, folder, program)?;
        no_move(data, own)
    });
    // Claude Code did not take it out, so nothing is left to go on with.
    if done.is_err() && matches!(claude_mod(own), Ok(FollowUps::Ready | FollowUps::ModOff)) {
        no_move(data, own)?;
    }
    forget();
    done
}

fn install(own: Own, folder: &Path, program: &Path) -> Res<()> {
    let paths = folder.to_str().zip(program.to_str());
    let (folder, program) = paths.ok_or("AgentMind lies in a folder whose name Claude Code cannot read.")?;
    change(own, &["install", "agentmind", "--marketplace", folder, "--config", &format!("program={program}")])
}

fn take_out(own: Own) -> Res<()> {
    change(own, &["uninstall", ADD_ON]).and_then(|_| change(own, &["marketplace", "remove", "agentmind"]))
}

/// From every account that has it. One that fails keeps no other from it, and the person hears which one it was.
pub fn remove_mod(data: &Path) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let accounts = Accounts::read(data);
    let logins = accounts.logins(Agent::Claude);
    let failed: Vec<String> = logins
        .iter()
        .filter_map(|login| {
            let own = login.id.as_deref().and_then(|id| accounts.account(id)).map(|account| account.folder.as_path());
            let done = no_move(data, own).and_then(|()| match claude_mod(own) {
                Ok(FollowUps::ModMissing) => Ok(()),
                // Without a list it may be there, so taking it out is tried.
                _ => take_out(own),
            });
            let why = done.err()?;
            Some(if logins.len() > 1 { format!("{}: {why}", login.name) } else { why.to_string() })
        })
        .collect();
    forget();
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n").into()) }
}

fn change(own: Own, args: &[&str]) -> Res<()> {
    claude(own, &[&["plugin"], args].concat(), CHANGE)?.checked().map(drop)
}

fn forget() {
    STATES.lock().unwrap_or_else(|e| e.into_inner()).remove(Agent::Claude.name());
    held(&NO_MOD).clear();
    held(&MODS).clear();
}

/// Remembered for half a minute, because the dashboard asks for the live sessions every few seconds.
pub(super) fn no_plugin(own: Own) -> Blocked {
    let mut last = held(&NO_MOD);
    let account = own.map(PathBuf::from);
    if let Some((at, why)) = last.get(&account)
        && at.elapsed() < Duration::from_secs(30)
    {
        return *why;
    }
    let state = ask_agent(Agent::Claude).and_then(|state| match state {
        AgentState::Found { version, follow_ups } if own.is_some() && follow_ups != FollowUps::UpdateNeeded => {
            Ok(AgentState::Found { version, follow_ups: claude_mod(own)? })
        }
        state => Ok(state),
    });
    let why = match state {
        Ok(AgentState::Found { follow_ups: FollowUps::UpdateNeeded, .. }) => Blocked::UpdateClaude,
        Ok(AgentState::Found { follow_ups: FollowUps::Ready, version }) if loads_alone(&version) => Blocked::Starting,
        Ok(AgentState::Found { follow_ups: FollowUps::Ready, .. }) => Blocked::RestartSession,
        Ok(AgentState::Found { follow_ups: FollowUps::ModOff, .. }) => Blocked::ModOff,
        Ok(AgentState::Found { follow_ups: FollowUps::ModMissing, .. }) => Blocked::InstallPlugin,
        // It may be there, so nobody is told to add it.
        _ => Blocked::NoAnswer,
    };
    last.insert(account, (Instant::now(), why));
    why
}
