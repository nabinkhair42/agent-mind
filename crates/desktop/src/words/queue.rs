//! What the box and its tray say about follow-ups.

use super::time::clock;
use super::{asks, computer, folder, program, shown_path, speaker, there, who};
use crate::app::{
    ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, Blocked, CLAUDE_SILENT, Followup, Given, REFUSED, Way,
    no_answer, unsure,
};
use crate::graph::{Agent, Kind, Paused, Permission, Removed, Rights, Session, State};

/// Why a finished session takes no follow-up.
fn closed(session: &Session) -> String {
    let who = program(session);
    let there = there(session);
    let here = session.computer.is_none();
    match session.agent {
        _ if session.removed == Some(Removed::Nothing) => {
            "Its worktree was removed, and its branch is gone too. It cannot go on.".into()
        }
        _ if session.blocked.is_some() => session.blocked.clone().unwrap_or_default(),
        // Each keeps some of its sessions to itself.
        Some(Agent::Cursor) if here => {
            "Only Cursor sessions that began in AgentMind go on here, with its cursor-agent command.".into()
        }
        Some(Agent::Antigravity) if here => {
            "Only sessions of Antigravity's agy command go on here. Type it in Antigravity.".into()
        }
        Some(Agent::Kiro) if here => {
            "Only sessions of Kiro 3 go on here, with its kiro-cli command. Type it in Kiro.".into()
        }
        Some(Agent::Grok) if here => {
            "Its grok command is not on this device, so this session cannot go on here.".into()
        }
        Some(Agent::Copilot) if here => {
            "Its copilot command is not on this device, so this session cannot go on here.".into()
        }
        Some(Agent::Copilot) => format!(
            "Open it in VS Code first. GitHub Copilot takes follow-ups only while the session is open in VS Code{there}."
        ),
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

/// Where the person can stop what cannot be stopped from here.
pub fn stop_there(session: &Session) -> String {
    format!("Stop it in {}{}", program(session), there(session))
}

/// Who asks, and for what: "Claude wants to run this on Studio".
pub fn wants(asked: &Permission, session: &Session) -> String {
    let (name, there) = (session.agent.map_or("The agent", |agent| speaker(Some(agent))), there(session));
    let about = shown_path(&asked.about);
    match asked.kind {
        _ if asked.plan() => format!("{name} made a plan{there}"),
        _ if asked.question => format!("{name} waits for your answer{there}"),
        Kind::Ran => format!("{name} wants to run this{there}"),
        Kind::Changed => format!("{name} wants to change {about}{there}"),
        Kind::Read => format!("{name} wants to read {about}{there}"),
        Kind::Searched => format!("{name} wants to search for {about}{there}"),
        _ => format!("{name} wants to use {about}{there}"),
    }
}

/// What will happen to a follow-up, or why it cannot be sent.
pub fn sending(session: &Session) -> Result<Option<String>, String> {
    let who = who(session);
    // Whether it is open or not, here or there.
    if session.agent == Some(Agent::Cline) {
        return Err(format!("Go on with this session in Cline{}.", there(session)));
    }
    Ok(Some(match (session.state, &session.blocked) {
        (State::Finished, _) if session.needs_app => {
            "It goes on in VS Code. Your follow-up waits until VS Code is open.".into()
        }
        (State::Finished, _) if session.goes_on => {
            let place = folder(session).map_or(String::new(), |name| format!(" in {name}"));
            let may = session
                .rights
                .map_or(String::new(), |may| format!(" {}, as before. What needs more is refused.", rights(may)));
            format!("Closed. Your follow-up starts it again{place}.{may}")
        }
        (State::Finished, _) => return Err(closed(session)),
        (_, Some(why)) if let Some((until, _)) = lacks(session) => {
            let change = if why == ADD_ON_MISSING {
                " Adding it changes your Claude Code settings, and you can remove it in Settings."
            } else {
                ""
            };
            format!("{why}{change} Your follow-up waits {until}.")
        }
        (_, Some(why)) if why == ADD_ON_MISSING => {
            return Err(format!(
                "The add-on is missing on {}. It can be added to Claude Code there.",
                computer(session).unwrap_or("that device")
            ));
        }
        (_, Some(why)) => return Err(why.clone()),
        (State::Elsewhere, _) => format!(
            "{} is offline. Your follow-up waits here for up to 7 days, until AgentMind and the session are open there.",
            computer(session).unwrap_or("Its device")
        ),
        _ if session.attach.is_some() => {
            format!("{}. It runs in the background, and only a terminal shows it.", asks(session).unwrap_or_default())
        }
        _ if session.needs_you.is_some() => {
            format!("{}. Answer it in {}{}.", asks(session).unwrap_or_default(), program(session), there(session))
        }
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
    /// Opens the session in the terminal of the app.
    Attach,
    /// Brings the worktree of the session back.
    Restore,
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
    if session.removed == Some(Removed::Branch) {
        return Some(Notice {
            short: "Its worktree was removed".into(),
            whole: "Its worktree was removed. The branch is still there, so it can come back, without what was not committed."
                .into(),
            step: Some(Step::Restore),
        });
    }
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
        // What it asks stands beside the title, and the name of another device right before.
        _ if session.needs_you.is_some() && session.computer.is_some() => ("Answer it there".into(), None),
        _ if session.attach.is_some() => ("Waits for you".into(), Some(Step::Attach)),
        _ if session.needs_you.is_some() => (format!("Answer it in {}", program(session)), None),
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
        let short = if session.blocked.as_deref() == Some(CLAUDE_SILENT) {
            "Waits for Claude Code"
        } else {
            "Waits for the add-on"
        };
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
        Paused::Stopped
            if session.state != State::Finished && matches!(session.agent, Some(Agent::Claude | Agent::Codex)) =>
        {
            let whole = format!("You stopped {}. Write in the session once, then this is sent.", program(session));
            return Notice {
                short: "Write in the session once".into(),
                whole,
                step: session.folder.is_some().then_some(Step::OpenIn),
            };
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
        Some(Blocked::WarningFirst) => "Accept its warning in Claude Code first".into(),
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
        (None, Some((name, Way::There))) => {
            format!("{name} has it. {who} gets it there when the session is open and free")
        }
    };
    // A secret never goes to another computer.
    if followup.hidden && followup.to.is_some() {
        format!("{says}. The secret in it is left out for {who}")
    } else {
        says
    }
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
pub(super) fn held_back(session: &Session, queue: &[Followup], today: &str) -> Option<(&'static str, String)> {
    let waiting = queue.iter().filter(|f| f.failed.is_none()).count();
    if session.state == State::Finished && !session.goes_on && waiting > 0 {
        let brief = format!(
            "{} until the session is open again",
            if waiting == 1 { "1 follow-up waits".into() } else { format!("{waiting} follow-ups wait") }
        );
        let what = computer(session).map_or("Open it, or remove what stands above.".into(), |name| {
            format!("Open it on {name}, or remove there what is no longer needed.")
        });
        return Some(("Waits until it is open", format!("{brief}. {what}")));
    }
    let mut here = queue.iter().filter(|f| f.failed.is_none() && matches!(f.to, Some((_, Way::Here))));
    let first = here.next().filter(|_| session.state == State::Elsewhere)?;
    let (name, count) = (&first.to.as_ref()?.0, 1 + here.count());
    let (begin, which) = if count == 1 { ("Waits".into(), "") } else { (format!("{count} wait"), "the first ") };
    let until = first.until.as_ref().map_or(String::new(), |at| format!(", {which}until {}", clock(at, today)));
    let whole = format!(
        "{begin} for {name} to come online{until}. AgentMind sends by itself when it is open there. What waited for 7 days fails, and can be sent again."
    );
    Some(("Waits until it is online", whole))
}

/// Why a waiting follow-up cannot be edited, and whether it can still be removed.
pub fn fixed(followup: &Followup) -> Option<(String, bool)> {
    match (&followup.to, &followup.from) {
        _ if followup.editable || followup.failed.is_some() => None,
        (Some((name, Way::Leaving)), _) => {
            Some((format!("It may have reached {name} already, so it is too late to edit or remove it."), false))
        }
        (Some((name, Way::There)), _) => Some((format!("{name} has it, so it can only be removed there."), false)),
        _ if followup.given.is_some() => {
            Some(("Its agent has it already, so it is too late to edit or remove it.".into(), false))
        }
        // For a moment, and then it is gone.
        _ if followup.sending => None,
        // Without a reason a missing pencil looks like a fault.
        (_, Some(name)) => Some((format!("{name} wrote it, so you can remove it but not edit it."), true)),
        _ => Some(("It holds a hidden secret, which editing would lose. You can remove it.".into(), true)),
    }
}

/// Why the engine did not do something, without the words of its database.
pub fn plainly(why: &str) -> String {
    if why.contains("database is locked") {
        "AgentMind is still busy with something else. Try again in a moment.".into()
    } else {
        why.into()
    }
}

/// Why a follow-up was not delivered, as sentences. An agent's own words often begin with its command and end without a stop.
pub fn refusal(why: &str) -> String {
    let mut rest = why.trim().chars();
    let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
    let stop = if why.trim_end().ends_with(['.', '!', '?']) || first.is_empty() { "" } else { "." };
    let begin = if unsure(why) || no_answer(why) { "" } else { "Not delivered. " };
    format!("{begin}{first}{}{stop}", rest.as_str()).trim_end().into()
}
