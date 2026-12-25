//! The words the window uses for sessions and times. They follow GLOSSARY.md.

use crate::app::{ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, Blocked, CLAUDE_SILENT, Followup, Given, REFUSED, Tokens, Way, Window, shown_path, unsure};
use crate::board::Column;
use crate::worktrees::Left;
use crate::graph::{Agent, Commit, Doing, Ended, Kind, Paused, Rights, Session, State, SubAgent, SubAgentState};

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
    })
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
            Some(branch) => format!("{} {are} on no other branch. {they} will stay on {branch}. ", count(left.commits, "commit")),
            None => format!("{} {are} on no branch, and will be lost. ", count(left.commits, "commit")),
        }
    });
    let kept = (files.is_none() && commits.is_none()).then(|| "All work in it is committed and on another branch. ".to_string());
    format!("{}This deletes its folder, with the files that git ignores. The session stays.", [files, commits, kept].into_iter().flatten().collect::<String>())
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

/// Why no session of Kiro takes a follow-up, open or not.
pub const KIRO_ONLY_READ: &str = "Kiro takes no follow-ups yet. It lets only one program use a session.";
/// The same for Cursor.
pub const CURSOR_ONLY_READ: &str = "Cursor takes no follow-ups from here yet.";

/// Why a finished session takes no follow-up.
fn closed(session: &Session) -> String {
    let (who, there) = (program(session), there(session));
    match session.agent {
        _ if session.blocked.is_some() => session.blocked.clone().unwrap_or_default(),
        Some(Agent::Antigravity) => "Antigravity takes no messages from here. Type it there.".into(),
        Some(Agent::Copilot) => format!("Open it in VS Code first. GitHub Copilot takes follow-ups only while the session is open in VS Code{there}."),
        _ => format!("This session is closed. Open it in {who}{there} to send a follow-up."),
    }
}

/// What can be done with AgentMind's add-on in Claude Code.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AddOn {
    Add,
    SwitchOn,
    Remove,
}

impl AddOn {
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "Add it",
            Self::SwitchOn => "Switch it on",
            Self::Remove => "Remove the add-on",
        }
    }
}

/// An open session that only waits for the add-on: what a follow-up waits for, and what the person can click. Text is taken
/// all the same, because without the add-on it goes in when the session is closed.
pub fn lacks(session: &Session) -> Option<(&'static str, Option<Step>)> {
    let why = session.blocked.as_deref().filter(|_| !matches!(session.state, State::Finished | State::Elsewhere))?;
    // Only the person there can add it.
    let here = session.computer.is_none();
    Some(match why {
        ADD_ON_MISSING if here => ("until the add-on is there or the session is closed", Some(Step::AddOn(AddOn::Add))),
        ADD_ON_OFF if here => ("until the add-on is on or the session is closed", Some(Step::AddOn(AddOn::SwitchOn))),
        ADD_ON_RELOAD | ADD_ON_STARTING => ("until the add-on has started or the session is closed", None),
        CLAUDE_SILENT => ("until Claude Code answers", None),
        _ => return None,
    })
}

/// What a session that goes on may do. Nobody can answer it when it asks for more.
fn rights(rights: Rights) -> &'static str {
    match rights {
        Rights::Read => "It can only read files",
        Rights::Write => "It can write in this folder",
        Rights::Full => "It has full access to this device",
    }
}

/// What will happen to a follow-up, or why it cannot be sent.
pub fn sending(session: &Session) -> Result<Option<String>, String> {
    let who = who(session);
    if session.agent == Some(Agent::Kiro) {
        return Err(KIRO_ONLY_READ.into());
    }
    if session.agent == Some(Agent::Cursor) {
        return Err(CURSOR_ONLY_READ.into());
    }
    Ok(Some(match (session.state, &session.blocked) {
        (State::Finished, _) if session.needs_app => "It goes on in VS Code. Your follow-up waits until VS Code is open.".into(),
        (State::Finished, _) if session.goes_on => {
            let place = folder(session).map_or(String::new(), |name| format!(" in {name}"));
            let may = session.rights.map_or(String::new(), |may| format!(" {}, as before. What needs more is refused.", rights(may)));
            format!("Closed. Your follow-up starts it again{place}.{may}")
        }
        (State::Finished, _) => return Err(closed(session)),
        (_, Some(why)) if let Some((until, _)) = lacks(session) => {
            let change = if why == ADD_ON_MISSING { " Adding it changes your Claude Code settings, and you can remove it in Settings." } else { "" };
            format!("{why}{change} Your follow-up waits {until}.")
        }
        (_, Some(why)) if why == ADD_ON_MISSING => return Err(format!("The add-on is missing on {}. It can be added to Claude Code there.", computer(session).unwrap_or("that device"))),
        (_, Some(why)) => return Err(why.clone()),
        (State::Elsewhere, _) => format!("{} is offline. Your follow-up waits here for up to 7 days, until AgentMind and the session are open there.", computer(session).unwrap_or("Its device")),
        _ if session.needs_you.is_some() => format!("{}. Answer it in {}{}.", asks(session).unwrap_or_default(), program(session), there(session)),
        (State::Working, _) => format!("{who} works. Your follow-up waits until it is done."),
        _ if session.agents_working > 0 => format!("{who} waits for its agents. Your follow-up waits too."),
        (State::Ready | State::Open, _) => return Ok(None),
        (State::Looking, _) => "AgentMind looks for this session. Your follow-up waits until it is found.".into(),
        (State::Unknown, _) => format!("{who} does not answer. Your follow-up waits until it does."),
    }))
}

/// The one thing that the person can do about it, as a button.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    /// Lets the queue go on.
    Continue,
    /// Adds the add-on to Claude Code, or switches it on.
    AddOn(AddOn),
    /// Shows the folder of the session.
    OpenIn,
    /// Starts VS Code.
    OpenCode,
}

/// What the person should know now, beside the agent.
#[derive(Clone, PartialEq, Debug)]
pub struct Notice {
    pub short: String,
    /// All of it, for the pointer.
    pub whole: String,
    pub step: Option<Step>,
}

/// What stands beside the agent before anything is sent: only what the person cannot see elsewhere, or can do something
/// about. What a message waits for is said once one waits, see `held`.
pub fn notice(session: &Session) -> Option<Notice> {
    let whole = sending(session).ok()??;
    let (short, step) = match session.state {
        _ if let Some((_, step)) = lacks(session) => {
            let step = step?;
            (if step == Step::AddOn(AddOn::Add) { "Needs the add-on" } else { "The add-on is off" }.into(), Some(step))
        }
        State::Finished if session.needs_app => ("Needs VS Code".into(), Some(Step::OpenCode)),
        State::Finished => {
            let place = folder(session).map_or("Goes on when you write".into(), |name| format!("Goes on in {name}"));
            // That it can write is what one expects.
            let may = match session.rights {
                Some(Rights::Read) => " · Read only",
                Some(Rights::Full) => " · Full access",
                Some(Rights::Write) | None => "",
            };
            (format!("{place}{may}"), None)
        }
        // Its name stands right before.
        State::Elsewhere => ("Waits until it is online".into(), None),
        // What it asks stands beside the title.
        _ if session.needs_you.is_some() => (format!("Answer it in {}{}", program(session), there(session)), None),
        _ => return None,
    };
    Some(Notice { short, whole, step })
}

/// Why the first follow-up that waits does not go out as soon as the agent is free, beside its text on the tray. A failed one
/// says itself what happened.
pub fn held(session: &Session, queue: &[Followup], today: &str) -> Option<Notice> {
    queue.iter().find(|f| f.failed.is_none() && !f.sending)?;
    let say = |short: &str, whole: String, step| Some(Notice { short: short.into(), whole, step });
    if lacks(session).is_some() {
        let short = if session.blocked.as_deref() == Some(CLAUDE_SILENT) { "Waits for Claude Code" } else { "Waits for the add-on" };
        return say(short, sending(session).ok()??, None);
    }
    if let Some(paused) = &session.paused
        // Nothing goes on there before the session is open again.
        && (session.state != State::Finished || session.goes_on)
    {
        return Some(stopped(session, paused, today));
    }
    if session.state == State::Finished && session.needs_app {
        return say("Waits for VS Code", sending(session).ok()??, None);
    }
    if let Some((short, whole)) = held_back(session, queue, today) {
        return say(short, whole, None);
    }
    session.needs_you.as_ref()?;
    say("Waits for your answer", format!("{}.", holds(session)), None)
}

/// Why the queue of a session waits although nothing runs there, and what ends that.
fn stopped(session: &Session, paused: &Paused, today: &str) -> Notice {
    let who = who(session);
    // Only the computer that the session is on can let it go on.
    let go_on = computer(session).is_none().then_some(Step::Continue);
    let (short, step) = match paused {
        Paused::Stopped if go_on.is_none() => (format!("{who} was stopped there"), None),
        // These two take nothing in an open session before the person writes there.
        Paused::Stopped if session.state != State::Finished && matches!(session.agent, Some(Agent::Claude | Agent::Codex)) => {
            let whole = format!("You stopped {}. Write in the session once, then this is sent.", program(session));
            return Notice { short: "Write in the session once".into(), whole, step: session.folder.is_some().then_some(Step::OpenIn) };
        }
        Paused::Stopped => (format!("You stopped {who}"), go_on),
        Paused::Error => (format!("{who} stopped with an error"), go_on),
        // Another account of the agent can have credit sooner, and only the person knows.
        Paused::Credit { until: Some(at) } => (format!("Out of credit until {}", clock(at, today)), go_on),
        Paused::Credit { until: None } => (format!("{who} is out of credit"), go_on),
    };
    Notice { whole: format!("{short}. Your follow-ups wait."), short, step }
}

/// The few words of a reason that stand where one would write. All of it comes with the pointer.
pub fn brief(why: &str) -> String {
    match Blocked::named(why) {
        Some(Blocked::UpdateClaude) => "Update Claude Code first".into(),
        Some(Blocked::UpdateCodex) => "Update Codex first".into(),
        Some(Blocked::FolderGone) => "Its folder is gone".into(),
        Some(Blocked::TranscriptGone) => "Claude Code no longer has it".into(),
        Some(Blocked::FolderNotTrusted) => "Its folder is not trusted yet".into(),
        Some(Blocked::OpenElsewhere) => "It is open somewhere else".into(),
        Some(Blocked::BackgroundOff) => "Background sessions are switched off".into(),
        Some(Blocked::OtherRights) => "Open it in Claude Code".into(),
        _ if why == REFUSED => "Only possible at that device".into(),
        _ => why.split_once(". ").map_or(why.trim_end_matches('.'), |(first, _)| first).into(),
    }
}

/// What a follow-up waits for, or how far it got.
pub fn waits(followup: &Followup, session: &Session, today: &str) -> String {
    let (who, online) = (who(session), session.state != State::Elsewhere);
    let says = match (followup.given, &followup.to) {
        (Some(Given::NotStarted), _) => format!("{who} has it and has not started yet"),
        (Some(Given::Now), _) => format!("{who} reads it after this step"),
        (None, None) if followup.sending => format!("Sending to {who}"),
        (None, None) => holds(session),
        (None, Some((_, Way::There))) if online => holds(session),
        (None, Some((name, Way::Here | Way::Leaving))) if online => format!("On its way to {name}"),
        (None, Some((name, Way::Here))) => match &followup.until {
            Some(at) => format!("Waits until {name} is online, but not longer than {}", clock(at, today)),
            None => format!("Waits until {name} is online"),
        },
        (None, Some((name, Way::Leaving))) => format!("May have reached {name}. That is known when it is online again"),
        (None, Some((name, Way::There))) => format!("{name} has it. {who} gets it there when the session is open and free"),
    };
    // A secret never goes to another computer.
    if followup.hidden && followup.to.is_some() { format!("{says}. The secret in it is left out for {who}") } else { says }
}

/// What a session has to do or get before it takes the next follow-up.
fn holds(session: &Session) -> String {
    let who = who(session);
    match session.state {
        _ if let Some((until, _)) = lacks(session) => format!("Waits {until}"),
        State::Finished if session.needs_app => "Waits until VS Code is open".into(),
        State::Finished if !session.goes_on => "Waits until the session is open again".into(),
        State::Looking => "Waits until AgentMind has found the session".into(),
        State::Unknown => format!("Waits until {who} answers AgentMind"),
        _ if session.needs_you.is_some() => format!("Waits until you answer {who}"),
        _ if session.paused.is_some() => format!("Waits because {who} stopped"),
        State::Working => format!("Waits until {who} is done"),
        _ if session.agents_working > 0 => format!("Waits until the agents of {who} are done"),
        _ => format!("Waits until {who} takes it"),
    }
}

/// Follow-ups that wait for more than a free session: in a few words, and all of it.
fn held_back(session: &Session, queue: &[Followup], today: &str) -> Option<(&'static str, String)> {
    let waiting = queue.iter().filter(|f| f.failed.is_none()).count();
    if session.state == State::Finished && !session.goes_on && waiting > 0 {
        let brief = format!("{} until the session is open again", if waiting == 1 { "1 follow-up waits".into() } else { format!("{waiting} follow-ups wait") });
        let what = computer(session).map_or("Open it, or remove what stands above.".into(), |name| format!("Open it on {name}, or remove there what is no longer needed."));
        return Some(("Waits until it is open", format!("{brief}. {what}")));
    }
    let mut here = queue.iter().filter(|f| f.failed.is_none() && matches!(f.to, Some((_, Way::Here))));
    let first = here.next().filter(|_| session.state == State::Elsewhere)?;
    let (name, count) = (&first.to.as_ref()?.0, 1 + here.count());
    let (begin, which) = if count == 1 { ("Waits".into(), "") } else { (format!("{count} wait"), "the first ") };
    let until = first.until.as_ref().map_or(String::new(), |at| format!(", {which}until {}", clock(at, today)));
    let whole = format!("{begin} for {name} to come online{until}. AgentMind sends by itself when it is open there. What waited for 7 days fails, and can be sent again.");
    Some(("Waits until it is online", whole))
}

/// Why a waiting follow-up cannot be edited, and whether it can still be removed.
pub fn fixed(followup: &Followup) -> Option<(String, bool)> {
    match (&followup.to, &followup.from) {
        _ if followup.editable || followup.failed.is_some() => None,
        (Some((name, Way::Leaving)), _) => Some((format!("It may have reached {name} already, so it is too late to edit or remove it."), false)),
        (Some((name, Way::There)), _) => Some((format!("{name} has it, so it can only be removed there."), false)),
        _ if followup.given.is_some() => Some(("Its agent has it already, so it is too late to edit or remove it.".into(), false)),
        // For a moment, and then it is gone.
        _ if followup.sending => None,
        // Without a reason a missing pencil looks like a fault.
        (_, Some(name)) => Some((format!("{name} wrote it, so you can remove it but not edit it."), true)),
        _ => Some(("It holds a hidden secret, which editing would lose. You can remove it.".into(), true)),
    }
}

/// Why the engine did not do something, without the words of its database.
pub fn plainly(why: &str) -> String {
    if why.contains("database is locked") { "AgentMind is still busy with something else. Try again in a moment.".into() } else { why.into() }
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

pub const BROKE: &str = "Stopped with an error";

/// Its last turn ended with an error, and nothing goes on by itself.
pub fn broke(session: &Session) -> bool {
    session.paused == Some(Paused::Error) && matches!(session.state, State::Ready | State::Open | State::Finished) && matches!(Column::of(session), Column::Ready | Column::Finished)
}

/// That the account of a session has no credit left, and until when if its agent said it.
pub fn out_of_credit(session: &Session, today: &str) -> Option<String> {
    match session.paused.as_ref()? {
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
    digits.char_indices().flat_map(|(ix, c)| [(ix > 0 && (digits.len() - ix).is_multiple_of(3)).then_some(','), Some(c)]).flatten().collect()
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
    let places = if part < 9.995 { 2 } else if part < 99.95 { 1 } else { 0 };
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
    [role, some(agent.files, "file"), some(agent.commits, "commit").filter(|_| !short)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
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
        Column::NeedsYou => asks(session).unwrap_or(Column::NeedsYou.name()),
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
            None => "Its agent does not answer",
        },
        // It never says whether it is busy.
        Column::Ready if session.state == State::Open => "Open",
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

/// "40 s", "4 min" or "1 h 5 min".
pub fn lasts(seconds: i64) -> String {
    match (seconds / 3600, seconds % 3600 / 60) {
        (0, 0) => format!("{seconds} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// "Thinking" while it runs, then "Thought for 3 s", or "Thought" when nobody knows how long it took.
pub fn thinking(running: bool, ms: Option<i64>) -> String {
    match ms {
        _ if running => "Thinking".into(),
        Some(ms) => format!("Thought for {}", lasts((ms.max(0) as u64).div_ceil(1000).max(1) as i64)),
        None => "Thought".into(),
    }
}

/// The end of a turn: "14:05 · 4 min".
pub fn ended(ended: &Ended, today: &str) -> String {
    let took = ended.seconds.filter(|s| *s > 0).map(lasts);
    [Some(clock(&ended.at, today)).filter(|at| !at.is_empty()), took].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// How long a step took: "1 min 20 s". Empty when nobody knows, and for less than a second.
pub fn took(ms: Option<i64>) -> String {
    match ms.unwrap_or_default() / 1000 {
        0 => String::new(),
        s @ 60..600 if s % 60 > 0 => format!("{} min {} s", s / 60, s % 60),
        s => lasts(s),
    }
}

/// What the agent did before a message: "Worked for 4 min · 3 files · 1 commit", without the time when nobody knows it.
/// `steps` says that it did more than change files. None when that is nothing worth a line.
// shortcut: this is the time between two messages, so waiting for a permission counts, subtract it once agents report it.
pub fn worked(seconds: Option<i64>, files: usize, commits: usize, steps: bool) -> Option<String> {
    let changed = files + commits > 0;
    let time = match seconds {
        Some(s) if s >= 60 || (s > 0 && (changed || steps)) => Some(format!("Worked for {}", lasts(s))),
        _ => (steps && !changed).then(|| "Worked".into()),
    };
    let done = [(files, "file"), (commits, "commit")].into_iter().filter(|(n, _)| *n > 0).map(|(n, thing)| count(n, thing));
    let all: Vec<String> = time.into_iter().chain(done).collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

/// What an agent does at this moment: "Running cargo test", the title of its thought, or "Waiting for 3 agents".
pub fn doing(doing: &Doing) -> String {
    match doing {
        Doing::Works => "Working".into(),
        Doing::Thinks(title) if title.is_empty() => thinking(true, None),
        Doing::Thinks(title) => title.clone(),
        Doing::Agents(n) => format!("Waiting for {}", count(*n, "agent")),
        Doing::Asks => "Needs you".into(),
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

/// A step whose words say it all: its command or file is not known yet, or it used one of the agent's own tools, whose name
/// says nothing to a person.
pub fn bare(kind: Kind, text: &str, running: bool) -> Option<&'static str> {
    let (now, done) = match (kind, text) {
        (Kind::Ran, "") => ("Running a command", "Ran a command"),
        (Kind::Read, "") => ("Reading a file", "Read a file"),
        (Kind::Searched, "") => ("Searching", "Searched"),
        (Kind::Changed, "") => ("Changing a file", "Changed a file"),
        (Kind::Used, name) => match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
            "taskstop" | "killshell" | "killbash" => ("Stopping a background task", "Stopped a background task"),
            "taskoutput" | "bashoutput" => ("Reading the output of a background task", "Read the output of a background task"),
            "todowrite" | "taskcreate" | "taskupdate" | "updateplan" => ("Updating the plan", "Updated the plan"),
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

/// What stands beside the mark of an agent that works when nobody knows more. It is no step, and changes now and then.
pub fn calm(seconds: i64) -> &'static str {
    const WORDS: [&str; 10] = ["Pondering…", "Mulling it over…", "Turning it over…", "Weighing it up…", "Piecing it together…", "Thinking it through…", "Taking a closer look…", "Untangling it…", "Working it out…", "Taking its time…"];
    WORDS[(seconds.max(0) / 8) as usize % WORDS.len()]
}

/// Many files read and searches in one line, in three parts: "Read", "6 files", "and searched twice".
pub fn looked(files: usize, searches: usize, running: bool) -> (&'static str, String, String) {
    let times = match searches {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{} times", number(n)),
    };
    match (files, searches) {
        (0, _) => (if running { "Searching" } else { "Searched" }, times, String::new()),
        (files, 0) => (step(Kind::Read, running), count(files, "file"), String::new()),
        (files, _) => (step(Kind::Read, running), count(files, "file"), format!("and searched {times}")),
    }
}

/// `2026-01-31 14:05` in full, for the pointer: `Saturday, 31 January 2026 at 14:05`.
pub fn moment(at: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let Some((day, time)) = at.split_once(' ') else { return at.into() };
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    let (Some(year @ 1..), Some(month @ 1..=12), Some(date)) = (parts.next(), parts.next(), parts.next()) else { return at.into() };
    // Sakamoto's way: a year begins in March, so that a leap day is its last one.
    let y = if month < 3 { year - 1 } else { year };
    let weekday = (y + y / 4 - y / 100 + y / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][month - 1] + date) % 7;
    format!("{}, {date} {} {year} at {time}", DAYS[weekday], MONTHS[month - 1])
}

/// `2026-01-31` as `31 Jan`.
fn date(day: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(month @ 1..=12), Some(date)) => Some(format!("{date} {}", MONTHS[month - 1])),
        _ => None,
    }
}

/// `2026-01-31 14:05` as `14:05` today and `31 Jan, 14:05` on other days.
pub fn clock(at: &str, today: &str) -> String {
    match at.split_once(' ') {
        None => String::new(),
        Some((day, time)) if day == today => time.into(),
        Some((day, time)) => date(day).map_or(at.into(), |date| format!("{date}, {time}")),
    }
}

/// The same for the beginning of an hour, and `31 Jan` for a whole day.
pub fn time(begins: &str, today: &str) -> String {
    if begins.contains(' ') { clock(begins, today) } else { date(begins).unwrap_or_default() }
}

/// Without the day of an hour, for the axis of a chart.
pub fn time_short(begins: &str) -> String {
    begins.split_once(' ').map_or_else(|| time(begins, ""), |(_, hour)| hour.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_of_tokens_is_short_and_never_rounds_to_a_thousand() {
        let short = [0, 950, 999, 1000, 1234, 9949, 9950, 84_210, 999_499, 999_500, 1_234_567, 12_000_000, 999_600_000, 3_000_000_000].map(tokens);
        assert_eq!(short, ["0", "950", "999", "1k", "1.23k", "9.95k", "9.95k", "84.2k", "999k", "1M", "1.23M", "12M", "1B", "3B"]);
        assert_eq!([99_960, 100_000, 1_640_000_000, 1_864_947_947, 5_000_000_000_000].map(tokens), ["100k", "100k", "1.64B", "1.86B", "5000B"]);
        assert_eq!([share(1, 1), share(556, 1000), share(1, 9000), share(0, 0)], ["100.0%", "55.6%", "<0.1%", "0.0%"]);
        assert_eq!(full(&Window { used: 84_210, size: Some(200_000) }), Some(42));
        assert_eq!(window(&Window { used: 84_210, size: Some(200_000) }), "Context window: 42% · 84.2k of 200k");
        assert_eq!([time("2026-01-02 14:00", "2026-01-02"), time("2026-01-01 14:00", "2026-01-02"), time("2026-01-02", "2026-01-02"), time_short("2026-01-01 14:00")], ["14:00", "1 Jan, 14:00", "2 Jan", "14:00"]);
        assert_eq!([full(&Window { used: 5, size: None }), full(&Window { used: 9, size: Some(3) })], [None, Some(100)]);
    }

    #[test]
    fn nobody_loses_work_with_a_worktree_unasked() {
        let words = |files, commits, branch: Option<&str>| removing(&Left { files, commits, branch: branch.map(String::from) });
        let after = "This deletes its folder, with the files that git ignores. The session stays.";
        assert_eq!(words(0, 0, Some("me/a")), format!("All work in it is committed and on another branch. {after}"));
        assert_eq!(words(1, 2, Some("me/a")), format!("1 file in it is not committed, and it will be lost. 2 commits are on no other branch. They will stay on me/a. {after}"));
        assert_eq!(words(0, 1, None), format!("1 commit is on no branch, and will be lost. {after}"));
    }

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
        let session = |state| Session { state, agent: Some(Agent::Claude), ..crate::kept::tests::session("a", 0, State::Ready) };
        let says = |way, state| waits(&away(way), &session(state), "2026-01-30");
        let (off, on) = (State::Elsewhere, State::Working);
        assert_eq!(says(Way::Here, off), "Waits until Ben is online, but not longer than 31 Jan, 14:05");
        assert_eq!([says(Way::Here, on), says(Way::Leaving, on), says(Way::There, on)], ["On its way to Ben", "On its way to Ben", "Waits until Claude is done"]);
        assert!(says(Way::Leaving, off).starts_with("May have reached Ben") && says(Way::There, off).starts_with("Ben has it. "));
        assert_eq!(says(Way::There, State::Finished), "Waits until the session is open again");
        let hidden = Followup { hidden: true, ..away(Way::Leaving) };
        assert_eq!(waits(&hidden, &session(on), ""), "On its way to Ben. The secret in it is left out for Claude");
        // The engine refuses to remove the last two.
        assert_eq!([Way::Here, Way::Leaving, Way::There].map(|way| fixed(&away(way)).map(|(_, remove)| remove)), [None, Some(false), Some(false)]);
        let secret = Followup { editable: false, ..away(Way::Here) };
        assert!(fixed(&secret).is_some_and(|(why, remove)| why.contains("secret") && remove));

        let line = |state, queue: &[Followup]| held_back(&session(state), queue, "2026-01-31");
        let (one, whole) = line(State::Elsewhere, &[away(Way::There), away(Way::Here)]).unwrap();
        assert_eq!(one, "Waits until it is online");
        assert!(whole.starts_with("Waits for Ben to come online, until 14:05. "));
        assert!(line(State::Elsewhere, &[away(Way::Here), away(Way::Here)]).unwrap().1.starts_with("2 wait for Ben to come online, the first until 14:05. "));
        assert_eq!([line(State::Ready, &[away(Way::Here)]), line(State::Elsewhere, &[away(Way::There)])], [None, None]);
        let (_, closed) = line(State::Finished, &[away(Way::There), away(Way::There)]).unwrap();
        assert!(closed.starts_with("2 follow-ups wait until the session is open again. "));
        let failed = Followup { failed: Some("no".into()), ..away(Way::Here) };
        assert_eq!(held(&session(State::Elsewhere), &[failed], ""), None, "its row says it");
    }

    fn waiting() -> Followup {
        Followup { id: 1, text: "hi".into(), from: None, failed: None, unsure: false, sending: false, given: None, hidden: false, editable: true, to: None, at: None, until: None }
    }

    #[test]
    fn a_reason_is_a_few_words_long() {
        let short = |why: Blocked| brief(&why.to_string());
        assert_eq!([short(Blocked::UpdateClaude), short(Blocked::FolderGone)], ["Update Claude Code first", "Its folder is gone"]);
        assert_eq!([brief(KIRO_ONLY_READ), brief("Ben is offline."), brief(REFUSED)], ["Kiro takes no follow-ups yet", "Ben is offline", "Only possible at that device"]);
    }

    #[test]
    fn without_the_add_on_a_follow_up_waits_and_the_box_has_the_button() {
        let session = |why: &str| Session { agent: Some(Agent::Claude), blocked: Some(why.into()), ..crate::kept::tests::session("a", 0, State::Working) };
        let step = |session: &Session| notice(session).and_then(|notice| notice.step);
        let missing = session(ADD_ON_MISSING);
        assert_eq!([step(&missing), step(&session(ADD_ON_OFF)), step(&session(ADD_ON_STARTING))], [Some(Step::AddOn(AddOn::Add)), Some(Step::AddOn(AddOn::SwitchOn)), None]);
        assert!(sending(&missing).unwrap().unwrap().ends_with("Your follow-up waits until the add-on is there or the session is closed."));
        // Only its own computer can add it, and a finished session needs none.
        for (other, says) in [(Session { computer: Some("Ben".into()), ..missing.clone() }, "on Ben"), (Session { state: State::Finished, ..missing.clone() }, "")] {
            assert!(sending(&other).unwrap_err().contains(says) && step(&other).is_none());
        }
        assert!(sending(&Session { goes_on: true, state: State::Finished, ..missing }).unwrap().unwrap().starts_with("Closed. "));
        assert_eq!(sending(&session("Update it.")), Err("Update it.".into()));
        // One that starts by itself is no business of the person, until something waits for it. Then it also goes in when a
        // session is closed, on a teammate's computer too.
        let starting = session(ADD_ON_STARTING);
        for session in [Session { computer: Some("Ben".into()), ..starting.clone() }, starting] {
            assert!(sending(&session).unwrap().unwrap().ends_with("or the session is closed.") && notice(&session).is_none());
            assert_eq!(held(&session, &[waiting()], "").unwrap().short, "Waits for the add-on");
        }
    }

    #[test]
    fn the_box_says_only_what_changes_what_happens_to_a_message() {
        let session = |state| Session { state, agent: Some(Agent::Claude), folder: Some("/work/shop".into()), ..crate::kept::tests::session("a", 0, State::Ready) };
        let waiting = waiting();
        let short = |session: &Session| notice(session).map(|notice| notice.short);
        for state in [State::Ready, State::Open, State::Finished, State::Working, State::Looking, State::Unknown] {
            assert_eq!(short(&session(state)), None, "the page says it above");
        }
        assert_eq!([state(&session(State::Open)), state(&session(State::Ready))], ["Open", "Ready"]);

        let on = Session { goes_on: true, rights: Some(Rights::Read), ..session(State::Finished) };
        assert_eq!(short(&on).unwrap(), "Goes on in shop · Read only");
        assert_eq!(sending(&on).unwrap().unwrap(), "Closed. Your follow-up starts it again in shop. It can only read files, as before. What needs more is refused.");
        assert_eq!(waits(&waiting, &on, ""), "Waits until Claude takes it");
        let app = Session { needs_app: true, ..on.clone() };
        assert_eq!(notice(&app).map(|n| (n.short, n.step)), Some(("Needs VS Code".into(), Some(Step::OpenCode))));
        let copilot = Session { agent: Some(Agent::Copilot), ..session(State::Finished) };
        assert!(sending(&copilot).unwrap_err().contains("only while the session is open in VS Code"));
        assert_eq!(sending(&session(State::Finished)).unwrap_err(), "This session is closed. Open it in Claude Code to send a follow-up.");

        let commits = ["1a2b3c4d5e", "9f8e7d6c5b"].map(|hash| Commit { hash: hash.into(), message: "Add the coupon".into(), at: String::new() });
        assert_eq!(["9f8e7d6 Add the coupon", "0000000 Gone", ""].map(|name| commit_of(&commits, name)), [Some(1), None, None]);

        let asked = Session { needs_you: Some("It needs your permission to continue.".into()), ..session(State::Working) };
        assert_eq!((state(&asked), short(&asked)), ("Needs your permission", Some("Answer it in Claude Code".into())));
        let away = Session { computer: Some("Ben".into()), ..asked };
        assert_eq!(sending(&away).unwrap().unwrap(), "Needs your permission. Answer it in Claude Code on Ben.");

        let paused = |agent, paused| Session { agent: Some(agent), paused: Some(paused), ..session(State::Ready) };
        let says = |session: &Session, waiting: &[Followup]| held(session, waiting, "2026-01-31").map(|n| (n.short, n.step));
        let (claude, codex) = (paused(Agent::Claude, Paused::Stopped), Session { goes_on: true, state: State::Finished, ..paused(Agent::Codex, Paused::Stopped) });
        let one = std::slice::from_ref(&waiting);
        assert_eq!(says(&paused(Agent::Codex, Paused::Stopped), one), Some(("Write in the session once".into(), Some(Step::OpenIn))));
        assert_eq!(says(&Session { goes_on: false, ..codex.clone() }, one).unwrap().0, "Waits until it is open");
        assert_eq!(held(&claude, one, "").unwrap().whole, "You stopped Claude Code. Write in the session once, then this is sent.");
        assert_eq!(says(&codex, one), Some(("You stopped Codex".into(), Some(Step::Continue))));
        assert_eq!((says(&codex, &[]), short(&codex)), (None, Some("Goes on in shop".into())), "nothing waits");
        let error = paused(Agent::Claude, Paused::Error);
        assert_eq!([state(&error), state(&Session { state: State::Working, ..error.clone() }), state(&Session { agents_working: 1, ..error.clone() })], [BROKE, "Working", "Working"]);
        assert_eq!([&Session { state: State::Finished, ..error.clone() }, &codex].map(state), [BROKE, "Finished"]);
        let credit = paused(Agent::Codex, Paused::Credit { until: Some("2026-01-31 14:05".into()) });
        assert_eq!(says(&credit, one), Some(("Out of credit until 14:05".into(), Some(Step::Continue))));
        assert_eq!(out_of_credit(&credit, "2026-01-30").unwrap(), "Out of credit until 31 Jan, 14:05");
        assert_eq!(out_of_credit(&codex, ""), None, "it was stopped");
        let there = Session { computer: Some("Ben".into()), ..codex };
        assert_eq!(says(&there, one), Some(("Codex was stopped there".into(), None)));
    }

    #[test]
    fn an_offline_session_takes_follow_ups_unless_the_reason_is_known() {
        let offline = Session { computer: Some("Ben".into()), ..crate::kept::tests::session("a", 0, State::Elsewhere) };
        assert!(sending(&offline).unwrap().unwrap().starts_with("Ben is offline."));
        assert_eq!([notice(&offline).unwrap().short.as_str(), state(&offline)], ["Waits until it is online", "Offline"]);
        let closed = Session { blocked: Some("It was finished.".into()), ..offline.clone() };
        assert_eq!((sending(&closed), state(&closed)), (Err("It was finished.".into()), "Finished"));
        for (agent, why) in [(Agent::Kiro, KIRO_ONLY_READ), (Agent::Cursor, CURSOR_ONLY_READ)] {
            let takes = |state| sending(&Session { agent: Some(agent), ..crate::kept::tests::session("a", 0, state) });
            assert_eq!([takes(State::Finished), takes(State::Elsewhere)], [Err(why.into()), Err(why.into())]);
        }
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
        assert_eq!(["2026-12-25 13:23", "2024-02-29 09:00", ""].map(moment), ["Friday, 25 December 2026 at 13:23", "Thursday, 29 February 2024 at 09:00", ""]);
        assert_eq!([0, 999, 1_204, 25_638, 1_000_000].map(number), ["0", "999", "1,204", "25,638", "1,000,000"]);
        assert_eq!([count(1, "file"), count(1_204, "file")], ["1 file", "1,204 files"]);
        let worked = |seconds, files, commits, steps| worked(seconds, files, commits, steps).unwrap_or_default();
        assert_eq!([worked(Some(40), 0, 0, false), worked(None, 0, 0, false), worked(None, 0, 0, true)], ["", "", "Worked"]);
        assert_eq!([worked(Some(40), 0, 0, true), worked(Some(250), 3, 1, true)], ["Worked for 40 s", "Worked for 4 min · 3 files · 1 commit"]);
        assert_eq!([worked(Some(7230), 0, 0, false), worked(Some(3700), 0, 0, false)], ["Worked for 2 h", "Worked for 1 h 1 min"]);
        assert_eq!([worked(None, 2, 1, true), worked(Some(0), 1, 0, false)], ["2 files · 1 commit", "1 file"]);
        assert_eq!([None, Some(900), Some(22_400), Some(80_000), Some(3_900_000)].map(took), ["", "", "22 s", "1 min 20 s", "1 h 5 min"]);
        let looked = |files, searches| { let (verb, what, rest) = looked(files, searches, false); format!("{verb} {what} {rest}") };
        assert_eq!([looked(6, 2), looked(1, 0), looked(0, 7)], ["Read 6 files and searched twice", "Read 1 file ", "Searched 7 times "]);
        assert_eq!([0, 7, 8, 80, -3].map(calm), ["Pondering…", "Pondering…", "Mulling it over…", "Pondering…", "Pondering…"]);
        assert_eq!([thinking(true, None), thinking(true, Some(9)), thinking(false, None)], ["Thinking", "Thinking", "Thought"]);
        assert_eq!([0, 2_810, 65_000].map(|ms| thinking(false, Some(ms))), ["Thought for 1 s", "Thought for 3 s", "Thought for 1 min"]);
        let end = |at: &str, seconds| ended(&Ended { at: at.into(), seconds }, "2026-01-31");
        assert_eq!([end("2026-01-31 14:05", Some(250)), end("2026-01-30 14:05", None), end("", Some(6))], ["14:05 · 4 min", "30 Jan, 14:05", "6 s"]);
        assert_eq!(["shop", "me/shop", "me/shop"], ["local/shop", "github.com/me/shop", "me/shop"].map(project));
    }
}
