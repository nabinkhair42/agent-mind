use crate::app::{
    AgentState, App, CLAUDE_NEEDED, Computer, FollowUps, HERE, HowToUpdate, INVITE_LIFE, Link, Login, MAX_NAME, Over,
    Removal, Reply, Step, UpdateFailed, WHOLE, Why, behind_newest, loads_alone, program,
};
use crate::graph::{Agent, Session};
use crate::import::{Found, Import, Imported, Unread};
use crate::words::{self, AddOn, ago, count};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// `ui/tray.rs` keeps it.
pub static IN_TRAY: AtomicBool = AtomicBool::new(false);

/// Whether the end of the window is the end of AgentMind. Never on a Mac, and elsewhere only without a tray.
pub fn closing_quits() -> bool {
    !cfg!(target_os = "macos") && !IN_TRAY.load(Ordering::Relaxed)
}

/// It reads the disk.
pub fn folder_size(folder: &Path) -> std::io::Result<u64> {
    let sizes = fs::read_dir(folder)?.map(|entry| {
        let entry = entry?;
        // Not `entry.metadata()`: on Windows that can have the size from before the open database grew.
        let about = entry.path().symlink_metadata()?;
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

pub fn name_problem(name: &str) -> Option<String> {
    match name.trim().chars().count() {
        0 => Some("Write a name, so that your team can tell the devices apart.".into()),
        n if n > MAX_NAME => Some(format!("A name can have {MAX_NAME} characters. This one has {n}.")),
        _ => None,
    }
}

/// In a word, and how old its sessions here are or what is wrong.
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

/// `seen` says that this page saw it run.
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

/// What would be read of an agent: "87 sessions · ~/.claude", or only the folder where the names do not say it.
pub fn found(found: &Found) -> String {
    found.sessions.map_or(found.folder.clone(), |sessions| format!("{} · {}", count(sessions, "session"), found.folder))
}

/// The button of the question at the first start: "Import from 2 agents", or with the name of the one. None when all are off.
pub fn import_from(on: &[Agent]) -> Option<String> {
    match on {
        [] => None,
        [one] => Some(format!("Import from {}", words::agent(Some(*one)).unwrap_or_default())),
        all => Some(format!("Import from {}", count(all.len(), "agent"))),
    }
}

/// The question before Remove in Settings > Import (issue 91): its title, its line and its button. `team` when other
/// devices are connected. When nothing can go, why.
pub fn removing(agent: Agent, removal: Removal, team: bool) -> Result<(String, String, String), String> {
    let name = words::agent(Some(agent)).unwrap_or_default();
    let stay = |n: usize, what: &str| match n {
        0 => String::new(),
        1 => format!(" 1 that {what} stays."),
        n => format!(" {n} that {what} stay."),
    };
    let stay = stay(removal.begun, "you began in AgentMind") + &stay(removal.works, "works now");
    if removal.goes == 0 {
        return Err(format!("Nothing of {name} can go now.{stay}"));
    }
    let from = if team { ", here and on all connected devices" } else { " on this device" };
    let about = format!(
        "They go from AgentMind{from}. {name} keeps its own files, and you can import them again by switching it on.{stay}"
    );
    let title = format!("Remove the sessions of {name} from AgentMind?");
    Ok((title, about, format!("Remove {}", count(removal.goes, "session"))))
}

/// How many files, then a line for each of the first folders and one for the rest.
pub fn unread(all: &[Unread]) -> Option<(String, Vec<String>)> {
    const SHOWN: usize = 3;
    let files: usize = all.iter().map(|u| u.files).sum();
    let mut lines: Vec<String> = all.iter().take(SHOWN).map(|u| format!("{} · {}", u.folder, u.why)).collect();
    if all.len() > SHOWN {
        lines.push(format!("And in {}.", count(all.len() - SHOWN, "more folder")));
    }
    (files > 0).then(|| (format!("{} could not be read", count(files, "file")), lines))
}

#[derive(Default)]
pub struct Wanted<'a> {
    pub words: &'a str,
    pub project: Option<&'a str>,
    /// `HERE` or the name of another computer.
    pub computer: Option<&'a str>,
}

pub fn place(session: &Session) -> &str {
    words::computer(session).unwrap_or(HERE)
}

/// The latest archived first. `when` says by the id of each when it was archived.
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

pub fn time_left(age: Duration) -> Option<String> {
    let left = INVITE_LIFE.checked_sub(age)?.as_secs();
    Some(match left {
        0 => return None,
        1..60 => "Less than a minute left".into(),
        _ => format!("{} left", count(left.div_ceil(60) as usize, "minute")),
    })
}

/// To recognize it by. The secret is at its end and never drawn.
pub fn beginning(invite: &str) -> String {
    format!("{}…", invite.get(..24).unwrap_or_default())
}

pub struct Search {
    pub found: bool,
    pub waited: Duration,
    /// The system itself is in the way.
    pub blocked: bool,
}

pub fn searching(Search { found, waited, blocked }: Search) -> &'static str {
    match blocked {
        _ if found => "",
        _ if waited < Duration::from_secs(15) => r#"Press "Look for devices" on the other device too."#,
        true if cfg!(target_os = "macos") => {
            "Allow AgentMind in System Settings > Privacy & Security > Local Network, or use an invite."
        }
        true => "Allow AgentMind in Windows Firewall, or use an invite.",
        false => "No device found yet. Use an invite instead.",
    }
}

/// `here` and `there` are the sizes of the two teams, where 1 is no team, and `removed` how many this one ever removed.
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
    let whole = if here > 1 && there > 1 { joins } else { format!("{joins} {WHOLE}") };
    if removed > 0 && there > 1 {
        format!("{whole} Devices that you removed before will be out of that team.")
    } else {
        whole
    }
}

/// As they are drawn, and as a screen reader says them, one by one.
pub fn digits(all: &str) -> (String, String) {
    let all: Vec<String> = all.chars().filter(char::is_ascii_digit).map(String::from).collect();
    (all.chunks(3).map(|part| part.concat()).collect::<Vec<_>>().join(" "), all.join(", "))
}

/// Also how connecting ended. None before the right code was typed.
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

/// Err when something is wrong.
pub fn over(over: &Over) -> Result<String, String> {
    match over {
        Over::Time => Ok("AgentMind stopped looking after ten minutes.".into()),
        Over::Attempts => Err("AgentMind stopped looking after three wrong codes. Look again to get a new one.".into()),
        Over::Broken(why) => Err(format!("This device cannot look for others. Use an invite. {why}")),
    }
}

#[derive(PartialEq, Debug, Default)]
pub struct Standing {
    /// What needs the person, in a word or two. None while all is well.
    pub needs: Option<&'static str>,
    /// Empty while all is well.
    pub line: String,
    pub step: Option<String>,
    pub command: Option<String>,
    pub add_on: Option<AddOn>,
}

impl Standing {
    /// Where the button of the row can update the program, the command to copy goes, and what is left to do is only
    /// to restart the open sessions.
    pub fn by_button(self, offer: &Offer) -> Self {
        if !matches!(offer, Offer::Update(_) | Offer::Check(_) | Offer::Waits(_)) || self.command.is_none() {
            return self;
        }
        Self { step: Some("Update it, then restart its open sessions.".into()), command: None, ..self }
    }
}

fn sessions_here(agent: Agent, sessions: &[Arc<Session>]) -> impl Iterator<Item = &Arc<Session>> {
    sessions.iter().filter(move |s| s.agent == Some(agent) && s.computer.is_none())
}

pub fn absent(agent: Agent, state: &AgentState, sessions: &[Arc<Session>]) -> bool {
    *state == AgentState::NotFound && sessions_here(agent, sessions).next().is_none()
}

/// A program on Windows keeps the PATH that it was opened with.
fn install(name: &str) -> String {
    let again = if cfg!(windows) { ", and open AgentMind again" } else { "" };
    format!("Install {name}{again}. It is ready when this command works in a terminal.")
}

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

/// They mostly share one limit.
pub fn same_login(logins: &[Login], ix: usize) -> bool {
    let email = &logins[ix].who.email;
    !email.is_empty() && logins[..ix].iter().any(|other| other.who.email.eq_ignore_ascii_case(email))
}

/// "0.146.1, 0.180.0 is out", or only the version while it is the newest or nobody knows.
pub fn version_text(installed: &str, newest: Option<&str>) -> String {
    match newest {
        Some(newest) if behind_newest(installed, newest) => format!("{installed}, {newest} is out"),
        _ => installed.into(),
    }
}

/// The update of one agent, as the window knows it. The same for the page Providers and the window for updates. See
/// `settle` for when it ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Doing {
    #[default]
    Nothing,
    Updating,
    /// It ran well: the version before and after, what npm named newest then, and what the command printed.
    Ran {
        from: String,
        to: String,
        newest: Option<String>,
        said: String,
    },
    /// `at` is the version that it failed with.
    Failed {
        failed: UpdateFailed,
        at: String,
    },
}

/// What the row of an agent offers for its update.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    Nothing,
    /// With the command that it runs, for the tooltip.
    Update(String),
    /// Its maker names no newest version, or it is not asked, so the command itself finds out.
    Check(String),
    /// Until so many of its sessions are done.
    Waits(usize),
    /// Only in a terminal.
    Command(String),
    /// Why AgentMind cannot, for the tooltip.
    Note(&'static str),
}

/// `newest` is None where nothing says it. Nothing waits for sessions where the new version goes beside the old one.
pub fn offer(installed: &str, newest: Option<&str>, how: Option<&HowToUpdate>, working: usize) -> Offer {
    let behind = newest.map(|newest| behind_newest(installed, newest));
    match (behind, how) {
        (Some(false), _) | (_, None) => Offer::Nothing,
        (_, Some(HowToUpdate::Runs(_))) if working > 0 => Offer::Waits(working),
        (Some(_), Some(how @ (HowToUpdate::Runs(_) | HowToUpdate::Beside(_)))) => {
            Offer::Update(how.step().map(|step| step.shown()).unwrap_or_default())
        }
        (None, Some(how @ (HowToUpdate::Runs(_) | HowToUpdate::Beside(_)))) => {
            Offer::Check(how.step().map(|step| step.shown()).unwrap_or_default())
        }
        (Some(_), Some(HowToUpdate::ByHand(command))) => Offer::Command(command.clone()),
        (Some(_), Some(HowToUpdate::Unknown(why))) => Offer::Note(why),
        (None, _) => Offer::Nothing,
    }
}

/// The newest version and how it is updated. npm is asked only while updates are on; how it is updated asks nobody,
/// so every agent has a button also without them.
pub fn asked_of_makers(
    npm: bool,
    newest: impl FnOnce() -> Option<String>,
    how: impl FnOnce() -> HowToUpdate,
) -> (Option<String>, HowToUpdate) {
    (if npm { newest() } else { None }, how())
}

/// The quiet line of a row when an older copy of the program than the one that runs lies in another folder.
pub fn older_note((version, folder): &(String, String)) -> String {
    format!("An older one, {version}, is still in {folder}. Your terminal may start that one.")
}

/// Whether the state of the last update still holds. One that ran ends when its version changed since, or npm names a
/// later version than then; a failure when the version changed. So nothing is offered again that the same command
/// would not change.
pub fn settle(doing: &Doing, installed: &str, newest: Option<&str>) -> Doing {
    let over = match doing {
        Doing::Ran { to, newest: then, .. } => {
            installed != to || newest.is_some_and(|newest| behind_newest(then.as_deref().unwrap_or(to), newest))
        }
        Doing::Failed { at, .. } => installed != at,
        Doing::Nothing | Doing::Updating => false,
    };
    if over { Doing::Nothing } else { doing.clone() }
}

/// When the page opens anew: only an update on its way or a failure stays.
pub fn opened(doing: &Doing) -> Doing {
    if matches!(doing, Doing::Ran { .. }) { Doing::Nothing } else { doing.clone() }
}

/// Its sessions here that keep its program running while the person waits, and those that AgentMind lets go first.
/// Windows cannot replace a program that runs at all.
pub fn in_the_way(agent: Agent, sessions: &[Arc<Session>]) -> (usize, Vec<String>) {
    let here = || sessions_here(agent, sessions).filter(|s| s.is_open());
    let resting = |s: &Session| s.ours && s.rests();
    let working = here().filter(|s| s.works() || cfg!(windows) && !resting(s)).count();
    (working, here().filter(|s| resting(s)).map(|s| s.id.clone()).collect())
}

/// "Updating", "Updated to 0.180.0", "Up to date", "After 2 sessions are done", why it failed, or nothing. The bool
/// says that it is a failure.
pub fn update_state(doing: &Doing, offer: &Offer) -> Option<(String, bool)> {
    Some(match (doing, offer) {
        (Doing::Updating, _) => ("Updating".into(), false),
        (Doing::Ran { from, to, .. }, _) if from != to => (format!("Updated to {to}"), false),
        // A stable channel, or a cask some days behind npm: that is right so.
        (Doing::Ran { to, newest: Some(newest), .. }, _) if behind_newest(to, newest) => {
            (format!("It ran, and {to} is what it gives this device."), false)
        }
        (Doing::Ran { .. }, _) => ("Up to date".into(), false),
        (Doing::Failed { failed, .. }, _) => (failed.why.clone(), true),
        (_, Offer::Waits(1)) => ("After 1 session is done".into(), false),
        (_, Offer::Waits(n)) => (format!("After {n} sessions are done"), false),
        _ => return None,
    })
}

/// What the command printed, for "Show what it said".
pub fn said(doing: &Doing) -> Option<&str> {
    match doing {
        Doing::Ran { said, .. } | Doing::Failed { failed: UpdateFailed { said, .. }, .. } => {
            Some(said.as_str()).filter(|said| !said.is_empty())
        }
        _ => None,
    }
}

/// The state of its row in the window for updates. None where a click there would do nothing, or it is done.
pub fn window_state(doing: &Doing, offer: &Offer) -> Option<crate::update::ProviderState> {
    use crate::update::ProviderState;
    Some(match (doing, offer) {
        (Doing::Updating, _) => ProviderState::Updating,
        (Doing::Failed { failed, .. }, _) => ProviderState::Failed(failed.why.clone()),
        (Doing::Nothing, Offer::Waits(_)) => ProviderState::Waits(update_state(doing, offer)?.0),
        (Doing::Nothing, Offer::Update(_)) => ProviderState::Out,
        _ => return None,
    })
}

const UNREACHED: &str = "Follow-ups do not reach its open sessions.";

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
        let line = if *state == AgentState::NotFound { "Go on with its sessions in Cline." } else { "" };
        return Standing { line: line.into(), ..Standing::default() };
    }
    let (version, follow_ups) = match state {
        // They also run in an editor or an app, without a command.
        AgentState::NotFound if agent == Agent::Copilot => ("", &FollowUps::Ready),
        AgentState::NotFound if matches!(agent, Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok) => {
            let line = format!("To write to its sessions, install the {program} command.");
            return Standing { line, ..Standing::default() };
        }
        AgentState::NotFound => {
            let command = Some(format!("{program} --version"));
            return Standing { needs: Some("Not found"), line: install(name), command, ..Standing::default() };
        }
        AgentState::Failed(why) => {
            return Standing { needs: Some("Not working"), line: why.clone(), ..Standing::default() };
        }
        AgentState::Found { version, follow_ups } => (version.as_str(), follow_ups),
    };
    match follow_ups {
        FollowUps::UpdateNeeded => step(
            "Update needed",
            &format!("Follow-ups need version {CLAUDE_NEEDED} or later."),
            "Run this in a terminal. Update it, then restart its open sessions.",
            Some("claude update"),
        ),
        FollowUps::ModMissing => {
            let step = step("Add-on missing", UNREACHED, "Adding it changes your Claude Code settings.", None);
            Standing { add_on: Some(AddOn::Add), ..step }
        }
        FollowUps::ModOff => {
            let step = step("Add-on off", UNREACHED, "Switching it on changes your Claude Code settings.", None);
            Standing { add_on: Some(AddOn::SwitchOn), ..step }
        }
        // The sessions tell sooner than the agent's program when one was restarted.
        FollowUps::Ready | FollowUps::RestartNeeded => {
            let line = match (all, can) {
                _ if all == can => String::new(),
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
                        "Type this in the others, or restart them.",
                        Some("/reload-plugins"),
                    )
                },
                _ => Standing { line, ..Standing::default() },
            }
        }
    }
}

/// None when the app is not installed: Claude Code keeps these paths, so they must last.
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

pub fn add_on_here() -> Option<(PathBuf, PathBuf)> {
    add_on(&std::env::current_exe().ok()?)
}

/// After an install in another place, or an update.
pub fn move_add_on(backend: &App) {
    if let Some((add_on, program)) = add_on_here() {
        backend.move_claude_mod(&add_on, &program);
    }
}

/// Takes up to a minute.
pub fn change_add_on(backend: &App, change: AddOn) -> Reply<()> {
    if change == AddOn::Remove {
        return backend.remove_claude_mod();
    }
    let place = add_on_here();
    backend.add_claude_mod(place.as_ref().map(|(add_on, program)| (add_on.as_path(), program.as_path())))
}

#[cfg(test)]
mod tests;
