//! What Settings says about the team and the agents, and what it accepts.

use crate::app::{AgentState, App, CLAUDE_NEEDED, Computer, FollowUps, HERE, INVITE_LIFE, Link, MAX_NAME, Over, Reply, Step, Why, loads_alone};
use crate::graph::{Agent, Session, State};
use crate::import::{Import, Imported, Unread};
use crate::words::{self, AddOn, ago, count};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// What the window's close button does, which `main.rs` decides. Not on a Mac, where AgentMind goes on.
pub const CLOSING: &str = if cfg!(windows) {
    "AgentMind goes on beside the clock. Quit it there."
} else {
    "Closing the window quits AgentMind. Follow-ups wait, and this device is offline for your team until you open it again."
};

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
        (Some((checked, all)), _) if import.reading && all > 0 => Some(format!("{} of {}", words::number(checked), count(all, "file"))),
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
    let fits = |s: &Session| wanted.project.is_none_or(|project| project == s.project) && wanted.computer.is_none_or(|computer| computer == place(s)) && matches(s);
    let mut found: Vec<_> = sessions.iter().filter_map(|s| when.get(&s.id).filter(|_| fits(s)).map(|at| (s.clone(), *at))).collect();
    found.sort_by(|(a, x), (b, y)| (Reverse(x), &a.id).cmp(&(Reverse(y), &b.id)));
    found
}

/// `2026-01-31T14:05:00.000Z` as seconds since 1970. None for a computer that never synced.
fn seconds(at: &str) -> Option<i64> {
    let part = |from: usize, to: usize| at.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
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

/// What to do while this computer looks for others on the network. `blocked` says that the system itself is in the way.
pub fn searching(found: bool, waited: Duration, blocked: bool) -> &'static str {
    match blocked {
        _ if found => "Press Connect. The other device then shows a code to type here.",
        _ if waited < Duration::from_secs(15) => r#"Press "Look for devices" on the other device too."#,
        true if cfg!(target_os = "macos") => "Allow AgentMind in System Settings > Privacy & Security > Local Network, or use an invite.",
        true => "Allow AgentMind in Windows Firewall, or use an invite.",
        false => "No device found yet. Use an invite instead.",
    }
}

/// What will be shared once the code is right. `here` and `there` are the sizes of the two teams, where 1 is no team, and
/// `removed` is how many computers this one ever removed.
pub fn sharing(here: usize, there: usize, removed: usize) -> String {
    let joins = match (here > 1, there > 1) {
        (false, false) => "The two devices will see each other's sessions.".into(),
        (false, true) => format!("This device joins a team of {}. All of them will see each other's sessions.", words::number(there)),
        (true, false) => format!("The other device joins your team of {}. All of them will see each other's sessions.", words::number(here)),
        (true, true) => "Both devices already have a team. Two different teams cannot be connected.".into(),
    };
    if removed > 0 && there > 1 { format!("{joins} Devices that you removed before will be out of that team.") } else { joins }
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
            [most @ .., last] => format!("Connected. {} and {last} are out of the team, because another device had removed them.", most.join(", ")),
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

/// Whether an agent is on this computer and follow-ups reach it.
/// A program on Windows keeps the PATH that it was opened with.
fn install(name: &str) -> String {
    let again = if cfg!(windows) { ", and open AgentMind again" } else { "" };
    format!("Install {name}{again}. It is ready when this command works in a terminal.")
}

pub fn standing(agent: Agent, state: &AgentState, sessions: &[Arc<Session>]) -> Standing {
    let (name, program) = (words::agent(Some(agent)).unwrap_or_default(), agent.name());
    let open = || sessions_here(agent, sessions).filter(|s| !matches!(s.state, State::Finished | State::Elsewhere | State::Looking | State::Unknown));
    let (all, can) = (open().count(), open().filter(|s| s.blocked.is_none()).count());
    let step = |needs, line: &str, step: &str, command: Option<&str>| Standing { needs: Some(needs), line: line.into(), step: Some(step.into()), command: command.map(Into::into), add_on: None };
    let (version, follow_ups) = match state {
        // They also run in an editor or an app, without a command.
        AgentState::NotFound if matches!(agent, Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor) => ("", &FollowUps::Ready),
        AgentState::NotFound => {
            let line = format!("The {program} command was not found on this device.");
            return step("Not found", &line, &install(name), Some(&format!("{program} --version")))
        }
        AgentState::Failed(why) => return Standing { needs: Some("Not working"), line: why.clone(), ..Standing::default() },
        AgentState::Found { version, follow_ups } => (version.as_str(), follow_ups),
    };
    match follow_ups {
        FollowUps::UpdateNeeded => {
            let line = format!("Follow-ups do not reach it, because version {version} is too old. They need version {CLAUDE_NEEDED} or later.");
            step("Update needed", &line, "Run this command in a terminal to update it. Then restart its open sessions.", Some("claude update"))
        }
        FollowUps::ModMissing => {
            let line = "Follow-ups do not reach its open sessions, because Claude Code has no AgentMind add-on yet.";
            Standing { add_on: Some(AddOn::Add), ..step("Add-on missing", line, "Adding it changes your Claude Code settings. You can remove it here again.", None) }
        }
        FollowUps::ModOff => {
            let line = "Follow-ups do not reach its open sessions, because the AgentMind add-on is switched off in Claude Code.";
            Standing { add_on: Some(AddOn::SwitchOn), ..step("Add-on off", line, "Switching it on changes your Claude Code settings.", None) }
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
                Agent::Antigravity => Standing { line: "Its sessions are shown here. They take no follow-ups yet.".into(), ..Standing::default() },
                Agent::Kiro => Standing { line: format!("Its sessions are shown here. {}", words::KIRO_ONLY_READ), ..Standing::default() },
                Agent::Cursor => Standing { line: format!("Its sessions are shown here. {}", words::CURSOR_ONLY_READ), ..Standing::default() },
                Agent::Claude if all == can => Standing { line, add_on: Some(AddOn::Remove), ..Standing::default() },
                Agent::Claude => {
                    let (needs, how, command) = match loads_alone(version) {
                        true => ("Add-on not started", "Sessions that were already open start the add-on by themselves within seconds. Restart one that does not.", None),
                        false => ("Restart needed", "Type this in each session that was open before the add-on was there, or restart the session.", Some("/reload-plugins")),
                    };
                    Standing { add_on: Some(AddOn::Remove), ..step(needs, &line, how, command) }
                }
                _ if all == can => Standing { line, ..Standing::default() },
                Agent::Copilot => Standing { line: format!("{line} Only sessions in VS Code take them."), ..Standing::default() },
                Agent::Codex | Agent::OpenCode => Standing { line, ..Standing::default() },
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

fn here() -> Option<(PathBuf, PathBuf)> {
    add_on(&std::env::current_exe().ok()?)
}

/// After an install in another place, or an update: Claude Code goes on with the add-on of this app, if it had one.
pub fn move_add_on(backend: &App) {
    if let Some((add_on, program)) = here() {
        backend.move_claude_mod(&add_on, &program);
    }
}

/// Does what the person clicked. Takes up to a minute.
pub fn change_add_on(backend: &App, change: AddOn) -> Reply<()> {
    if change == AddOn::Remove {
        return backend.remove_claude_mod();
    }
    let place = here();
    backend.add_claude_mod(place.as_ref().map(|(add_on, program)| (add_on.as_path(), program.as_path())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_neither_empty_nor_too_long() {
        assert_eq!(name_problem(" Studio Mac "), None);
        assert_eq!(name_problem(&"ü".repeat(MAX_NAME)), None);
        assert!(name_problem(" \t").is_some());
        assert!(name_problem(&"ü".repeat(MAX_NAME + 1)).unwrap().contains("61"));
    }

    #[test]
    fn a_computer_says_whether_it_can_be_reached() {
        let one = |id: &str, name: &str, synced_at: &str| Computer {
            id: id.into(),
            name: name.into(),
            synced_at: synced_at.into(),
            online: false,
            mine: false,
        };
        let now = 1_772_323_500; // 2026-03-01T00:05:00Z
        let all = [
            one("a", "Laptop", "2026-03-01T00:04:30.000Z"),
            one("b", "Office PC", ""),
            one("c", "Studio Mac", "2026-02-28T21:05:00.000Z"),
            one("d", "Studio Mac", ""),
        ];
        assert_eq!(
            [(0, Link::Online), (1, Link::Connecting), (1, Link::FirstSync(0)), (1, Link::FirstSync(40)), (2, Link::Offline), (2, Link::Disconnected), (2, Link::DisconnectedThere), (3, Link::Removed)]
                .map(|(ix, link)| status(&all[ix], &link, now))
                .each_ref()
                .map(|(word, note)| (*word, note.as_str())),
            [
                ("Online", "Synced just now"),
                ("Connecting", "Never synced"),
                ("Online", "Getting its sessions"),
                ("Online", "Getting its sessions, 40%"),
                ("Offline", "Synced 3 h ago"),
                ("Disconnected", "Synced 3 h ago"),
                ("Disconnected", "Press Reconnect on that device."),
                ("Removed", "Studio Mac no longer knows this device. Ask for a new invite."),
            ]
        );
        assert_eq!([seconds("1970-01-01T00:00:01.000Z"), seconds("2024-02-29T12:00:00.000Z"), seconds("soon")], [Some(1), Some(1_709_208_000), None]);
    }

    #[test]
    fn a_folder_says_how_much_room_it_takes() {
        assert_eq!([0, 999_999, 1_000_000, 312_900_000, 1_240_000_000].map(room), ["Less than 1 MB", "Less than 1 MB", "1 MB", "312 MB", "1.2 GB"]);
        let folder = std::env::temp_dir().join(format!("agentmind-room-{}", std::process::id()));
        fs::create_dir_all(folder.join("inner")).unwrap();
        fs::write(folder.join("a"), [0; 10]).unwrap();
        fs::write(folder.join("inner/b"), [0; 5]).unwrap();
        assert_eq!(folder_size(&folder).unwrap(), 15);
        fs::remove_dir_all(&folder).unwrap();
        assert!(folder_size(&folder).is_err());
    }

    #[test]
    fn an_invite_counts_down_and_keeps_its_secret() {
        let left = |secs| time_left(Duration::from_secs(secs));
        assert_eq!([left(0), left(1), left(541)].map(Option::unwrap), ["10 minutes left", "10 minutes left", "Less than a minute left"]);
        assert_eq!((left(540).unwrap().as_str(), left(600), left(900)), ("1 minute left", None, None));
        assert_eq!(beginning(&format!("agentmind-{}", "x".repeat(300))).chars().count(), 25);
        assert_eq!(beginning("short"), "…");
    }

    #[test]
    fn who_joins_whom_is_told_before_anybody_types() {
        let says = |here, there, removed, start: &str, end: &str| {
            let all = sharing(here, there, removed);
            assert!(all.starts_with(start) && all.ends_with(end), "{here} and {there}: {all}");
        };
        let gone = "see each other's sessions.";
        says(1, 1, 0, "The two devices will", gone);
        says(1, 4, 0, "This device joins a team of 4. All", gone);
        says(3, 1, 0, "The other device joins your team of 3. All", gone);
        says(3, 4, 0, "Both devices already have a team.", "Two different teams cannot be connected.");
        // Removals come along, and matter only to a team.
        says(1, 1, 2, "The two devices will", gone);
        says(3, 1, 2, "The other device joins", gone);
        says(1, 4, 1, "This device joins", "Devices that you removed before will be out of that team.");
        says(3, 4, 2, "Both devices already", "Devices that you removed before will be out of that team.");
    }

    #[test]
    fn looking_and_connecting_say_what_to_do_next() {
        let secs = Duration::from_secs;
        let there = |text: &str| text.starts_with("Press \"Look for devices\"");
        assert!(there(searching(false, secs(14), true)) && searching(true, secs(60), true).starts_with("Press Connect"));
        assert_eq!(searching(false, secs(15), false), "No device found yet. Use an invite instead.");
        assert!(searching(false, secs(15), true).starts_with("Allow AgentMind in "));
        assert_eq!(digits("482913"), ("482 913".into(), "4, 8, 2, 9, 1, 3".into()));
        assert_eq!(digits("482 913").0, "482 913");

        let before = [Step::Looking, Step::Calling("a".into()), Step::Typing { here: 1, there: 1, removed: 0, wrong: 0 }];
        assert!(before.iter().all(|step| outcome(step).is_none()));
        let connected = |names: &[&str]| outcome(&Step::Connected { dropped: names.iter().map(|name| name.to_string()).collect() }).unwrap().unwrap();
        assert_eq!(connected(&[]), "Connected.");
        assert_eq!(connected(&["Cy's laptop"]), "Connected. Cy's laptop is out of the team, because another device had removed it.");
        assert_eq!(connected(&["A", "B", "C"]), "Connected. A, B and C are out of the team, because another device had removed them.");
        assert!(outcome(&Step::Failed(Why::WrongCode)).unwrap().is_err_and(|why| why.contains("Nothing was shared")));
        assert!(over(&Over::Time).is_ok() && over(&Over::Attempts).is_err() && over(&Over::Broken("Made up.".into())).unwrap_err().ends_with("Made up."));
    }

    fn session(id: &str, blocked: bool) -> Arc<Session> {
        Arc::new(Session {
            id: id.into(),
            title: format!("Fix {id}"),
            project: "acme/shop".into(),
            at: 0,
            agent: Some(Agent::Claude),
            computer: None,
            state: State::Ready,
            needs_you: None,
            blocked: blocked.then(|| "made up".into()),
            folder: None,
            worktree: None,
            latest: Default::default(),
            agents_working: 0,
            queued: 0,
            failed: None,
            followup: None,
            model: None,
            effort: None,
            was_open: false,
            goes_on: false,
            needs_app: false,
            joinable: false,
            paused: None,
            rights: None,
            earlier: Vec::new(),
            speaks: None,
        })
    }

    #[test]
    fn the_latest_archived_session_is_first() {
        let mut sessions = ["a", "b", "c", "d"].map(|id| session(id, false));
        let far = Arc::get_mut(&mut sessions[0]).unwrap();
        (far.computer, far.project) = (Some("Ben's PC".into()), "local/blog".into());
        let here = sessions[1].project.clone();
        let when = BTreeMap::from([("a".into(), 5), ("b".into(), 9), ("d".into(), 5), ("gone".into(), 7)]);
        let show = |wanted: Wanted| archived(&sessions, &when, &wanted).iter().map(|(s, at)| format!("{} {at}", s.id)).collect::<Vec<_>>();
        let ids = |words| show(Wanted { words, ..Wanted::default() });
        assert_eq!(show(Wanted { project: Some(&here), ..Wanted::default() }), ["b 9", "d 5"]);
        assert_eq!(show(Wanted { computer: Some("Ben's PC"), ..Wanted::default() }), ["a 5"]);
        assert!(show(Wanted { computer: Some(HERE), project: Some("local/blog"), ..Wanted::default() }).is_empty());
        assert_eq!(ids(""), ["b 9", "a 5", "d 5"]);
        assert_eq!(ids(" SHOP  fix d "), ["d 5"]);
        assert!(ids("shop cart").is_empty(), "every word must match");
        assert_eq!([since("Archived", 100, 130), since("Archived", 100, 7300)], ["Archived just now", "Archived 2 h ago"]);
    }

    #[test]
    fn the_import_says_how_far_it_is_and_what_it_found() {
        let at = |reading, progress, found| Import { reading, progress, found, ..Import::default() };
        let look = |import: Import| super::look(&import, true);
        assert_eq!(
            [at(true, None, None), at(true, Some((312, 1204)), None), at(true, Some((0, 0)), None), at(false, None, Some(0)), at(false, None, Some(18)), at(false, None, None)].map(look),
            [Some("Reading…"), Some("312 of 1,204 files"), Some("Reading…"), Some("Everything was imported already"), Some("18 new sessions"), None].map(|text| text.map(String::from))
        );
        assert_eq!(super::look(&at(false, None, Some(18)), false), None, "an older answer is no news");

        let agent = |sessions, at| imported(&Imported { agent: Agent::Codex, sessions, at }, 7300);
        assert_eq!([agent(1, None), agent(1204, Some(100))], ["1 session", "1,204 sessions · Imported 2 h ago"]);

        let folder = |n: usize| Unread { folder: format!("~/made-up/{n}"), why: "It is damaged.", files: n };
        assert_eq!(unread(&[]), None);
        assert_eq!(unread(&[folder(1)]), Some(("1 file could not be read".into(), vec!["~/made-up/1 · It is damaged.".into()])));
        let (files, lines) = unread(&[1, 2, 3, 4, 5].map(folder)).unwrap();
        assert_eq!((files.as_str(), lines.len(), lines[3].as_str()), ("15 files could not be read", 4, "And in 2 more folders."));
    }

    #[test]
    fn an_agent_says_what_it_needs() {
        let found = |follow_ups| AgentState::Found { version: "2.1.0".into(), follow_ups };
        let says = |state: AgentState, sessions: &[Arc<Session>]| {
            let all = standing(Agent::Claude, &state, sessions);
            (all.needs.unwrap_or_default(), all.line, all.command.unwrap_or_default())
        };
        let (free, stuck) = (session("a", false), session("a", true));
        assert!(absent(Agent::OpenCode, &AgentState::NotFound, std::slice::from_ref(&free)), "only another agent was used here");
        assert!(!absent(Agent::Claude, &AgentState::NotFound, std::slice::from_ref(&free)) && !absent(Agent::Codex, &found(FollowUps::Ready), &[]));
        let line = |agent| standing(agent, &AgentState::NotFound, &[]).line;
        assert_eq!(line(Agent::Antigravity), "Its sessions are shown here. They take no follow-ups yet.");
        assert_eq!(line(Agent::Kiro), format!("Its sessions are shown here. {}", words::KIRO_ONLY_READ));
        assert_eq!(line(Agent::Cursor), format!("Its sessions are shown here. {}", words::CURSOR_ONLY_READ));
        assert_eq!(line(Agent::Copilot), "Ready");
        assert_eq!(says(found(FollowUps::Ready), &[]), ("", "Ready".into(), "".into()));
        assert_eq!(says(found(FollowUps::Ready), &[free.clone(), free.clone()]), ("", "Ready".into(), "".into()));
        assert_eq!(says(found(FollowUps::Ready), &[free, stuck]), ("Restart needed", "Follow-ups reach 1 of 2 open sessions.".into(), "/reload-plugins".into()));
        let add_on = |follow_ups| standing(Agent::Claude, &found(follow_ups), &[]).add_on;
        assert_eq!([FollowUps::ModMissing, FollowUps::ModOff, FollowUps::Ready, FollowUps::UpdateNeeded].map(add_on), [Some(AddOn::Add), Some(AddOn::SwitchOn), Some(AddOn::Remove), None]);
        let new = AgentState::Found { version: "2.1.339".into(), follow_ups: FollowUps::Ready };
        assert_eq!(standing(Agent::Claude, &new, &[session("a", true)]).command, None, "it starts the add-on by itself");
        let old = "Follow-ups do not reach it, because version 2.1.0 is too old. They need version 2.1.333 or later.";
        assert_eq!(says(found(FollowUps::UpdateNeeded), &[]), ("Update needed", old.into(), "claude update".into()));
        let missing = says(AgentState::NotFound, &[]);
        assert_eq!((missing.0, missing.2.as_str()), ("Not found", "claude --version"));
        assert_eq!(says(AgentState::Failed("made up".into()), &[]), ("Not working", "made up".into(), "".into()));
    }
}
