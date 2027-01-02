use super::time::clock;
use super::{answer_there, asks, computer, folder, place, program, shown_path, speaker, there, who};
use crate::app::{
    ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, Blocked, CLAUDE_SILENT, Choice, Followup, Given, Mode,
    Modes, OLD_CODEX, REFUSED, Way, known_version, no_answer, unsure,
};
use crate::graph::{Agent, Coming, Kind, Paused, Permission, Removed, Rights, Session, State};
use crate::keeper::{self, Able, Can, Turn, takes_nothing};
use crate::receiver::is_sure;
use crate::task::joins;
use agentmind_engine::models;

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

/// Only for an open session. Text is taken all the same, because it goes in when the session is closed.
pub fn lacks(session: &Session) -> Option<(&'static str, Option<Step>)> {
    let waits =
        !session.is_closed() && !session.comes() && session.state != State::Elsewhere && can(session).send.yes();
    let why = session.blocked.as_deref().filter(|_| waits)?;
    Some(match why {
        ADD_ON_MISSING => ("until the add-on is there or the session is closed", Some(Step::AddOn(AddOn::Add))),
        ADD_ON_OFF => ("until the add-on is on or the session is closed", Some(Step::AddOn(AddOn::SwitchOn))),
        ADD_ON_RELOAD | ADD_ON_STARTING => ("until the add-on has started or the session is closed", None),
        CLAUDE_SILENT => ("until Claude Code answers", None),
        why if why.ends_with(OLD_CODEX) => ("until Codex is updated or the session is closed there", come(session)),
        _ => return None,
    })
}

/// The sign and the name of a mode. That it can write is what one expects.
pub fn may(rights: Rights) -> Option<(&'static str, &'static str)> {
    match rights {
        Rights::Read => Some(("read-only", "Read only")),
        Rights::Write => None,
        Rights::Full => Some(("full-access", "Full access")),
    }
}

/// Nobody can answer it when it asks for more.
fn rights(rights: Rights) -> &'static str {
    match rights {
        Rights::Read => "It can only read files, and what needs more is refused",
        Rights::Write => "It can write in this folder, and what needs more is refused",
        Rights::Full => "It has full access to this device",
    }
}

/// Without the name of a turn, which only the page of the session has.
fn can(session: &Session) -> Can {
    keeper::can(session, Turn::Open)
}

/// While another program has it open and it can go on here once that lets go.
fn come(session: &Session) -> Option<Step> {
    can(session).come.yes().then_some(Step::Come)
}

/// Who has to be closed first.
pub fn close_there(session: &Session) -> String {
    let place = if session.in_app { "Claude's app" } else { speaker(session.agent) };
    format!("Close it in {place}{} to go on here", there(session))
}

/// Why a message did not go into the session, when that is because of the program that has it open. `why` can name the account
/// that it is for.
pub fn elsewhere(why: &str, session: &Session) -> Option<String> {
    let first = why.strip_suffix(&Blocked::OpenElsewhere.to_string())?;
    let first = if session.computer.is_some() { "" } else { first }; // There it is the name of the device.
    let on = match computer(session) {
        Some(name) => name.into(),
        None if cfg!(target_os = "macos") => "this Mac".to_string(),
        None => "this device".into(),
    };
    Some(format!("{first}Open in {} on {on}", if session.in_app { "Claude's app" } else { place(session) }))
}

/// Whether the program that has it open takes what the person writes here.
pub fn goes_there(session: &Session) -> bool {
    session.is_open() && !session.ours && session.blocked.is_none()
}

fn comes(session: &Session) -> Notice {
    let how = match session.agent {
        Some(Agent::Claude) => {
            " In a terminal, leave Claude Code. In Claude's app, quit the app if closing the session is not enough."
        }
        Some(Agent::Codex) => " In the Codex app, quit the app if closing the session is not enough.",
        Some(Agent::Antigravity) => {
            " Antigravity does not say whether an editor has it open too, so close it there as well."
        }
        _ => "",
    };
    let short = close_there(session);
    let whole = format!("{short}. What you write or choose waits.{how}");
    Notice { short, whole, step: Some(Step::Stay) }
}

pub fn stop_there(session: &Session) -> String {
    format!("Stop it in {}{}", place(session), there(session))
}

/// Why, or else where the person can stop it.
pub fn still(session: &Session) -> Option<String> {
    let why = session.still.as_ref()?.trim_start_matches(STILL).trim();
    // Some reasons say already what to do.
    let says = ["there.", "yourself."].iter().any(|end| why.ends_with(end));
    let there = if says { String::new() } else { format!("{}.", stop_there(session)) };
    Some([STILL, &plainly(why), &there].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" "))
}

const STILL: &str = "It is still working.";

/// "Claude wants to run this on Studio".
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

/// Above what the agent's own check stopped.
pub fn blocked(session: &Session) -> String {
    let check = if session.agent == Some(Agent::Claude) {
        "Auto mode".into()
    } else {
        format!("The review of {}", program(session))
    };
    format!("{check} blocked this{}", there(session))
}

/// Below it. `open` says that it can be allowed from here.
pub fn about_blocked(session: &Session, open: bool) -> &'static str {
    match session.agent {
        Some(Agent::Claude) if open && !session.ours && session.state == State::NeedsYou => {
            "This may not arrive while Claude shows its own card. With “Continue here” it does."
        }
        Some(Agent::Claude) if open => "Auto mode checks it again and can still say no.",
        Some(Agent::Claude) => "You can allow it only where the session runs.",
        Some(Agent::Codex) if session.ours => "You can’t override this review in AgentMind.",
        _ => "You can allow it only in the terminal of Codex, with /approve.",
    }
}

pub fn sending(session: &Session) -> Result<Option<String>, String> {
    let who = who(session);
    match can(session).send {
        Able::Yes => {}
        Able::No(why) => return Err(why),
        Able::There if session.is_closed() && !takes_nothing(session) => {
            return Err(format!("Open it in {}{} to send a follow-up.", program(session), there(session)));
        }
        Able::There => {
            return Err(format!(
                "Go on with this session in {}{}, or continue in another agent.",
                program(session),
                there(session)
            ));
        }
    }
    Ok(Some(match (session.state, &session.blocked) {
        _ if session.comes() => format!("{}. Your follow-up waits until then.", close_there(session)),
        _ if session.is_closed() && session.needs_app => {
            "It goes on in VS Code. Your follow-up waits until VS Code is open.".into()
        }
        _ if session.is_closed() => {
            let place = folder(session).map_or(String::new(), |name| format!(" in {name}"));
            let may = session.rights.map_or(String::new(), |may| format!(" {}.", rights(may)));
            format!("Your follow-up starts it again{place}.{may}")
        }
        (_, Some(why)) if let Some((until, _)) = lacks(session) => {
            let change = if why == ADD_ON_MISSING { " Adding it changes your Claude Code settings." } else { "" };
            format!("{why}{change} Your follow-up waits {until}.")
        }
        (State::Elsewhere, _) => format!(
            "{} is offline. Your follow-up waits here for up to 7 days, until AgentMind and the session are open there.",
            computer(session).unwrap_or("Its device")
        ),
        _ if session.attach.is_some() => {
            format!("{}. It runs in the background, and only a terminal shows it.", asks(session).unwrap_or_default())
        }
        (State::NeedsYou, _) if session.ours => "Your follow-up waits while the agent needs you.".into(),
        (State::NeedsYou, _) => {
            format!("{}. {}", asks(session).unwrap_or_default(), answer_there(session))
        }
        (State::Starting | State::Working | State::Stopping, _) => {
            format!("{who} works. Your follow-up waits until it is done.")
        }
        _ if session.agents_working > 0 => format!("{who} waits for its agents. Your follow-up waits too."),
        (State::Ready | State::Limit | State::Failed | State::Closed, _) => return Ok(None),
        (State::Looking, _) => "AgentMind looks for this session. Your follow-up waits until it is found.".into(),
        (State::Unknown, _) => format!("{who} does not answer. Your follow-up waits until it does."),
    }))
}

/// The same where Enter sends into the running turn.
pub fn joins_now(session: &Session) -> Option<String> {
    can(session).now.yes().then(|| format!("{} reads your follow-up after this step.", who(session)))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Continue,
    /// Goes on in AgentMind once the program that has it open lets go of it.
    Come,
    /// Takes that back, or the reason why it did not.
    Stay,
    AddOn(AddOn),
    /// The same update as Settings > Providers, for the agent of this session. Where only a terminal can run it, the
    /// button copies the command.
    Update,
    OpenIn,
    OpenCode,
    Attach,
    Restore,
    /// Takes back what is chosen for the next message.
    OwnModel,
    OwnMode,
    Stop,
    /// Asks the chosen agent again whether it can start.
    Ask,
    SignIn,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Notice {
    pub short: String,
    pub whole: String,
    pub step: Option<Step>,
}

/// Only what the person can do something about. That a session is closed or offline is said by the header, and what a
/// message waits for once it waits, see `held`.
pub fn notice(session: &Session) -> Option<Notice> {
    if session.removed == Some(Removed::Branch) {
        return Some(Notice {
            short: "Its worktree was removed".into(),
            whole: "Its worktree was removed. The branch is still there, so it can come back, without what was not committed."
                .into(),
            step: Some(Step::Restore),
        });
    }
    match &session.coming {
        Some(Coming::Waits) => return Some(comes(session)),
        Some(Coming::Failed(why)) => {
            let whole = format!("It could not go on here. {why}");
            return Some(Notice { short: "It could not go on here".into(), whole, step: Some(Step::Stay) });
        }
        None => {}
    }
    if session.still.is_some() && come(session).is_some() {
        let why = still(session)?;
        return Some(Notice { short: why.clone(), whole: why, step: come(session) });
    }
    let whole = sending(session).ok()??;
    let (short, step) = match session.state {
        _ if let Some((_, step)) = lacks(session) => {
            let step = step?;
            let short = match step {
                Step::AddOn(AddOn::Add) => "Needs the add-on",
                Step::AddOn(_) => "The add-on is off",
                _ => "Update Codex, or close it there",
            };
            (short.into(), Some(step))
        }
        _ if session.is_closed() && session.needs_app => ("Needs VS Code".into(), Some(Step::OpenCode)),
        _ if session.is_closed() => return None,
        State::NeedsYou if session.attach.is_some() && session.computer.is_none() => {
            ("Waits for you".into(), Some(Step::Attach))
        }
        // The tray hides this line when the card has answers.
        State::NeedsYou if session.ours => {
            return Some(Notice {
                short: "You can’t answer this question here".into(),
                whole: "Only AgentMind has this session. Stop the turn to end the wait.".into(),
                step: can(session).stop.yes().then_some(Step::Stop),
            });
        }
        // What it asks stands beside the title.
        State::NeedsYou => (format!("Answer it in {}{}", place(session), there(session)), come(session)),
        _ => return None,
    };
    Some(Notice { short, whole, step })
}

/// Who still works on a chat. In the same folder nobody else begins meanwhile.
pub fn at_work(session: &Session) -> Option<&'static str> {
    let works = |session: &Session| (session.works() || session.agents_working > 0).then(|| who(session));
    works(session).or_else(|| works(&*session.earlier_one()?))
}

/// `name` is the agent that was chosen, or the account of it. `here` is that it is on this device, where the person can sign in.
pub fn signed_out(name: &str, here: bool) -> Notice {
    let short = format!("{name} is not signed in");
    let more = if here { "Sign in, or choose another one. Your text stays here." } else { "Sign in at its device." };
    Notice { whole: format!("{short}. {more}"), short, step: Some(if here { Step::SignIn } else { Step::Ask }) }
}

/// It goes on by itself once the device is back.
pub fn away(computer: &str) -> Notice {
    let short = format!("{computer} is offline");
    Notice { whole: format!("{short}. Your text stays here until AgentMind is open there."), short, step: None }
}

pub fn cannot_start(name: &str, why: &str, here: bool) -> Notice {
    if why.contains("not signed in") {
        return Notice { whole: format!("{name} cannot start. {why}"), ..signed_out(name, here) };
    }
    let short = if is_sure(why) { format!("{name} cannot start") } else { format!("{name} may not be able to start") };
    Notice { whole: format!("{short}. {}", plainly(why)), short, step: Some(Step::Ask) }
}

/// What the person has to know before `next` goes on with a session: when it can, what it gets, and what happens to the
/// follow-ups that are `waiting`. `account` is the name of another account of the same agent, with its address, and whether it
/// `App::goes_whole`. `lacks` is what `App::lacks_instructions` said.
pub fn before_next(
    session: &Session,
    next: &str,
    account: Option<(&str, bool)>,
    lacks: bool,
    waiting: usize,
) -> Option<Notice> {
    if let Some(who) = at_work(session) {
        return Some(Notice {
            short: format!("{next} can start when {who} is done"),
            whole: format!("{next} can start when {who} is done or stopped. Your text stays here."),
            step: can(session).stop.yes().then_some(Step::Stop),
        });
    }
    let without = session.agent.filter(|_| lacks).map(super::no_instructions);
    let short = account.map(|(name, whole)| {
        let what = if whole { "the whole conversation" } else { "a summary" };
        format!("{name} gets {what}{}", if without.is_some() { ", without your instructions" } else { "" })
    });
    let whole = account.map(|(name, whole)| super::other_account(name, whole)).into_iter().chain(without);
    let waits = (waiting > 0).then(|| {
        if account.is_some_and(|(_, whole)| whole) {
            return (None, format!("What waits here goes to {next} before your message."));
        }
        let what = super::count(waiting, "follow-up");
        let own = session.account.as_ref().filter(|_| account.is_some()).map_or(who(session), |login| &login.name);
        let stay = if waiting == 1 { "stays" } else { "stay" };
        (
            Some(format!("{what} {stay} with {own}")),
            format!("What waits here is not for {next}. {own} gets it when the old session goes on. Remove it if nobody needs it."),
        )
    });
    let (more, all) = waits.unzip();
    let short = short.into_iter().chain(more.flatten()).collect::<Vec<_>>().join(". ");
    (!short.is_empty()).then(|| Notice { short, whole: whole.chain(all).collect::<Vec<_>>().join(" "), step: None })
}

/// When a model holds that is chosen now, as the last line of its menu. Only while a turn runs, because else it is always
/// the next message. `ours` is a session that AgentMind runs.
pub fn model_holds(session: &Session, ours: bool) -> Option<&'static str> {
    let chosen = Choice { model: Some(String::new()), ..Choice::default() };
    session.works().then(|| match can(session).now.yes() && joins(session, &chosen, None) {
        true if ours || session.agent == Some(Agent::OpenCode) => "Holds from the next step on",
        // The add-on gets it with a message.
        true => "Holds from the next step on, with your next message",
        false => NEXT,
    })
}

pub fn mode_holds(session: &Session, modes: &Modes) -> Option<String> {
    // Only Claude Code takes the last one in a turn too.
    let free = modes.all.last().filter(|mode| mode.is_unchecked() && session.agent != Some(Agent::Claude));
    session.works().then(|| match free {
        _ if !modes.at_once => NEXT.into(),
        _ if modes.for_turn => "Holds at once, for this turn and your next message".into(),
        Some(free) => format!("Holds at once, and {} from your next message on", free.name),
        None => "Holds at once".into(),
    })
}

/// Why the turn that runs is still in the mode `now`, although the person chose `next`.
pub fn stays_in(now: &Mode, next: &Mode, modes: &Modes) -> Notice {
    let (now, next) = (&now.name, &next.name);
    let why = match modes.missed.trim().trim_end_matches('.') {
        "" if modes.for_turn => format!("Another session's message began this turn, so it stays in {now}"),
        "" => format!("This turn stays in {now}"),
        missed => missed.into(),
    };
    let or = if modes.for_turn { ", or at once when you choose it again" } else { "" };
    Notice { short: brief(&why), whole: format!("{why}. {next} holds from your next message on{or}"), step: None }
}

const NEXT: &str = "Holds from your next message on";

/// In place of whose work it waits for: a follow-up that `changes` something cannot go into the running turn. `modes` are
/// those of the session, for their names.
pub fn starts_with(changes: &Choice, modes: &[Mode], session: &Session) -> Notice {
    let mode = changes.mode.as_ref().map(|id| {
        modes.iter().find(|mode| mode.id == *id).map_or("another mode".to_string(), |mode| mode.name.clone())
    });
    let others = [changes.model.as_deref().map(models::name), changes.effort.as_deref().map(super::effort)];
    let what = mode.into_iter().chain(others.into_iter().flatten()).collect::<Vec<_>>().join(" · ");
    let short = format!("Starts with {what}");
    Notice {
        whole: format!("{short} when {} is done. The running turn keeps its own", who(session)),
        short,
        step: None,
    }
}

/// A failed one says itself what happened.
pub fn held(session: &Session, queue: &[Followup], today: &str) -> Option<Notice> {
    queue.iter().find(|f| f.failed.is_none() && !f.sending)?;
    if notice(session).is_some() {
        return None; // It says so, and has the button.
    }
    let say = |short: &str, whole: String, step| Some(Notice { short: short.into(), whole, step });
    if lacks(session).is_some() {
        let short = match session.blocked.as_deref() {
            Some(CLAUDE_SILENT) => "Waits for Claude Code",
            Some(why) if why.ends_with(OLD_CODEX) => "Waits for a newer Codex",
            _ => "Waits for the add-on",
        };
        return say(short, sending(session).ok()??, come(session));
    }
    if let Some(paused) = &session.paused
        // Nothing goes on there before the session is open again.
        && (!session.is_closed() || session.goes_on)
    {
        return Some(stopped(session, paused, today));
    }
    // A session whose agents work for an hour is busy all that time, and that has to be seen.
    if let Some(short) = busy(session) {
        return say(&short, holds(session), None);
    }
    let (short, whole) = held_back(session, queue, today)?;
    say(short, whole, None)
}

/// Whose work a message waits for.
fn busy(session: &Session) -> Option<String> {
    let who = who(session);
    let agents = (session.agents_working > 0).then(|| super::count(session.agents_working, "agent"));
    match (session.state, agents) {
        (State::Starting | State::Working | State::Stopping, None) => Some(format!("Waits until {who} is done")),
        (State::Starting | State::Working | State::Stopping, Some(agents)) => {
            Some(format!("Waits until {who} and its {agents} are done"))
        }
        (State::Ready, Some(agents)) => Some(format!("Waits until the {agents} of {who} are done")),
        _ => None,
    }
}

/// Whether a message waits only because the agent works: nothing else holds it back, so Send now has no other reason to refuse.
pub fn waits_on_work(session: &Session) -> bool {
    notice(session).is_none()
        && lacks(session).is_none()
        && !session.paused.as_ref().is_some_and(|_| !session.is_closed() || session.goes_on)
        && busy(session).is_some()
}

/// Whether new words of the person go to the agent now, and into no turn that runs. They end a pause, but not one for
/// credit.
pub fn goes_at_once(session: &Session) -> bool {
    matches!(session.state, State::Ready | State::Failed | State::Closed)
        && (!session.is_closed() || session.goes_on)
        && session.queued == 0
        && !session.comes()
        && busy(session).is_none()
        && lacks(session).is_none()
}

/// Why the queue of a session waits although nothing runs there, and what ends that.
fn stopped(session: &Session, paused: &Paused, today: &str) -> Notice {
    let who = who(session);
    let go_on = can(session).go_on.yes().then_some(Step::Continue);
    let (short, step) = match paused {
        Paused::Stopped if computer(session).is_some() => (format!("{who} was stopped there"), None),
        // Some take nothing in an open session before the person writes there.
        Paused::Stopped if go_on.is_none() => {
            let whole = format!("You stopped {}. Write in the session once, then this is sent.", program(session));
            return Notice {
                short: "Write in the session once".into(),
                whole,
                step: come(session).or(session.folder.is_some().then_some(Step::OpenIn)),
            };
        }
        Paused::Stopped => (format!("You stopped {who}"), go_on),
        Paused::Error => (format!("{who} stopped with an error"), go_on),
        // Another account of the agent can have credit sooner, and only the person knows.
        Paused::Credit { until: Some(at) } => (format!("Out of credit until {}", clock(at, today)), go_on),
        Paused::Credit { until: None } => (format!("{who} is out of credit"), go_on),
    };
    Notice { whole: short.clone(), short, step }
}

pub fn brief(why: &str) -> String {
    match Blocked::named(why) {
        Some(Blocked::UpdateClaude) => "Update Claude Code first".into(),
        Some(Blocked::UpdateCodex) => match known_version(Agent::Codex) {
            Some(version) => format!("Codex {version} is too old for this. Update it, then send again."),
            None => "Update Codex first".into(),
        },
        Some(Blocked::FolderGone) => "Its folder is gone".into(),
        Some(Blocked::TranscriptGone) => "Claude Code no longer has it".into(),
        Some(Blocked::FolderNotTrusted) => "Its folder is not trusted yet".into(),
        Some(Blocked::OpenElsewhere) => "It is open somewhere else".into(),
        Some(Blocked::BackgroundOff) => "Claude Code's list of sessions is off".into(),
        Some(Blocked::OtherThoughts) => "This account cannot go on with it".into(),
        Some(Blocked::OtherRights) => "Open it in Claude Code".into(),
        _ if why == REFUSED => "Only possible at that device".into(),
        _ => why.split_once(". ").map_or(why.trim_end_matches('.'), |(first, _)| first).into(),
    }
}

/// What the person says yes to in "Trust folder".
pub fn trusting(folder: &std::path::Path) -> String {
    let folder = shown_path(&folder.to_string_lossy());
    format!("Claude Code can then run what the settings of the project in {folder} hold: hooks, servers and commands.")
}

/// Only the device of the folder takes the yes. `then` is what the person does after it.
pub fn trust_there(why: &str, device: &str, then: &str) -> Option<String> {
    why.ends_with(&Blocked::FolderNotTrusted.to_string()).then(|| {
        format!("Claude Code does not trust this folder on {device} yet. Trust it in AgentMind there, then {then}.")
    })
}

/// What becomes of a message that goes into the turn that runs: on the button that sends one now, and on the line of one
/// that another agent session already sent (issue 118).
pub const READS_IT: &str = "The agent reads it after this step";

pub fn waits(followup: &Followup, session: &Session, today: &str) -> String {
    let (who, online) = (who(session), session.state != State::Elsewhere);
    let says = match (followup.given, &followup.to) {
        (Some(Given::NotStarted), _) => format!("{who} has it and has not started yet"),
        (Some(Given::Now), _) => format!("{who} reads it after this step"),
        (None, None) => holds(session),
        (None, Some((name, Way::There))) if online && session.foreign && session.state == State::Working => {
            format!("{}. {name} has an older AgentMind, so it cannot go in earlier", holds(session))
        }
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

fn holds(session: &Session) -> String {
    let who = who(session);
    match session.state {
        _ if let Some((until, _)) = lacks(session) => format!("Waits {until}"),
        _ if session.comes() => format!("Waits until you close it in {}{}", speaker(session.agent), there(session)),
        _ if session.is_closed() && session.needs_app => "Waits until VS Code is open".into(),
        _ if session.is_closed() && !session.goes_on => "Waits until the session is open again".into(),
        State::Looking => "Waits until AgentMind has found the session".into(),
        State::Unknown => format!("Waits until {who} answers AgentMind"),
        State::NeedsYou => format!("Waits until you answer {who}"),
        _ if session.paused.is_some() => format!("Waits because {who} stopped"),
        State::Working
            if let Able::No(why) = can(session).now
                && !why.is_empty() =>
        {
            format!("{why}, so it waits until {who} is done")
        }
        _ => busy(session).unwrap_or_else(|| format!("Waits until {who} takes it")),
    }
}

pub(super) fn held_back(session: &Session, queue: &[Followup], today: &str) -> Option<(&'static str, String)> {
    let waiting = queue.iter().filter(|f| f.failed.is_none()).count();
    if session.is_closed() && !session.goes_on && waiting > 0 {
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
    let whole =
        format!("{begin} for {name} to come online{until}. What waited for 7 days fails, and can be sent again.");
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

/// Without the words of the engine's database.
pub fn plainly(why: &str) -> String {
    if why.contains("database is locked") {
        "AgentMind is still busy with something else. Try again in a moment.".into()
    } else {
        why.into()
    }
}

/// An agent's own words often begin with its command and end without a stop.
pub fn refusal(why: &str) -> String {
    let mut rest = why.trim().chars();
    let first: String = rest.next().into_iter().flat_map(char::to_uppercase).collect();
    let stop = if why.trim_end().ends_with(['.', '!', '?']) || first.is_empty() { "" } else { "." };
    let begin = if unsure(why) || no_answer(why) { "" } else { "Not delivered. " };
    format!("{begin}{first}{}{stop}", rest.as_str()).trim_end().into()
}
