//! What Settings says about the team and the agents, and what it accepts.

use crate::app::{AgentState, CLAUDE_NEEDED, Computer, FollowUps, INVITE_LIFE, Link, MAX_NAME};
use crate::graph::{Agent, Session, State};
use crate::import::{Import, Imported, Unread};
use crate::words::{self, ago, count};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// What the window's close button does, which `main.rs` decides.
pub const CLOSING: &str = if cfg!(target_os = "macos") {
    "AgentMind keeps working. Click it in the Dock to open the window again, or press ⌘Q to quit."
} else {
    "Closing the window quits AgentMind. Follow-ups wait, and this computer is offline for your team until you open it again."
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
        0 => Some("Write a name, so that your team can tell the computers apart.".into()),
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

/// How far the reading is, or what the last look that was asked for found. `asked` says that this page saw it begin.
pub fn look(import: &Import, asked: bool) -> Option<String> {
    match (import.progress, import.found) {
        (Some((checked, all)), _) if import.reading && all > 0 => Some(format!("{} of {}", words::number(checked), count(all, "file"))),
        _ if import.reading => Some("Reading…".into()),
        (_, Some(0)) if asked => Some("Everything was imported already".into()),
        (_, Some(new)) if asked => Some(count(new, "new session")),
        _ => None,
    }
}

/// "214 sessions · Imported 5 min ago".
pub fn imported(agent: &Imported, now: i64) -> String {
    let sessions = if agent.sessions == 0 { "No sessions yet".into() } else { count(agent.sessions, "session") };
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

/// The archived sessions that match, the latest archived first. `when` says by the id of each when it was archived.
pub fn archived(sessions: &[Arc<Session>], when: &BTreeMap<String, i64>, query: &str) -> Vec<(Arc<Session>, i64)> {
    let wanted = words::matches(query);
    let mut found: Vec<_> = sessions.iter().filter_map(|s| when.get(&s.id).filter(|_| wanted(s)).map(|at| (s.clone(), *at))).collect();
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

/// What a page says about one agent.
#[derive(PartialEq, Debug, Default)]
pub struct Standing {
    /// What needs the person, in a word or two. None while all is well.
    pub needs: Option<&'static str>,
    pub line: String,
    /// What to do about it, and the command for that.
    pub step: Option<String>,
    pub command: Option<String>,
}

fn sessions_here(agent: Agent, sessions: &[Arc<Session>]) -> impl Iterator<Item = &Arc<Session>> {
    sessions.iter().filter(move |s| s.agent == Some(agent) && s.computer.is_none())
}

/// Neither installed nor ever used on this computer.
pub fn absent(agent: Agent, state: &AgentState, sessions: &[Arc<Session>]) -> bool {
    *state == AgentState::NotFound && sessions_here(agent, sessions).next().is_none()
}

/// Whether an agent is on this computer and follow-ups reach it. `install` is the command that installs the mod, when
/// there is one.
pub fn standing(agent: Agent, state: &AgentState, sessions: &[Arc<Session>], install: Option<&str>) -> Standing {
    let (name, program) = (words::agent(Some(agent)).unwrap_or_default(), agent.name());
    let open = || sessions_here(agent, sessions).filter(|s| !matches!(s.state, State::Finished | State::Elsewhere));
    let (all, can) = (open().count(), open().filter(|s| s.blocked.is_none()).count());
    let step = |needs, line: &str, step: &str, command: Option<&str>| Standing { needs: Some(needs), line: line.into(), step: Some(step.into()), command: command.map(Into::into) };
    let (version, follow_ups) = match state {
        // They also run in an editor or an app, without a command.
        AgentState::NotFound if matches!(agent, Agent::Copilot | Agent::Antigravity) => ("", &FollowUps::Ready),
        AgentState::NotFound => {
            let line = format!("The {program} command was not found on this computer.");
            return step("Not found", &line, &format!("Install {name}. It is ready when this command works in a terminal."), Some(&format!("{program} --version")))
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
            let how = match install {
                Some(_) => "Run this command in a terminal to install it. It changes your Claude Code settings.",
                None => "To install it, follow crates/messaging/claude-mod/README.md in the source code of AgentMind. That changes your Claude Code settings.",
            };
            step("Mod missing", "Follow-ups do not reach it, because the AgentMind mod is not installed in it.", how, install)
        }
        FollowUps::ModOff => {
            let how = "Run this command in a terminal to switch it on. It changes your Claude Code settings.";
            step("Mod off", "Follow-ups do not reach it, because the AgentMind mod is switched off in it.", how, Some("claude plugin enable agentmind@agentmind"))
        }
        // The sessions tell sooner than the agent's program when one was restarted.
        FollowUps::Ready | FollowUps::RestartNeeded => {
            let line = match (all, can) {
                (0, _) => "Follow-ups reach it. No session is open.".into(),
                (1, 1) => "Follow-ups reach its open session.".into(),
                (1, _) => "Follow-ups do not reach its open session.".into(),
                _ if all == can => format!("Follow-ups reach all {all} open sessions."),
                (_, 0) => format!("Follow-ups do not reach its {all} open sessions."),
                _ => format!("Follow-ups reach {can} of {all} open sessions."),
            };
            match agent {
                Agent::Antigravity => Standing { line: "Its sessions are shown here. They take no follow-ups yet.".into(), ..Standing::default() },
                Agent::Copilot if all == can => Standing { line: format!("{line} In a terminal, its sessions take none."), ..Standing::default() },
                _ if all == can => Standing { line, ..Standing::default() },
                Agent::Claude => step("Restart needed", &line, "Type this in each session that was open before the mod was on, or restart the session.", Some("/reload-plugins")),
                // Nothing the person must do: such a session cannot take any.
                Agent::Codex => Standing { line: format!("{line} Only sessions started in a terminal take them."), ..Standing::default() },
                Agent::Copilot => Standing { line: format!("{line} Only sessions in VS Code take them."), ..Standing::default() },
                Agent::OpenCode => Standing { line, ..Standing::default() },
            }
        }
    }
}

/// The command that installs the mod which came with the running app. None when the app is not installed: Claude Code
/// keeps these paths, so they must last.
pub fn install_command(app: &Path) -> Option<String> {
    let folder = app.parent()?;
    let (installed, claude_mod) = if cfg!(target_os = "macos") {
        (app.starts_with("/Applications"), folder.parent()?.join("Resources/claude-mod"))
    } else if cfg!(windows) {
        (true, folder.join("claude-mod"))
    } else {
        (true, folder.parent()?.join("share/agentmind/claude-mod"))
    };
    let program = folder.join(format!("agentmind{}", std::env::consts::EXE_SUFFIX));
    (installed && claude_mod.is_dir() && program.is_file()).then(|| {
        format!(r#"claude plugin install agentmind --marketplace "{}" --config "program={}""#, claude_mod.display(), program.display())
    })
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
        };
        let now = 1_772_323_500; // 2026-03-01T00:05:00Z
        let all = [
            one("a", "Laptop", "2026-03-01T00:04:30.000Z"),
            one("b", "Office PC", ""),
            one("c", "Studio Mac", "2026-02-28T21:05:00.000Z"),
            one("d", "Studio Mac", ""),
        ];
        assert_eq!(
            [(0, Link::Online), (1, Link::Connecting), (1, Link::FirstSync(0)), (1, Link::FirstSync(40)), (2, Link::Offline), (3, Link::Removed)]
                .map(|(ix, link)| status(&all[ix], &link, now))
                .each_ref()
                .map(|(word, note)| (*word, note.as_str())),
            [
                ("Online", "Synced just now"),
                ("Connecting", "Never synced"),
                ("Online", "Getting its sessions"),
                ("Online", "Getting its sessions, 40%"),
                ("Offline", "Synced 3 h ago"),
                ("Removed", "Studio Mac no longer knows this computer. Ask for a new invite."),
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
            latest: Default::default(),
            agents_working: 0,
            queued: 0,
            failed: false,
            followup: None,
        })
    }

    #[test]
    fn the_latest_archived_session_is_first() {
        let sessions = ["a", "b", "c", "d"].map(|id| session(id, false));
        let when = BTreeMap::from([("a".into(), 5), ("b".into(), 9), ("d".into(), 5), ("gone".into(), 7)]);
        let ids = |query| archived(&sessions, &when, query).iter().map(|(s, at)| format!("{} {at}", s.id)).collect::<Vec<_>>();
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

        let agent = |sessions, at| imported(&Imported { agent: Agent::Codex, here: true, sessions, at }, 7300);
        assert_eq!([agent(0, None), agent(1, None), agent(1204, Some(100))], ["No sessions yet", "1 session", "1,204 sessions · Imported 2 h ago"]);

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
            let all = standing(Agent::Claude, &state, sessions, None);
            (all.needs.unwrap_or_default(), all.line, all.command.unwrap_or_default())
        };
        let (free, stuck) = (session("a", false), session("a", true));
        assert!(absent(Agent::OpenCode, &AgentState::NotFound, std::slice::from_ref(&free)), "only another agent was used here");
        assert!(!absent(Agent::Claude, &AgentState::NotFound, std::slice::from_ref(&free)) && !absent(Agent::Codex, &found(FollowUps::Ready), &[]));
        let line = |agent| standing(agent, &AgentState::NotFound, &[], None).line;
        assert_eq!(line(Agent::Antigravity), "Its sessions are shown here. They take no follow-ups yet.");
        assert_eq!(line(Agent::Copilot), "Follow-ups reach it. No session is open. In a terminal, its sessions take none.");
        assert_eq!(says(found(FollowUps::Ready), &[]), ("", "Follow-ups reach it. No session is open.".into(), "".into()));
        assert_eq!(says(found(FollowUps::Ready), &[free.clone(), free.clone()]), ("", "Follow-ups reach all 2 open sessions.".into(), "".into()));
        assert_eq!(says(found(FollowUps::Ready), &[free, stuck]), ("Restart needed", "Follow-ups reach 1 of 2 open sessions.".into(), "/reload-plugins".into()));
        assert_eq!(says(found(FollowUps::ModOff), &[]).2, "claude plugin enable agentmind@agentmind");
        assert_eq!(says(found(FollowUps::ModMissing), &[]).2, "", "without an installed app there is no command to show");
        let old = "Follow-ups do not reach it, because version 2.1.0 is too old. They need version 2.1.333 or later.";
        assert_eq!(says(found(FollowUps::UpdateNeeded), &[]), ("Update needed", old.into(), "claude update".into()));
        let missing = says(AgentState::NotFound, &[]);
        assert_eq!((missing.0, missing.2.as_str()), ("Not found", "claude --version"));
        assert_eq!(says(AgentState::Failed("made up".into()), &[]), ("Not working", "made up".into(), "".into()));
    }
}
