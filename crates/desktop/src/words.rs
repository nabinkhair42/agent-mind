//! The words the window uses for sessions and times. They follow GLOSSARY.md.

mod queue;
mod time;
mod usage;

pub use queue::{
    AddOn, Notice, Step, brief, fixed, held, lacks, notice, plainly, refusal, sending, stop_there, waits, wants,
};
pub use time::{ago, clock, ended, lasts, moment, thinking, time, time_short, took, worked};
pub use usage::{left, money, money_short, span, told, used};

use crate::app::{Part, Tokens, Window, shown_path, unsure};
use crate::board::Column;
use crate::graph::{Agent, Commit, Doing, Kind, Paused, Session, State, SubAgent, SubAgentState};
use crate::live::todo;
use crate::talk::{Talk, Verb, called, talk};
use crate::worktrees::Left;

/// None when nobody told this computer which agent it was.
pub fn agent(agent: Option<Agent>) -> Option<&'static str> {
    agent.map(|agent| match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "GitHub Copilot",
        Agent::Antigravity => "Antigravity",
        Agent::Kiro => "Kiro",
        Agent::Cursor => "Cursor",
        Agent::Grok => "Grok Build",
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
        Agent::Cursor => "Cursor",
        Agent::Grok => "Grok",
    })
}

/// What a mode without checks means, for the question before it is turned on. `here` is for this device.
pub fn without_checks(agent: Option<Agent>, here: bool) -> String {
    format!(
        "{} then changes files and runs commands on {} device without asking you. Nobody stops a mistake.",
        speaker(agent),
        if here { "this" } else { "that" }
    )
}

/// How hard a model thinks, from the agent's own word for it.
pub fn effort(name: &str) -> String {
    let mut letters = name.chars();
    match name {
        "xhigh" => "Extra high".into(),
        _ => letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default(),
    }
}

/// The name of a model without its maker, which its agent stands for.
pub fn model(name: &str) -> &str {
    name.strip_prefix("Claude ").unwrap_or(name)
}

/// The agent of a session with the model and the effort it last used: "Claude Code · Opus · High".
pub fn doer(session: &Session) -> String {
    let parts = [agent(session.agent).map(String::from), session.model.clone(), session.effort.as_deref().map(effort)];
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// None for this computer, which needs no mention.
pub fn computer(session: &Session) -> Option<&str> {
    session.computer.as_deref()
}

/// That a session works in a worktree, and on which branch.
pub fn worktree(session: &Session) -> Option<String> {
    Some(match &session.worktree.as_ref()?.branch {
        Some(branch) => format!("Worktree on {branch}"),
        None => "Worktree without a branch".into(),
    })
}

/// The name of a branch, from its full name in git.
pub fn branch(name: &str) -> String {
    let short = ["refs/heads/", "refs/remotes/"].iter().find_map(|kind| name.strip_prefix(kind));
    if name == "HEAD" { "This commit".into() } else { shown_path(short.unwrap_or(name)) }
}

/// What the person should know before a worktree goes.
pub fn removing(left: &Left) -> String {
    let files = (left.files > 0).then(|| {
        let (are, they) = if left.files == 1 { ("is", "it") } else { ("are", "they") };
        format!("{} in it {are} not committed, and {they} will be lost. ", count(left.files, "file"))
    });
    let commits = (left.commits > 0).then(|| {
        let (are, they) = if left.commits == 1 { ("is", "It") } else { ("are", "They") };
        match &left.branch {
            Some(branch) => {
                format!("{} {are} on no other branch. {they} will stay on {branch}. ", count(left.commits, "commit"))
            }
            None => format!("{} {are} on no branch, and will be lost. ", count(left.commits, "commit")),
        }
    });
    let kept = (files.is_none() && commits.is_none())
        .then(|| "All work in it is committed and on another branch. ".to_string());
    format!(
        "{}This deletes its folder, with the files that git ignores. The session stays.",
        [files, commits, kept].into_iter().flatten().collect::<String>()
    )
}

/// The button that leads to an earlier session of a chat, which still has something to say.
pub fn earlier(session: &Session) -> String {
    match session.queued {
        _ if session.failed.is_some() => "Not delivered".into(),
        0 => "Show".into(),
        queued => format!("{} waiting", number(queued)),
    }
}

/// What the person should know before a session goes. `team` says that others have it too.
pub fn deleting(session: &Session, team: bool) -> String {
    let from = if team { "It goes from AgentMind, here and for your team." } else { "It goes from AgentMind." };
    let kept = match agent(session.agent) {
        Some(name) if session.earlier.is_empty() => format!("{name} keeps its own copy."),
        _ => "The providers keep their own copies.".into(),
    };
    let tree = if session.worktree.as_ref().is_some_and(|tree| tree.ours) { " Its worktree stays." } else { "" };
    format!("{from} {kept}{tree}")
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

/// The name of its program for the person, also when nobody knows the agent.
fn program(session: &Session) -> &'static str {
    agent(session.agent).unwrap_or("its agent")
}

/// " on Ben's Mac". Empty for this computer.
fn there(session: &Session) -> String {
    computer(session).map_or(String::new(), |name| format!(" on {name}"))
}

/// The agent in a sentence. Nobody knows it for some sessions of a teammate.
fn who(session: &Session) -> &'static str {
    session.agent.map_or("the agent", |agent| speaker(Some(agent)))
}

/// "shop", from the folder that a session runs in.
fn folder(session: &Session) -> Option<String> {
    session.folder.as_ref()?.file_name().map(|name| shown_path(&name.to_string_lossy()))
}

/// Why the session needs you, when it does.
pub fn needs(session: &Session) -> Option<&str> {
    match &session.needs_you {
        Some(what) if !what.trim().is_empty() => Some(what),
        Some(_) => Some("It needs you before it can continue."),
        None => session.failed.as_deref().map(|why| {
            if unsure(why) {
                "Your last follow-up may not have arrived."
            } else {
                "Your last follow-up was not delivered."
            }
        }),
    }
}

/// What it waits for, in a few words. Agents report one of a few sentences; one nobody expected is shown as it is.
pub fn asks(session: &Session) -> Option<&str> {
    let Some(what) = &session.needs_you else {
        return session
            .failed
            .as_deref()
            .map(|why| if unsure(why) { "Follow-up may not have arrived" } else { "Follow-up not delivered" });
    };
    Some(expected(what).unwrap_or(what))
}

/// The same for a place that others can see, such as a locked screen: never words that nobody expected, and never what it
/// wants to do.
pub fn asks_openly(what: &str) -> &'static str {
    match expected(what) {
        Some(words) if !words.starts_with(WANTS) => words,
        None if !what.starts_with(WANTS) => "Waits for you",
        _ => "Needs your permission",
    }
}

/// How a session says that it needs a permission for one thing.
const WANTS: &str = "Wants to ";

fn expected(what: &str) -> Option<&'static str> {
    Some(match what {
        "It needs your permission to continue." => "Needs your permission",
        "It asked you a question." => "Asks a question",
        "It needs your permission to leave the sandbox." => "Wants to leave the sandbox",
        "One of its helper agents needs your answer." => "A helper agent asks you",
        "It proposed a goal for you to approve." => "Proposes a goal",
        "A dialog is open and waits for your answer." => "Waits for your answer",
        "" | "It needs you before it can continue." => "Waits for you",
        _ => return None,
    })
}

pub const BROKE: &str = "Stopped with an error";

/// Its last turn ended with an error, and nothing goes on by itself.
pub fn broke(session: &Session) -> bool {
    session.paused == Some(Paused::Error)
        && matches!(session.state, State::Ready | State::Open | State::Finished)
        && matches!(Column::of(session), Column::Ready | Column::Finished)
}

/// That the account of a session has no credit left, and until when if its agent said it, or when it goes on by itself.
pub fn out_of_credit(session: &Session, today: &str) -> Option<String> {
    match session.paused.as_ref()? {
        Paused::Credit { until: Some(at) } if session.resumes => Some(format!("Continues at {}", clock(at, today))),
        Paused::Credit { until: Some(at) } => Some(format!("Out of credit until {}", clock(at, today))),
        Paused::Credit { until: None } => Some("Out of credit".into()),
        _ => None,
    }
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
    digits
        .char_indices()
        .flat_map(|(ix, c)| [(ix > 0 && (digits.len() - ix).is_multiple_of(3)).then_some(','), Some(c)])
        .flatten()
        .collect()
}

/// A number of tokens in at most five characters: "950", "1.23k", "84.2k", "1.64B". The whole one stands in a tooltip.
pub fn tokens(n: i64) -> String {
    let (n, mut unit) = (n.max(0) as f64, 0);
    if n < 1000. {
        return n.to_string();
    }
    // Three digits, so 999,999 is one million and not 1000k.
    let mut part = n;
    while part >= 999.5 && unit < 3 {
        (part, unit) = (part / 1e3, unit + 1);
    }
    let places = if part < 9.995 {
        2
    } else if part < 99.95 {
        1
    } else {
        0
    };
    let text = format!("{part:.places$}");
    let text = if places > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{text}{}", ["", "k", "M", "B"][unit])
}

/// "1,864,947,947 tokens", for the pointer and for a screen reader.
pub fn all_tokens(n: i64) -> String {
    count(n.max(0) as usize, "token")
}

/// "55.6%", and "<0.1%" for what would round to nothing.
pub fn share(part: i64, all: i64) -> String {
    let share = part as f64 * 100. / all.max(1) as f64;
    if part > 0 && share < 0.05 { "<0.1%".into() } else { format!("{share:.1}%") }
}

/// The kinds of tokens and how many of each, for a list. Those that did not occur are left out.
pub fn token_kinds(tokens: &Tokens) -> Vec<(&'static str, i64)> {
    let kinds = [
        ("New input", tokens.fresh),
        ("Input read from the cache", tokens.cached),
        ("Input written to the cache", tokens.written),
        ("Output", tokens.output),
        ("Thinking, part of the output", tokens.reasoning),
    ];
    kinds.into_iter().filter(|(_, n)| *n > 0).collect()
}

/// The name of a part of the context window.
pub fn part(part: Part) -> &'static str {
    match part {
        Part::Files => "Files",
        Part::Rules => "Rules",
        Part::Tools => "Other tools",
        Part::Thinking => "Thinking",
        Part::Skills => "Skills",
        Part::Shell => "Shell",
        Part::Messages => "Messages",
        Part::Notices => "Notices",
        Part::System => "System and tools",
    }
}

/// How full a context window is, in percent. None when its size is not known.
pub fn full(window: &Window) -> Option<i64> {
    window.size.filter(|size| *size > 0).map(|size| (window.used * 100 / size).min(100))
}

/// "Context window: 42% · 84.2k of 200k".
pub fn window(window: &Window) -> String {
    let used = tokens(window.used);
    match (full(window), window.size) {
        (Some(full), Some(size)) => format!("Context window: {full}% · {used} of {}", tokens(size)),
        _ => format!("Context window: {used} tokens"),
    }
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
    [role, some(agent.files, "file"), some(agent.commits, "commit").filter(|_| !short)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// For how long it has worked, or when it was last heard.
pub fn agent_time(agent: &SubAgent, today: &str, now: i64) -> String {
    if agent.state == SubAgentState::Working { ago(agent.started, now) } else { clock(&agent.last_on, today) }
}

/// The commit that a search calls "1a2b3c4 Add the coupon".
pub fn commit_of(commits: &[Commit], name: &str) -> Option<usize> {
    let id = name.split(' ').next().filter(|id| !id.is_empty())?;
    commits.iter().position(|commit| commit.hash.starts_with(id))
}

/// What a person sees of it at once, beside its title.
pub fn state(session: &Session) -> &str {
    match Column::of(session) {
        // What it wants to do can be long, and has its place on the card and above the prompt box.
        Column::NeedsYou => asks(session).map_or(Column::NeedsYou.name(), |asks| {
            if asks.starts_with(WANTS) { "Needs your permission" } else { asks }
        }),
        _ if broke(session) => BROKE,
        // Nobody knows whether it is still open there.
        Column::Finished if session.state == State::Elsewhere && session.blocked.is_none() => "Offline",
        Column::Finished if session.state == State::Looking => "Looking for it",
        Column::Ready | Column::Finished if session.state == State::Unknown => match session.agent {
            Some(Agent::Claude) => "Claude does not answer",
            Some(Agent::Codex) => "Codex does not answer",
            Some(Agent::OpenCode) => "OpenCode does not answer",
            Some(Agent::Copilot) => "Copilot does not answer",
            Some(Agent::Antigravity) => "Antigravity does not answer",
            Some(Agent::Kiro) => "Kiro does not answer",
            Some(Agent::Cursor) => "Cursor does not answer",
            Some(Agent::Grok) => "Grok Build does not answer",
            None => "Its agent does not answer",
        },
        // It never says whether it is busy.
        Column::Ready if session.state == State::Open => "Open",
        column => column.name(),
    }
}

/// What an agent does at this moment: "Running cargo test", the title of its thought, or "Waiting for 3 agents".
pub fn doing(doing: &Doing) -> String {
    match doing {
        Doing::Works => "Working".into(),
        Doing::Thinks(title) if title.is_empty() => thinking(true, None),
        Doing::Thinks(title) => title.clone(),
        Doing::Agents(n) => format!("Waiting for {}", count(*n, "agent")),
        Doing::Asks => "Needs you".into(),
        Doing::Uses(kind, about) if let Some(talk) = talk(*kind, about) => match (talk.verb, called(&talk.to)) {
            (Verb::Tell, name) => format!("Telling {} something", name.unwrap_or("another session")),
            (_, name) => [said(&talk, true), name.unwrap_or("another session")].join(" ").trim().into(),
        },
        Doing::Uses(kind, about) if let Some(words) = bare(*kind, about, true) => words.into(),
        Doing::Uses(kind, about) => {
            let between = if *kind == Kind::Asked && !about.is_empty() { ": " } else { " " };
            [step(*kind, true), about].join(between).trim().into()
        }
    }
}

/// What the agent does or did in one step. The command, file or task comes after it. A thought has `thinking`.
pub fn step(kind: Kind, running: bool) -> &'static str {
    match (kind, running) {
        (Kind::Thought, true) => "Thinking",
        (Kind::Thought, false) => "Thought",
        (Kind::Ran, true) => "Running",
        (Kind::Ran, false) => "Ran",
        (Kind::Read, true) => "Reading",
        (Kind::Read, false) => "Read",
        (Kind::Searched, true) => "Searching for",
        (Kind::Searched, false) => "Searched for",
        (Kind::Looked, true) => "Looking at",
        (Kind::Looked, false) => "Looked at",
        (Kind::Changed, true) => "Changing",
        (Kind::Changed, false) => "Changed",
        (Kind::Asked, true) => "Asking an agent",
        (Kind::Asked, false) => "Asked an agent",
        (Kind::Used, true) => "Using",
        (Kind::Used, false) => "Used",
        (Kind::Committed, true) => "Committing",
        (Kind::Committed, false) => "Committed",
    }
}

/// What an agent does with another session, before the name of that one or the words that it looks for.
pub fn said(talk: &Talk, running: bool) -> &'static str {
    match (talk.verb, running) {
        (Verb::Ask, true) => "Asking",
        (Verb::Ask, false) => "Asked",
        (Verb::Tell, true) => "Telling",
        (Verb::Tell, false) => "Told",
        (Verb::Find, true) if talk.to.is_empty() => "Looking for a session",
        (Verb::Find, false) if talk.to.is_empty() => "Looked for a session",
        (Verb::Find, true) => "Looking for a session:",
        (Verb::Find, false) => "Looked for a session:",
        (Verb::Read, true) if talk.to.starts_with("tell:") => "Looking at what it told",
        (Verb::Read, false) if talk.to.starts_with("tell:") => "Looked at what it told",
        (Verb::Read, true) => "Looking at",
        (Verb::Read, false) => "Looked at",
    }
}

/// A step whose words say it all: its command or file is not known yet, or it used one of the agent's own tools, whose name
/// says nothing to a person.
pub fn bare(kind: Kind, text: &str, running: bool) -> Option<&'static str> {
    let (now, done) = match (kind, text) {
        (Kind::Ran, "") => ("Running a command", "Ran a command"),
        (Kind::Read, "") => ("Reading a file", "Read a file"),
        (Kind::Searched, "") => ("Searching", "Searched"),
        (Kind::Changed, "") => ("Changing a file", "Changed a file"),
        (Kind::Used, name) => match todo::short(name).as_str() {
            "taskstop" | "killshell" | "killbash" => ("Stopping a background task", "Stopped a background task"),
            "taskoutput" | "bashoutput" => {
                ("Reading the output of a background task", "Read the output of a background task")
            }
            "wrapup" if name.starts_with("ccd_turn ") => ("Finishing", "Finished"),
            "todowrite" | "taskcreate" | "taskupdate" | "updateplan" | "updatetodo" | "updatetodos"
            | "managetodolist" => ("Updating the plan", "Updated the plan"),
            "taskget" | "tasklist" | "todoread" => ("Reading the plan", "Read the plan"),
            "toolsearch" => ("Looking for a tool", "Looked for a tool"),
            "skill" => ("Using a skill", "Used a skill"),
            "webfetch" => ("Reading a web page", "Read a web page"),
            "askuserquestion" => ("Asking you a question", "Asked you a question"),
            "exitplanmode" => ("Showing you a plan", "Showed you a plan"),
            _ => return None,
        },
        _ => return None,
    };
    Some(if running { now } else { done })
}

/// Many steps in one line: "Read", "6 files", "and searched twice".
pub struct Many {
    pub verb: &'static str,
    pub what: String,
    pub rest: String,
}

/// Many files read and searches in one line.
pub fn looked(files: usize, searches: usize, running: bool) -> Many {
    let times = match searches {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{} times", number(n)),
    };
    match (files, searches) {
        (0, _) => Many { verb: if running { "Searching" } else { "Searched" }, what: times, rest: String::new() },
        (files, 0) => Many { verb: step(Kind::Read, running), what: count(files, "file"), rest: String::new() },
        (files, _) => {
            Many { verb: step(Kind::Read, running), what: count(files, "file"), rest: format!("and searched {times}") }
        }
    }
}

#[cfg(test)]
mod tests;
