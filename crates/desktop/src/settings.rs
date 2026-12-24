//! What Settings says about the team and the agents, and what it accepts.

use crate::app::{Computer, INVITE_LIFE, MAX_NAME, OFFLINE};
use crate::graph::{Agent, Session, State};
use crate::words::{ago, count};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// What the window's close button does, which `main.rs` decides.
pub const CLOSING: &str = if cfg!(target_os = "macos") {
    "AgentMind keeps working without its window. Click it in the Dock to open the window again. ⌘Q quits it."
} else {
    "Closing the window quits AgentMind. Follow-ups wait, and this computer is offline for your team until you open it again."
};

/// Why this cannot be the name of a computer.
pub fn name_problem(name: &str) -> Option<String> {
    match name.trim().chars().count() {
        0 => Some("Write a name, so that your team can tell the computers apart.".into()),
        n if n > MAX_NAME => Some(format!("A name can have {MAX_NAME} characters. This one has {n}.")),
        _ => None,
    }
}

/// Whether a teammate's computer can be reached, and how old its sessions here are.
pub fn status(computer: &Computer, all: &[Computer], now: i64) -> String {
    let synced = match seconds(&computer.synced_at).map(|at| ago(at, now)) {
        None => "never synced".into(),
        Some(ago) if ago == "Now" => "synced just now".into(),
        Some(ago) => format!("synced {ago} ago"),
    };
    let mut status = match &computer.problem {
        _ if computer.online => format!("Online · {synced}"),
        None => format!("Connecting · {synced}"),
        Some(why) if why.ends_with(OFFLINE) => format!("Offline · {synced}"),
        Some(why) => why.clone(),
    };
    // A person's computers often share a name, because it starts as the name of their account.
    if all.iter().filter(|c| c.name == computer.name).count() > 1 {
        status += &format!(" · ID {}", computer.id.get(..8).unwrap_or(&computer.id));
    }
    status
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

/// How many of an agent's open sessions on this computer take follow-ups.
pub fn sessions(sessions: &[Arc<Session>], agent: Agent) -> String {
    let open = || sessions.iter().filter(|s| s.agent == Some(agent) && s.computer.is_none() && !matches!(s.state, State::Finished | State::Elsewhere));
    match (open().count(), open().filter(|s| s.blocked.is_none()).count()) {
        (0, _) => "No session is open.".into(),
        (1, 1) => "1 session is open and can receive follow-ups.".into(),
        (1, _) => "1 session is open and cannot receive follow-ups.".into(),
        (n, can) if can == n => format!("{n} sessions are open and can receive follow-ups."),
        (n, 0) => format!("{n} sessions are open. None can receive follow-ups."),
        (n, can) => format!("{n} sessions are open. {can} can receive follow-ups."),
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
        let one = |id: &str, name: &str, synced_at: &str, online, problem: Option<&str>| Computer {
            id: id.into(),
            name: name.into(),
            synced_at: synced_at.into(),
            online,
            problem: problem.map(String::from),
        };
        let now = 1_772_323_500; // 2026-03-01T00:05:00Z
        let offline = format!("Studio Mac {OFFLINE}");
        let all = [
            one("a", "Laptop", "2026-03-01T00:04:30.000Z", true, None),
            one("b", "Office PC", "", false, None),
            one("cccccccc-c", "Studio Mac", "2026-02-28T21:05:00.000Z", false, Some(&offline)),
            one("dddddddd-d", "Studio Mac", "", false, Some("Studio Mac no longer knows this computer. Ask for a new invite.")),
        ];
        assert_eq!(
            [0, 1, 2, 3].map(|ix| status(&all[ix], &all, now)),
            [
                "Online · synced just now",
                "Connecting · never synced",
                "Offline · synced 3 h ago · ID cccccccc",
                "Studio Mac no longer knows this computer. Ask for a new invite. · ID dddddddd",
            ]
        );
        assert_eq!([seconds("1970-01-01T00:00:01.000Z"), seconds("2024-02-29T12:00:00.000Z"), seconds("soon")], [Some(1), Some(1_709_208_000), None]);
    }

    #[test]
    fn an_invite_counts_down_and_keeps_its_secret() {
        let left = |secs| time_left(Duration::from_secs(secs));
        assert_eq!([left(0), left(1), left(541)].map(Option::unwrap), ["10 minutes left", "10 minutes left", "Less than a minute left"]);
        assert_eq!((left(540).unwrap().as_str(), left(600), left(900)), ("1 minute left", None, None));
        assert_eq!(beginning(&format!("agentmind-{}", "x".repeat(300))).chars().count(), 25);
        assert_eq!(beginning("short"), "…");
    }
}
