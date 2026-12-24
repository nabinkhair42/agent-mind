//! The words the window uses for sessions and times. They follow GLOSSARY.md.

use crate::board::Column;
use crate::graph::{Agent, Session, State};

/// None when nobody told this computer which agent it was.
pub fn agent(agent: Option<Agent>) -> Option<&'static str> {
    agent.map(|agent| match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "GitHub Copilot",
        Agent::Antigravity => "Antigravity",
    })
}

/// The name beside what it says in the conversation.
pub fn speaker(agent: Option<Agent>) -> &'static str {
    agent.map_or("Agent", |agent| match agent {
        Agent::Claude => "Claude",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "Copilot",
        Agent::Antigravity => "Antigravity",
    })
}

/// None for this computer, which needs no mention.
pub fn computer(session: &Session) -> Option<&str> {
    session.computer.as_deref()
}

/// Who worked on it and where, as far as that is known and worth saying.
pub fn facts(session: &Session) -> String {
    [agent(session.agent), computer(session)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The project without the host that every project shares.
pub fn project(name: &str) -> &str {
    let name = name.strip_prefix("local/").unwrap_or(name);
    match name.split_once('/') {
        Some((host, rest)) if host.contains('.') && !rest.is_empty() => rest,
        _ => name,
    }
}

/// What will happen to a follow-up, or why it cannot be sent.
pub fn sending(session: &Session) -> Result<Option<String>, String> {
    let name = agent(session.agent).unwrap_or("The agent");
    match (session.state, &session.blocked) {
        (State::Elsewhere, _) => Err(format!("{} cannot be reached now. Open AgentMind there to send a follow-up.", computer(session).unwrap_or("The computer of this session"))),
        (State::Finished, _) => Err("This session is finished. Open it again to send a follow-up.".into()),
        (_, Some(why)) => Err(why.clone()),
        _ if session.needs_you.is_some() => {
            Ok(Some(format!("{name} is waiting for you. Answer it in the session; your follow-up is delivered after that.")))
        }
        (State::Working, _) => Ok(Some(format!("{name} is working. Your follow-up will be delivered when it finishes."))),
        (State::Ready, _) => Ok(None),
        (State::Open, _) => Ok(Some(format!("{name} does not say whether it is working. If it is, your follow-up waits until it finishes."))),
    }
}

/// Why the session needs you, when it does.
pub fn needs(session: &Session) -> Option<&str> {
    match &session.needs_you {
        Some(what) if !what.trim().is_empty() => Some(what),
        Some(_) => Some("It needs you before it can continue."),
        None => session.failed.then_some("Your last follow-up was not delivered."),
    }
}

/// What it waits for, in a few words. Agents report one of a few sentences; one nobody expected is shown as it is.
pub fn asks(session: &Session) -> Option<&str> {
    let Some(what) = &session.needs_you else { return session.failed.then_some("Follow-up not delivered") };
    Some(match what.as_str() {
        "It needs your permission to continue." => "Needs your permission",
        "It asked you a question." => "Asks a question",
        "It needs your permission to leave the sandbox." => "Wants to leave the sandbox",
        "One of its helper agents needs your answer." => "A helper agent asks you",
        "It proposed a goal for you to approve." => "Proposes a goal",
        "A dialog is open and waits for your answer." => "Waits for your answer",
        "" | "It needs you before it can continue." => "Waits for you",
        other => other,
    })
}

/// "Claude Code asks a question", above the follow-up box.
pub fn asks_line(session: &Session) -> Option<String> {
    let asks = asks(session).filter(|_| session.needs_you.is_some())?;
    let (verb, rest) = asks.split_once(' ').unwrap_or((asks, ""));
    // Whatever does not begin with one of these words is a sentence of its own.
    let joined = ["Needs", "Asks", "Wants", "Proposes", "Waits"].contains(&verb);
    let name = agent(session.agent).unwrap_or("The agent");
    Some(if joined { format!("{name} {} {rest}", verb.to_lowercase()) } else { asks.into() })
}

/// The file with the folder it is in.
pub fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// "1 file", "3 files".
pub fn count(n: usize, thing: &str) -> String {
    format!("{n} {thing}{}", if n == 1 { "" } else { "s" })
}

pub fn state(session: &Session) -> &'static str {
    Column::of(session).name()
}

pub fn ago(at: i64, now: i64) -> String {
    match (now - at).max(0) / 60 {
        _ if at == 0 => String::new(),
        0 => "Now".into(),
        m @ 1..60 => format!("{m} min"),
        m @ 60..1440 => format!("{} h", m / 60),
        m if m < 1440 * 60 => format!("{} d", m / 1440),
        m => format!("{} mo", m / 43_200),
    }
}

/// What the agent did before a message: "Worked for 4 min", or "2 files, 1 commit" when nobody knows how long it took.
/// None when that is nothing worth a line.
// shortcut: this is the time between two messages, so waiting for a permission counts, subtract it once agents report it.
pub fn worked(seconds: Option<i64>, files: usize, commits: usize) -> Option<String> {
    let changed = files + commits > 0;
    match seconds {
        Some(s @ 1..60) if changed => Some(format!("Worked for {s} s")),
        Some(s @ 60..3600) => Some(format!("Worked for {} min", s / 60)),
        Some(s @ 3600..) if s % 3600 < 60 => Some(format!("Worked for {} h", s / 3600)),
        Some(s @ 3600..) => Some(format!("Worked for {} h {} min", s / 3600, s % 3600 / 60)),
        _ => changed.then(|| [(files, "file"), (commits, "commit")].iter().filter(|(n, _)| *n > 0).map(|(n, thing)| count(*n, thing)).collect::<Vec<_>>().join(", ")),
    }
}

/// `2026-01-31 14:05` as `14:05` today and `31 Jan, 14:05` on other days.
pub fn clock(at: &str, today: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let Some((day, time)) = at.split_once(' ') else { return String::new() };
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        _ if day == today => time.into(),
        (Some(_), Some(month @ 1..=12), Some(date)) => format!("{date} {}, {time}", MONTHS[month - 1]),
        _ => at.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_projects_read_naturally() {
        let now = 1_000_000_000;
        assert_eq!(["Now", "59 min", "23 h", "3 d", "2 mo"], [59, 3599, 86_399, 260_000, 5_300_000].map(|s| ago(now - s, now)));
        assert_eq!(clock("2026-01-31 14:05", "2026-01-31"), "14:05");
        assert_eq!(clock("2026-01-31 14:05", "2026-02-01"), "31 Jan, 14:05");
        let worked = |seconds, files, commits| worked(seconds, files, commits).unwrap_or_default();
        assert_eq!([worked(Some(40), 0, 0), worked(None, 0, 0)], ["", ""]);
        assert_eq!([worked(Some(40), 1, 0), worked(Some(250), 0, 0)], ["Worked for 40 s", "Worked for 4 min"]);
        assert_eq!([worked(Some(7230), 0, 0), worked(Some(3700), 0, 0)], ["Worked for 2 h", "Worked for 1 h 1 min"]);
        assert_eq!([worked(None, 2, 1), worked(Some(0), 1, 0)], ["2 files, 1 commit", "1 file"]);
        assert_eq!(["shop", "me/shop", "me/shop"], ["local/shop", "github.com/me/shop", "me/shop"].map(project));
    }
}
