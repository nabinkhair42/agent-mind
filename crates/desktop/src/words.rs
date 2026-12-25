//! The words the window uses for sessions and times. They follow GLOSSARY.md.

use crate::app::{Followup, Way};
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
        Agent::Kiro => "Kiro",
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
        Agent::Kiro => "Kiro",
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

/// Why no session of Kiro takes a follow-up, open or not.
pub const KIRO_ONLY_READ: &str = "Kiro lets only one program use a session, so its sessions take no follow-ups yet.";

/// What will happen to a follow-up, or why it cannot be sent.
pub fn sending(session: &Session) -> Result<Option<String>, String> {
    match (session.state, &session.blocked) {
        _ if session.agent == Some(Agent::Kiro) => Err(KIRO_ONLY_READ.into()),
        (State::Finished, _) => Err("This session is finished. Open it again to send a follow-up.".into()),
        (_, Some(why)) => Err(why.clone()),
        (State::Elsewhere, _) => Ok(Some(format!("{} is offline. It gets your follow-up when it is back within 7 days.", computer(session).unwrap_or("Its computer")))),
        _ if session.needs_you.is_some() => Ok(Some(format!("{}. Answer it in the session.", asks(session).unwrap_or_default()))),
        (State::Working, _) => Ok(Some("Working. It gets your follow-up when it finishes.".into())),
        (State::Ready, _) => Ok(None),
        (State::Open, _) => Ok(Some("It gets your follow-up as soon as it is free.".into())),
        (State::Looking, _) => Ok(Some("Looking for this session. Your follow-up waits for it.".into())),
        (State::Unknown, _) => Ok(Some("Its agent did not answer. Your follow-up waits until it does.".into())),
    }
}

/// The state of a session in the composer, in a few words. `sending` says the rest.
pub fn brief(session: &Session) -> String {
    match (session.state, &session.blocked) {
        (State::Finished, _) => "Finished".into(),
        (_, Some(_)) => "Cannot receive follow-ups".into(),
        (State::Elsewhere, _) => "Offline".into(),
        _ if session.needs_you.is_some() => format!("{}. Answer in the session", asks(session).unwrap_or_default()),
        (State::Working, _) => "Working".into(),
        (State::Ready | State::Open, _) => "Ready".into(),
        (State::Looking, _) => "Looking".into(),
        (State::Unknown, _) => "Unknown".into(),
    }
}

/// Follow-ups that failed are why the board says that this session needs you, unless something else keeps it from going on.
pub fn undelivered(session: &Session, queue: &[Followup]) -> Option<String> {
    let (count, unsure) = queue.iter().filter_map(|f| f.failed.as_deref()).fold((0, false), |(n, any), why| (n + 1, any || unsure(why)));
    let first = session.state != State::Finished && (session.blocked.is_none() || session.state == State::Elsewhere) && session.needs_you.is_none();
    (first && count > 0).then(|| format!("{} {}", self::count(count, "follow-up"), if unsure { "may not have arrived" } else { "not delivered" }))
}

/// What happens to a follow-up that waits for a session in this state.
pub fn waits(followup: &Followup, state: State, today: &str) -> String {
    let online = state != State::Elsewhere;
    match &followup.to {
        None if followup.sending => "Being sent".into(),
        None if state == State::Finished => "Waits until the session is open again".into(),
        None => "Waits until the session is free".into(),
        Some((name, Way::Here)) if online => format!("Goes to {name} in a moment"),
        Some((name, Way::Here)) => match &followup.until {
            Some(at) => format!("Waits for {name} to come online, until {}", clock(at, today)),
            None => format!("Waits for {name} to come online"),
        },
        Some((name, Way::Leaving)) if online => format!("On its way to {name}"),
        Some((name, Way::Leaving)) => format!("May have reached {name}. That is known when it is online again"),
        Some((name, Way::There)) if state == State::Finished => format!("{name} has it, but the session is closed. Its agent gets it when the session is open again"),
        Some((name, Way::There)) => format!("{name} has it. Its agent gets it when the session is open and free"),
    }
}

/// Follow-ups that wait for more than a free session, for the line in the composer: in a few words beside the name of the
/// computer, and all of it.
pub fn held_back(session: &Session, queue: &[Followup], today: &str) -> Option<(String, String)> {
    let waiting = queue.iter().filter(|f| f.failed.is_none()).count();
    if session.state == State::Finished && waiting > 0 {
        let brief = format!("{} until the session is open again", if waiting == 1 { "1 follow-up waits".into() } else { format!("{waiting} follow-ups wait") });
        let what = computer(session).map_or("Open it, or remove what stands above.".into(), |name| format!("Open it on {name}, or remove there what is no longer needed."));
        return Some((brief.clone(), format!("{brief}. {what}")));
    }
    let mut here = queue.iter().filter(|f| f.failed.is_none() && matches!(f.to, Some((_, Way::Here))));
    let first = here.next().filter(|_| session.state == State::Elsewhere)?;
    let (name, count) = (&first.to.as_ref()?.0, 1 + here.count());
    let (begin, which) = if count == 1 { ("Waits".into(), "") } else { (format!("{count} wait"), "the first ") };
    let until = first.until.as_ref().map_or(String::new(), |at| format!(", {which}until {}", clock(at, today)));
    let brief = format!("{begin} for it to come online{until}");
    let whole = format!("{begin} for {name} to come online{until}. AgentMind sends by itself when it is open there. What waited for 7 days fails, and can be sent again.");
    Some((brief, whole))
}

/// Why a waiting follow-up cannot be edited, and whether it can still be removed.
pub fn fixed(followup: &Followup) -> Option<(String, bool)> {
    match (&followup.to, &followup.from) {
        _ if followup.editable || followup.failed.is_some() => None,
        (Some((name, Way::Leaving)), _) => Some((format!("It may have reached {name} already, so it is too late to edit or remove it."), false)),
        (Some((name, Way::There)), _) => Some((format!("{name} has it, so it can only be removed there."), false)),
        // For a moment, and then it is gone.
        _ if followup.sending => None,
        // Without a reason a missing pencil looks like a fault.
        (_, Some(name)) => Some((format!("{name} wrote it, so you can remove it but not edit it."), true)),
        _ => Some(("It holds a hidden secret, which editing would lose. You can remove it.".into(), true)),
    }
}

/// Whether a failed follow-up may be with its agent all the same. Every reason that leaves it open says so in these words.
pub fn unsure(why: &str) -> bool {
    agentmind_engine::app::unsure(why)
}

/// Why a follow-up was not delivered, as sentences. An agent's own words often begin with its command and end without a stop.
pub fn refusal(why: &str) -> String {
    let mut rest = why.trim().chars();
    let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
    let stop = if why.trim_end().ends_with(['.', '!', '?']) || first.is_empty() { "" } else { "." };
    let begin = if unsure(why) { "" } else { "Not delivered. " };
    format!("{begin}{first}{}{stop}", rest.as_str()).trim_end().into()
}

/// Why the session needs you, when it does.
pub fn needs(session: &Session) -> Option<&str> {
    match &session.needs_you {
        Some(what) if !what.trim().is_empty() => Some(what),
        Some(_) => Some("It needs you before it can continue."),
        None => session.failed.as_deref().map(|why| if unsure(why) { "Your last follow-up may not have arrived." } else { "Your last follow-up was not delivered." }),
    }
}

/// What it waits for, in a few words. Agents report one of a few sentences; one nobody expected is shown as it is.
pub fn asks(session: &Session) -> Option<&str> {
    let Some(what) = &session.needs_you else {
        return session.failed.as_deref().map(|why| if unsure(why) { "Follow-up may not have arrived" } else { "Follow-up not delivered" });
    };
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

/// What a session is about, in the card beside its row: what it asks, or else its last message, and whether it asks.
/// None when there is neither, so that the card has no empty line.
pub fn gist(session: &Session) -> Option<(&str, bool)> {
    let line = session.latest.line.trim();
    asks(session).map(|asks| (asks, true)).or((!line.is_empty()).then_some((line, false)))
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
    match Column::of(session) {
        // Nobody knows whether it is still open there.
        Column::Finished if session.state == State::Elsewhere && session.blocked.is_none() => "Offline",
        Column::Finished if session.state == State::Looking => "Looking",
        Column::Ready | Column::Finished if session.state == State::Unknown => "Unknown",
        column => column.name(),
    }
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
        // It would contradict the reason.
        assert_eq!(refusal("It waited there for 6 days, and can still arrive."), "It waited there for 6 days, and can still arrive.");
    }

    #[test]
    fn a_follow_up_for_another_computer_says_where_it_is_and_what_can_be_done() {
        let away = |way| Followup {
            id: 1,
            text: "hi".into(),
            from: None,
            failed: None,
            sending: way == Way::Leaving,
            given: None,
            unsure: false,
            hidden: false,
            editable: way == Way::Here,
            to: Some(("Ben".into(), way)),
            at: None,
            until: (way == Way::Here).then(|| "2026-01-31 14:05".into()),
        };
        let says = |way, state| waits(&away(way), state, "2026-01-30");
        let (off, on) = (State::Elsewhere, State::Ready);
        assert_eq!(says(Way::Here, off), "Waits for Ben to come online, until 31 Jan, 14:05");
        assert_eq!([says(Way::Here, on), says(Way::Leaving, on)], ["Goes to Ben in a moment", "On its way to Ben"]);
        assert!(says(Way::Leaving, off).starts_with("May have reached Ben") && says(Way::There, off).starts_with("Ben has it. "));
        assert!(says(Way::There, State::Finished).starts_with("Ben has it, but the session is closed."));
        // The engine refuses to remove the last two.
        assert_eq!([Way::Here, Way::Leaving, Way::There].map(|way| fixed(&away(way)).map(|(_, remove)| remove)), [None, Some(false), Some(false)]);
        let secret = Followup { editable: false, ..away(Way::Here) };
        assert!(fixed(&secret).is_some_and(|(why, remove)| why.contains("secret") && remove));

        let session = |state| Session { state, ..crate::kept::tests::session("a", 0, State::Ready) };
        let line = |state, queue: &[Followup]| held_back(&session(state), queue, "2026-01-31");
        let (one, whole) = line(State::Elsewhere, &[away(Way::There), away(Way::Here)]).unwrap();
        assert_eq!(one, "Waits for it to come online, until 14:05");
        assert!(whole.starts_with("Waits for Ben to come online, until 14:05. "));
        assert_eq!(line(State::Elsewhere, &[away(Way::Here), away(Way::Here)]).unwrap().0, "2 wait for it to come online, the first until 14:05");
        assert_eq!([line(State::Ready, &[away(Way::Here)]), line(State::Elsewhere, &[away(Way::There)])], [None, None]);
        let (closed, _) = line(State::Finished, &[away(Way::There), away(Way::There)]).unwrap();
        assert_eq!(closed, "2 follow-ups wait until the session is open again");
        let failed = |why: &str| Followup { failed: Some(why.into()), ..away(Way::Here) };
        assert_eq!(undelivered(&session(State::Ready), &[failed("no"), failed("no"), away(Way::Here)]).unwrap(), "2 follow-ups not delivered");
        assert_eq!(undelivered(&session(State::Ready), &[failed("It may have arrived.")]).unwrap(), "1 follow-up may not have arrived");
    }

    #[test]
    fn an_offline_session_takes_follow_ups_unless_the_reason_is_known() {
        let offline = Session { computer: Some("Ben".into()), ..crate::kept::tests::session("a", 0, State::Elsewhere) };
        assert!(sending(&offline).unwrap().unwrap().starts_with("Ben is offline."));
        assert_eq!([brief(&offline), state(&offline).into()], ["Offline", "Offline"]);
        let closed = Session { blocked: Some("It was finished.".into()), ..offline.clone() };
        assert_eq!((sending(&closed), state(&closed)), (Err("It was finished.".into()), "Finished"));
        let kiro = |state| sending(&Session { agent: Some(Agent::Kiro), ..crate::kept::tests::session("a", 0, state) });
        assert_eq!([kiro(State::Finished), kiro(State::Elsewhere)], [Err(KIRO_ONLY_READ.into()), Err(KIRO_ONLY_READ.into())]);
        let failed = |why: &str| Session { failed: Some(why.into()), ..offline.clone() };
        assert_eq!([asks(&failed("no")), asks(&failed("It may have arrived."))], [Some("Follow-up not delivered"), Some("Follow-up may not have arrived")]);
    }

    #[test]
    fn a_card_says_what_is_asked_before_the_last_message_and_nothing_when_there_is_neither() {
        let mut session = crate::kept::tests::session("a", 0, State::Ready);
        session.latest.line = " \n".into();
        assert_eq!(gist(&session), None);
        session.latest.line = "Done. ".into();
        assert_eq!(gist(&session), Some(("Done.", false)));
        session.needs_you = Some("It asked you a question.".into());
        assert_eq!(gist(&session), Some(("Asks a question", true)));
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
