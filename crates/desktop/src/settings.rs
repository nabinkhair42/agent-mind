//! What Settings says about the team and the agents, and what it accepts.

use crate::app::{
    AgentState, App, CLAUDE_NEEDED, Computer, FollowUps, HERE, INVITE_LIFE, Link, Login, MAX_NAME, Over, Reply, Step,
    Why, loads_alone, program,
};
use crate::graph::{Agent, Session};
use crate::import::{Import, Imported, Unread};
use crate::words::{self, AddOn, ago, count};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whether AgentMind has an icon in the tray, behind which it goes on without a window. `ui/tray.rs` keeps it.
pub static IN_TRAY: AtomicBool = AtomicBool::new(false);

/// What the window's close button does. Not on a Mac, where AgentMind goes on.
pub fn closing() -> &'static str {
    match IN_TRAY.load(Ordering::Relaxed) {
        true if cfg!(windows) => "AgentMind goes on beside the clock. Quit it there.",
        true => "AgentMind goes on in the tray. Quit it there.",
        false => {
            "Closing the window quits AgentMind. Follow-ups wait, and this device is offline for your team until you open it again."
        }
    }
}

/// How many bytes the files in a folder have. It reads the disk.
pub fn folder_size(folder: &Path) -> std::io::Result<u64> {
    let sizes = fs::read_dir(folder)?.map(|entry| {
        let entry = entry?;
        let about = entry.metadata()?;
        if about.is_dir() { folder_size(&entry.path()) } else { Ok(about.len()) }
    });
    // A file can be gone since its folder was read.
    Ok(sizes.flatten().sum())
}

/// "312 MB", "1.2 GB".
pub fn room(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => "Less than 1 MB".into(),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// Why this cannot be the name of a computer.
pub fn name_problem(name: &str) -> Option<String> {
    match name.trim().chars().count() {
        0 => Some("Write a name, so that your team can tell the devices apart.".into()),
        n if n > MAX_NAME => Some(format!("A name can have {MAX_NAME} characters. This one has {n}.")),
        _ => None,
    }
}

/// Whether a teammate's computer can be reached, in a word, and how old its sessions here are or what is wrong.
pub fn status(computer: &Computer, link: &Link, now: i64) -> (&'static str, String) {
    let synced = seconds(&computer.synced_at).map_or("Never synced".into(), |at| since("Synced", at, now));
    let wrong = || link.problem(&computer.name).unwrap_or_default();
    match link {
        Link::Connecting => ("Connecting", synced),
        Link::FirstSync(0) => ("Online", "Getting its sessions".into()),
        Link::FirstSync(percent) => ("Online", format!("Getting its sessions, {percent}%")),
        Link::Online => ("Online", synced),
        Link::Offline => ("Offline", synced),
        Link::Disconnected => ("Disconnected", synced),
        Link::DisconnectedThere => ("Disconnected", "Press Reconnect on that device.".into()),
        Link::Removed => ("Removed", wrong()),
        Link::Stopped(_) => ("Not syncing", wrong()),
    }
}

/// "Synced just now", "Archived 3 h ago".
pub fn since(what: &str, at: i64, now: i64) -> String {
    match ago(at, now).as_str() {
        "Now" => format!("{what} just now"),
        ago => format!("{what} {ago} ago"),
    }
}

/// How far the reading is, or what it found. `seen` says that this page saw it run.
pub fn look(import: &Import, seen: bool) -> Option<String> {
    match (import.progress, import.found) {
        (Some((checked, all)), _) if import.reading && all > 0 => {
            Some(format!("{} of {}", words::number(checked), count(all, "file")))
        }
        _ if import.reading => Some("Reading…".into()),
        (_, Some(0)) if seen => Some("Everything was imported already".into()),
        (_, Some(new)) if seen => Some(count(new, "new session")),
        _ => None,
    }
}

/// "214 sessions · Imported 5 min ago".
pub fn imported(agent: &Imported, now: i64) -> String {
    let sessions = count(agent.sessions, "session");
    agent.at.map(|at| format!("{sessions} · {}", since("Imported", at, now))).unwrap_or(sessions)
}

/// How many files could not be read, then a line for each of the first folders and one for the rest.
pub fn unread(all: &[Unread]) -> Option<(String, Vec<String>)> {
    const SHOWN: usize = 3;
    let files: usize = all.iter().map(|u| u.files).sum();
    let mut lines: Vec<String> = all.iter().take(SHOWN).map(|u| format!("{} · {}", u.folder, u.why)).collect();
    if all.len() > SHOWN {
        lines.push(format!("And in {}.", count(all.len() - SHOWN, "more folder")));
    }
    (files > 0).then(|| (format!("{} could not be read", count(files, "file")), lines))
}

/// Which archived sessions the person wants to see.
#[derive(Default)]
pub struct Wanted<'a> {
    pub words: &'a str,
    pub project: Option<&'a str>,
    /// `HERE` or the name of another computer.
    pub computer: Option<&'a str>,
}

/// The computer of a session, as `Wanted` names it.
pub fn place(session: &Session) -> &str {
    words::computer(session).unwrap_or(HERE)
}

/// The archived sessions that match, the latest archived first. `when` says by the id of each when it was archived.
pub fn archived(sessions: &[Arc<Session>], when: &BTreeMap<String, i64>, wanted: &Wanted) -> Vec<(Arc<Session>, i64)> {
    let matches = words::matches(wanted.words);
    let fits = |s: &Session| {
        wanted.project.is_none_or(|project| project == s.project)
            && wanted.computer.is_none_or(|computer| computer == place(s))
            && matches(s)
    };
    let mut found: Vec<_> =
        sessions.iter().filter_map(|s| when.get(&s.id).filter(|_| fits(s)).map(|at| (s.clone(), *at))).collect();
    found.sort_by(|(a, x), (b, y)| (Reverse(x), &a.id).cmp(&(Reverse(y), &b.id)));
    found
}

/// `2026-01-31T14:05:00.000Z` as seconds since 1970. None for a computer that never synced.
fn seconds(at: &str) -> Option<i64> {
    let part = |from: usize, to: usize| at.get(from..to)?.parse::<i64>().ok();
    let year = part(0, 4)?;
    let month = part(5, 7)?;
    let day = part(8, 10)?;
    // Years that begin in March, so that the leap day is their last one.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 719_469;
    Some(((days * 24 + part(11, 13)?) * 60 + part(14, 16)?) * 60 + part(17, 19)?)
}

/// How long an invite still works. None when its time ran out.
pub fn time_left(age: Duration) -> Option<String> {
    let left = INVITE_LIFE.checked_sub(age)?.as_secs();
    Some(match left {
        0 => return None,
        1..60 => "Less than a minute left".into(),
        _ => format!("{} left", count(left.div_ceil(60) as usize, "minute")),
    })
}

/// The start of an invite, to recognize it by. The secret is at its end and never drawn.
pub fn beginning(invite: &str) -> String {
    format!("{}…", invite.get(..24).unwrap_or_default())
}

/// How far looking for other computers on the network has come.
pub struct Search {
    /// There is at least one.
    pub found: bool,
    pub waited: Duration,
    /// The system itself is in the way.
    pub blocked: bool,
}

/// What to do while this computer looks for others on the network.
pub fn searching(Search { found, waited, blocked }: Search) -> &'static str {
    match blocked {
        _ if found => "Press Connect. The other device then shows a code to type here.",
        _ if waited < Duration::from_secs(15) => r#"Press "Look for devices" on the other device too."#,
        true if cfg!(target_os = "macos") => {
            "Allow AgentMind in System Settings > Privacy & Security > Local Network, or use an invite."
        }
        true => "Allow AgentMind in Windows Firewall, or use an invite.",
        false => "No device found yet. Use an invite instead.",
    }
}

/// What will be shared once the code is right. `here` and `there` are the sizes of the two teams, where 1 is no team, and
/// `removed` is how many computers this one ever removed.
pub fn sharing(here: usize, there: usize, removed: usize) -> String {
    let joins = match (here > 1, there > 1) {
        (false, false) => "The two devices will see each other's sessions.".into(),
        (false, true) => {
            format!("This device joins a team of {}. All of them will see each other's sessions.", words::number(there))
        }
        (true, false) => format!(
            "The other device joins your team of {}. All of them will see each other's sessions.",
            words::number(here)
        ),
        (true, true) => "Both devices already have a team. Two different teams cannot be connected.".into(),
    };
    if removed > 0 && there > 1 {
        format!("{joins} Devices that you removed before will be out of that team.")
    } else {
        joins
    }
}

/// The digits of a code: as they are drawn, and as a screen reader says them, one by one.
pub fn digits(all: &str) -> (String, String) {
    let all: Vec<String> = all.chars().filter(char::is_ascii_digit).map(String::from).collect();
    (all.chunks(3).map(|part| part.concat()).collect::<Vec<_>>().join(" "), all.join(", "))
}

/// What happens after the right code was typed, and how connecting ended. None before that.
pub fn outcome(step: &Step) -> Option<Result<String, String>> {
    Some(match step {
        Step::Looking | Step::Calling(_) | Step::Typing { .. } | Step::Showing { .. } => return None,
        Step::Connecting => Ok("Connecting. This can take up to a minute.".into()),
        Step::Connected { dropped } => Ok(match &dropped[..] {
            [] => "Connected.".into(),
            [one] => format!("Connected. {one} is out of the team, because another device had removed it."),
            [most @ .., last] => format!(
                "Connected. {} and {last} are out of the team, because another device had removed them.",
                most.join(", ")
            ),
        }),
        Step::Failed(why) => Err(match why {
            Why::WrongCode => "That was not the code. Nothing was shared.".into(),
            Why::NoAnswer => "The other device does not answer. Press Connect there, or use an invite.".into(),
            Why::Busy => "The other device is busy. Try again in a moment.".into(),
            Why::Stopped => "The other device stopped. Nothing was shared.".into(),
            Why::TooLong => "This took too long. Press Connect again.".into(),
            Why::OtherVersion => "The other device has another version. Update AgentMind on both.".into(),
            Why::NotJoinedThere => "The other device did not join. Its screen says why.".into(),
            Why::NotJoined(why) => format!("The devices did not connect. {why}"),
        }),
    })
}

/// Why this computer looks no longer, and whether something is wrong.
pub fn over(over: &Over) -> Result<String, String> {
    match over {
        Over::Time => Ok("AgentMind stopped looking after ten minutes.".into()),
        Over::Attempts => Err("AgentMind stopped looking after three wrong codes. Look again to get a new one.".into()),
        Over::Broken(why) => Err(format!("This device cannot look for others. Use an invite. {why}")),
    }
}

/// What a page says about one agent.
#[derive(PartialEq, Debug, Default)]
pub struct Standing {
    /// What needs the person, in a word or two. None while all is well.
    pub needs: Option<&'static str>,
    pub line: String,
    /// What to do about it, and the command for that.
    pub step: Option<String>,
    pub command: Option<String>,
    pub add_on: Option<AddOn>,
}

fn sessions_here(agent: Agent, sessions: &[Arc<Session>]) -> impl Iterator<Item = &Arc<Session>> {
    sessions.iter().filter(move |s| s.agent == Some(agent) && s.computer.is_none())
}

/// Neither installed nor ever used on this computer.
pub fn absent(agent: Agent, state: &AgentState, sessions: &[Arc<Session>]) -> bool {
    *state == AgentState::NotFound && sessions_here(agent, sessions).next().is_none()
}

/// A program on Windows keeps the PATH that it was opened with.
fn install(name: &str) -> String {
    let again = if cfg!(windows) { ", and open AgentMind again" } else { "" };
    format!("Install {name}{again}. It is ready when this command works in a terminal.")
}

/// Which sessions run without the add-on, by the name of the first one, and when that ends.
fn not_started(first: &str, all: usize) -> String {
    let first = crate::mention::title(first);
    match all {
        1 => format!("\"{first}\" starts the add-on when its turn ends, or when you open it again."),
        _ => format!(
            "\"{first}\" and {} more start the add-on when their turn ends, or when you open them again.",
            all - 1
        ),
    }
}

/// The account before this one that has the same address. They mostly share one limit.
pub fn same_login(logins: &[Login], ix: usize) -> Option<&str> {
    let email = Some(&logins[ix].who.email).filter(|email| !email.is_empty())?;
    logins[..ix].iter().find(|other| other.who.email.eq_ignore_ascii_case(email)).map(Login::title)
}

/// Whether an agent is on this computer and follow-ups reach it.
pub fn standing(agent: Agent, state: &AgentState, sessions: &[Arc<Session>]) -> Standing {
    let (name, program) = (words::agent(Some(agent)).unwrap_or_default(), program(agent));
    let open = || sessions_here(agent, sessions).filter(|s| s.is_open());
    let (all, can) = (open().count(), open().filter(|s| s.blocked.is_none()).count());
    let step = |needs, line: &str, step: &str, command: Option<&str>| Standing {
        needs: Some(needs),
        line: line.into(),
        step: Some(step.into()),
        command: command.map(Into::into),
        add_on: None,
    };
    if agent == Agent::Cline && !matches!(state, AgentState::Failed(_)) {
        return Standing {
            line: "Its sessions are shown here. Go on with them in Cline.".into(),
            ..Standing::default()
        };
    }
    let (version, follow_ups) = match state {
        // They also run in an editor or an app, without a command.
        AgentState::NotFound if agent == Agent::Copilot => ("", &FollowUps::Ready),
        AgentState::NotFound if matches!(agent, Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok) => {
            let line = format!("Its sessions are shown here. To write to them, install its {program} command.");
            return Standing { line, ..Standing::default() };
        }
        AgentState::NotFound => {
            let line = format!("The {program} command was not found on this device.");
            return step("Not found", &line, &install(name), Some(&format!("{program} --version")));
        }
        AgentState::Failed(why) => {
            return Standing { needs: Some("Not working"), line: why.clone(), ..Standing::default() };
        }
        AgentState::Found { version, follow_ups } => (version.as_str(), follow_ups),
    };
    match follow_ups {
        FollowUps::UpdateNeeded => {
            let line = format!(
                "Follow-ups do not reach it, because version {version} is too old. They need version {CLAUDE_NEEDED} or later."
            );
            step(
                "Update needed",
                &line,
                "Run this command in a terminal to update it. Then restart its open sessions.",
                Some("claude update"),
            )
        }
        FollowUps::ModMissing => {
            let line = "Follow-ups do not reach its open sessions, because Claude Code has no AgentMind add-on yet.";
            Standing {
                add_on: Some(AddOn::Add),
                ..step(
                    "Add-on missing",
                    line,
                    "Adding it changes your Claude Code settings. You can remove it here again.",
                    None,
                )
            }
        }
        FollowUps::ModOff => {
            let line = "Follow-ups do not reach its open sessions, because the AgentMind add-on is switched off in Claude Code.";
            Standing {
                add_on: Some(AddOn::SwitchOn),
                ..step("Add-on off", line, "Switching it on changes your Claude Code settings.", None)
            }
        }
        // The sessions tell sooner than the agent's program when one was restarted.
        FollowUps::Ready | FollowUps::RestartNeeded => {
            let line = match (all, can) {
                _ if all == can => "Ready".into(),
                (1, _) => "Follow-ups do not reach its open session.".into(),
                (_, 0) => format!("Follow-ups do not reach its {all} open sessions."),
                _ => format!("Follow-ups reach {can} of {all} open sessions."),
            };
            match agent {
                Agent::Claude if all == can => Standing { line, add_on: Some(AddOn::Remove), ..Standing::default() },
                Agent::Claude if loads_alone(version) => Standing {
                    // One that is reached shows that the add-on works.
                    needs: (can == 0).then_some("Add-on not started"),
                    line,
                    step: open().find(|s| s.blocked.is_some()).map(|first| not_started(&first.title, all - can)),
                    command: None,
                    add_on: Some(AddOn::Remove),
                },
                Agent::Claude => Standing {
                    add_on: Some(AddOn::Remove),
                    ..step(
                        "Restart needed",
                        &line,
                        "Type this in each session that was open before the add-on was there, or restart the session.",
                        Some("/reload-plugins"),
                    )
                },
                _ => Standing { line, ..Standing::default() },
            }
        }
    }
}

/// The add-on that came with the running app, and the program it calls. None when the app is not installed: Claude Code
/// keeps these paths, so they must last.
fn add_on(app: &Path) -> Option<(PathBuf, PathBuf)> {
    let folder = app.parent()?;
    let (installed, add_on) = if cfg!(target_os = "macos") {
        (app.starts_with("/Applications"), folder.parent()?.join("Resources/claude-mod"))
    } else if cfg!(windows) {
        // Written by the installer. Without it, this is a folder that can be deleted any day.
        (folder.join("uninstall.exe").is_file(), folder.join("claude-mod"))
    } else {
        (true, folder.parent()?.join("share/agentmind/claude-mod"))
    };
    let program = folder.join(format!("agentmind{}", std::env::consts::EXE_SUFFIX));
    (installed && add_on.is_dir() && program.is_file()).then_some((add_on, program))
}

/// The one of this app.
pub fn add_on_here() -> Option<(PathBuf, PathBuf)> {
    add_on(&std::env::current_exe().ok()?)
}

/// After an install in another place, or an update: Claude Code goes on with the add-on of this app, if it had one.
pub fn move_add_on(backend: &App) {
    if let Some((add_on, program)) = add_on_here() {
        backend.move_claude_mod(&add_on, &program);
    }
}

/// Does what the person clicked. Takes up to a minute.
pub fn change_add_on(backend: &App, change: AddOn) -> Reply<()> {
    if change == AddOn::Remove {
        return backend.remove_claude_mod();
    }
    let place = add_on_here();
    backend.add_claude_mod(place.as_ref().map(|(add_on, program)| (add_on.as_path(), program.as_path())))
}

#[cfg(test)]
mod tests;
