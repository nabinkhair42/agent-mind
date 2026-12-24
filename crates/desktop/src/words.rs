//! The words the window uses for sessions and times. They follow GLOSSARY.md.

use crate::board::Column;
use crate::graph::{Agent, SubAgentState, Session, State, SubAgent};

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

/// Whether every word of a query is in the title or the project of a session.
pub fn matches(query: &str) -> impl Fn(&Session) -> bool + use<> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    move |s| {
        let text = format!("{} {}", s.title, s.project).to_lowercase();
        words.iter().all(|w| text.contains(w))
    }
}

/// What will happen to a follow-up, or why it cannot be sent.
pub fn sending(session: &Session) -> Result<Option<String>, String> {
    match (session.state, &session.blocked) {
        (State::Elsewhere, _) => Err(format!("{} cannot be reached now. Open AgentMind there to send a follow-up.", computer(session).unwrap_or("The computer of this session"))),
        (State::Finished, _) => Err("This session is finished. Open it again to send a follow-up.".into()),
        (_, Some(why)) => Err(why.clone()),
        _ if session.needs_you.is_some() => Ok(Some(format!("{}. Answer it in the session.", asks(session).unwrap_or_default()))),
        (State::Working, _) => Ok(Some("Working. It gets your follow-up when it finishes.".into())),
        (State::Ready, _) => Ok(None),
        (State::Open, _) => Ok(Some("It gets your follow-up as soon as it is free.".into())),
    }
}

/// The state of a session in the composer, in a few words. `sending` says the rest.
pub fn brief(session: &Session) -> String {
    match (session.state, &session.blocked) {
        (State::Elsewhere, _) => "Cannot be reached".into(),
        (State::Finished, _) => "Finished".into(),
        (_, Some(_)) => "Cannot receive follow-ups".into(),
        _ if session.needs_you.is_some() => format!("{}. Answer in the session", asks(session).unwrap_or_default()),
        (State::Working, _) => "Working".into(),
        (State::Ready | State::Open, _) => "Ready".into(),
    }
}

/// Follow-ups that failed are why the board says that this session needs you, unless something else keeps it from going on.
pub fn undelivered(session: &Session, count: usize) -> Option<String> {
    let first = matches!(session.state, State::Working | State::Ready | State::Open) && session.blocked.is_none() && session.needs_you.is_none();
    (first && count > 0).then(|| format!("{count} follow-up{} not delivered", if count == 1 { "" } else { "s" }))
}

/// Why a follow-up was not delivered, as sentences. An agent's own words often begin with its command and end without a stop.
pub fn refusal(why: &str) -> String {
    let mut rest = why.trim().chars();
    let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
    let stop = if why.trim_end().ends_with(['.', '!', '?']) || first.is_empty() { "" } else { "." };
    format!("Not delivered. {first}{}{stop}", rest.as_str()).trim_end().into()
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

/// The file with the folder it is in.
pub fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// "1,204".
pub fn number(n: usize) -> String {
    let digits = n.to_string();
    digits.char_indices().flat_map(|(ix, c)| [(ix > 0 && (digits.len() - ix).is_multiple_of(3)).then_some(','), Some(c)]).flatten().collect()
}

/// "1 file", "1,204 files".
pub fn count(n: usize, thing: &str) -> String {
    format!("{} {thing}{}", number(n), if n == 1 { "" } else { "s" })
}

/// "2 agents working". None when none does.
pub fn agents_working(session: &Session) -> Option<String> {
    (session.agents_working > 0).then(|| format!("{} working", count(session.agents_working, "agent")))
}

/// How a sub-agent is doing.
pub fn agent_state(state: SubAgentState) -> &'static str {
    match state {
        SubAgentState::Working => "Working",
        SubAgentState::Finished => "Finished",
        SubAgentState::Unknown => "Unfinished",
    }
}

/// What a sub-agent did: "Explore · 3 files · 1 commit". `short` leaves out all but the files.
pub fn agent_facts(agent: &SubAgent, short: bool) -> String {
    let some = |n: usize, thing| (n > 0).then(|| count(n, thing));
    let role = Some(agent.role.clone()).filter(|role| !role.is_empty() && !short);
    [role, some(agent.files, "file"), some(agent.commits, "commit").filter(|_| !short)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// For how long it has worked, or when it was last heard.
pub fn agent_time(agent: &SubAgent, today: &str, now: i64) -> String {
    if agent.state == SubAgentState::Working { ago(agent.started, now) } else { clock(&agent.last_on, today) }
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
    fn a_refusal_reads_as_sentences() {
        assert_eq!(refusal("codex refused: it was closed"), "Not delivered. Codex refused: it was closed.");
        assert_eq!([refusal("Try later."), refusal("")], ["Not delivered. Try later.", "Not delivered."]);
    }

    #[test]
    fn times_and_projects_read_naturally() {
        let now = 1_000_000_000;
        assert_eq!(["Now", "59 min", "23 h", "3 d", "2 mo"], [59, 3599, 86_399, 260_000, 5_300_000].map(|s| ago(now - s, now)));
        assert_eq!(clock("2026-01-31 14:05", "2026-01-31"), "14:05");
        assert_eq!(clock("2026-01-31 14:05", "2026-02-01"), "31 Jan, 14:05");
        assert_eq!([0, 999, 1_204, 25_638, 1_000_000].map(number), ["0", "999", "1,204", "25,638", "1,000,000"]);
        assert_eq!([count(1, "file"), count(1_204, "file")], ["1 file", "1,204 files"]);
        let worked = |seconds, files, commits| worked(seconds, files, commits).unwrap_or_default();
        assert_eq!([worked(Some(40), 0, 0), worked(None, 0, 0)], ["", ""]);
        assert_eq!([worked(Some(40), 1, 0), worked(Some(250), 0, 0)], ["Worked for 40 s", "Worked for 4 min"]);
        assert_eq!([worked(Some(7230), 0, 0), worked(Some(3700), 0, 0)], ["Worked for 2 h", "Worked for 1 h 1 min"]);
        assert_eq!([worked(None, 2, 1), worked(Some(0), 1, 0)], ["2 files, 1 commit", "1 file"]);
        assert_eq!(["shop", "me/shop", "me/shop"], ["local/shop", "github.com/me/shop", "me/shop"].map(project));
    }
}
