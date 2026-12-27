//! The add-on in Claude Code: whether it is there, and adding, moving and removing it.

use super::{KEPT, QUICK, STATES, ask_agent, claude, older};
use crate::accounts::{Own, owns};
use crate::delivery;
use crate::{Agent, AgentState, Blocked, FollowUps, Res};
use agentmind::store::held;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// To add the mod or take it away.
const CHANGE: Duration = Duration::from_secs(60);
const ADD_ON: &str = "agentmind@agentmind";
/// The first Claude Code whose open sessions load a new add-on by themselves.
const LOADS_ALONE: &str = "2.1.339";
/// By the folder of its account, or None.
type ByAccount<T> = Mutex<BTreeMap<Option<PathBuf>, (Instant, T)>>;
/// Why Claude Code's sessions without a mod have none.
static NO_MOD: ByAccount<Blocked> = Mutex::new(BTreeMap::new());
/// Whether the added accounts have the mod.
static MODS: ByAccount<FollowUps> = Mutex::new(BTreeMap::new());
/// Held while the mod is added or moved, so that two changes never mix.
static CHANGING: Mutex<()> = Mutex::new(());

/// Whether Claude Code has the AgentMind mod, which its follow-ups need.
pub(super) fn claude_mod(own: Own) -> Res<FollowUps> {
    mod_in(&claude(own, &["plugin", "list", "--json"], QUICK)?.checked()?)
}

/// The same, kept for a moment like what `agent` says.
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

/// Whether the open sessions of this Claude Code start a new add-on by themselves. Before, a person has to say so in each.
pub fn loads_alone(version: &str) -> bool {
    !older(version, LOADS_ALONE)
}

/// Adds the mod to every account of Claude Code, or switches it on. Changes the person's settings, so only after their click. `place` is the
/// folder of the mod and the `agentmind` program, which Claude Code remembers. Doing it twice changes nothing.
pub fn add_mod(data: &Path, place: Option<(&Path, &Path)>) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let done = owns(data, Agent::Claude).iter().try_for_each(|own| add_to(own.as_deref(), place));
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

/// Gives a new account the mod when the usual one has it: the person said yes to it there, and this folder is new.
pub fn add_mod_to_new(own: &Path, place: Option<(&Path, &Path)>) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let done = if claude_mod(None)? == FollowUps::Ready { add_to(Some(own), place) } else { Ok(()) };
    forget();
    done
}

/// Moves a mod that the person added before to this AgentMind, when Claude Code still has the one of an AgentMind elsewhere,
/// whose folder may be gone, or an older one. Never adds it for someone who does not have it, and leaves one that is off.
pub fn move_mod(data: &Path, folder: &Path, program: &Path) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    // One that fails keeps no other from it.
    let done: Vec<_> =
        owns(data, Agent::Claude).iter().map(|own| move_in(own.as_deref(), data, folder, program)).collect();
    done.into_iter().collect()
}

fn move_in(own: Own, data: &Path, folder: &Path, program: &Path) -> Res<()> {
    let list = |args: &[&str]| claude(own, &[&["plugin"], args, &["list", "--json"]].concat(), QUICK)?.checked();
    let plugins: Vec<Value> = serde_json::from_str(&list(&[])?)?;
    // Between taking it out and adding it again AgentMind can end, and then the next one goes on here.
    let account = own.and_then(Path::file_name).map(|id| format!("-{}", id.to_string_lossy())).unwrap_or_default();
    let moves = data.join(format!("claude-mod-moves{account}"));
    if moves.exists() && !plugins.iter().any(|p| p["id"] == ADD_ON) {
        let done = install(own, folder, program).and_then(|_| Ok(std::fs::remove_file(moves)?));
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
    std::fs::write(&moves, "")?;
    // An open session loads the new one only when it saw the old one go, also while it waits for an answer.
    let done = take_out(own).and_then(|_| {
        delivery::let_go(data);
        install(own, folder, program)?;
        Ok(std::fs::remove_file(moves)?)
    });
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

/// Takes the mod away again, with everything that `add_mod` wrote into Claude Code's settings.
pub fn remove_mod(data: &Path) -> Res<()> {
    let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let has = |own: &PathBuf| !matches!(claude_mod(Some(own)), Ok(FollowUps::ModMissing));
    let added = owns(data, Agent::Claude).into_iter().flatten().filter(has);
    let done: Vec<_> = std::iter::once(take_out(None)).chain(added.map(|own| take_out(Some(&own)))).collect();
    let done = done.into_iter().collect();
    forget();
    done
}

fn change(own: Own, args: &[&str]) -> Res<()> {
    claude(own, &[&["plugin"], args].concat(), CHANGE)?.checked().map(drop)
}

/// What Claude Code said about the mod before is no longer true.
fn forget() {
    STATES.lock().unwrap_or_else(|e| e.into_inner()).remove(Agent::Claude.name());
    held(&NO_MOD).clear();
    held(&MODS).clear();
}

/// Why no plugin answers in an open session. Remembered for half a minute, because the dashboard asks for the live
/// sessions every few seconds.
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
