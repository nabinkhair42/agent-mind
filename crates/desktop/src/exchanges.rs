//! The words of the tab Talks: what two agent sessions say to each other about one question or one piece of work.

use crate::app::{Exchange, Party, Said, Talk};
use crate::graph::{Session, Waits};
use crate::talk::{self, Verb};
use crate::words;
use std::cmp::Reverse;
use std::sync::Arc;

/// The words of a task, the same in Talks, the session panel and the sidebar. The graph says "Waiting", "Taken",
/// "Working", "Needs its person", "Answered", "Stopped", "Failed", "Refused" and "Removed".
pub const WAITING: &str = "Waits";
pub const WORKING: &str = "Works";
pub const ASKS: &str = "Needs you";
pub const ANSWERED: &str = "Answered";
pub const DONE: &str = "Done";
pub const FAILED: &str = "Failed";

/// `session` began it.
pub fn is_mine(one: &Exchange, session: &Session) -> bool {
    session.is(&one.began.session)
}

pub fn other<'a>(one: &'a Exchange, session: &Session) -> &'a Party {
    if is_mine(one, session) { &one.other } else { &one.began }
}

/// The other session as the window knows it, with the name that it has here.
pub fn known(sessions: &[Arc<Session>], party: &Party) -> Option<Arc<Session>> {
    sessions.iter().find(|session| session.is(&party.session)).cloned()
}

/// The name of the other session follows.
pub fn began(one: &Exchange, session: &Session) -> &'static str {
    match (one.question, is_mine(one, session)) {
        (true, true) => "Asked",
        (true, false) => "Asked by",
        (false, true) => "Work for",
        (false, false) => "Work from",
    }
}

pub fn state(one: &Exchange) -> &str {
    match one.state.as_str() {
        "Waiting" | "Taken" if one.question && one.closed => "Stopped",
        "Waiting" | "Taken" => WAITING,
        "Working" => WORKING,
        "Needs its person" => ASKS,
        ANSWERED if !one.question => DONE,
        // `why` says which: its person stopped it, it was refused or removed.
        "Stopped" | "Refused" | "Removed" if !one.question => FAILED,
        state => state,
    }
}

/// Something can still come by itself.
pub fn goes_on(one: &Exchange) -> bool {
    matches!(state(one), WAITING | WORKING | ASKS)
}

/// More about the state, as a whole sentence.
pub fn why(one: &Exchange) -> String {
    let why = match one.state.as_str() {
        _ if one.closed => "You ended it, so neither session can write in it any more.",
        "Taken" if one.question => "Its agent has read the question and has not answered yet.",
        "Unanswered" => "No answer came within a day.",
        "Refused" if one.why.is_empty() => "That session takes no messages of other agents.",
        _ => &one.why,
    };
    let mut letters = why.chars();
    let whole = letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect());
    if whole.is_empty() || whole.ends_with(['.', '?', '!']) { whole } else { whole + "." }
}

/// In one line: what was said last, or why nothing will be.
pub fn last(one: &Exchange) -> String {
    if matches!(state(one), FAILED | "Refused") && !one.why.is_empty() {
        return why(one);
    }
    let done = one.done.as_ref().map(|done| &done.said).filter(|said| !said.is_empty());
    let said = || one.said.iter().rev().filter(|said| !said.end).map(|said| &said.words).find(|said| !said.is_empty());
    done.or_else(said).map_or(String::new(), |said| {
        words(said).take(60).collect::<Vec<_>>().join(" ").replace("**", "").replace('`', "")
    })
}

/// The work that `session` gave others, one for each other session with how many went to it: what needs its person
/// first, then what goes on, then what is over, each the latest first. A session stands with the first of its own.
pub fn tasks<'a>(all: &'a [Exchange], session: &Session) -> Vec<(&'a Exchange, usize)> {
    let mut mine: Vec<_> = all.iter().filter(|one| !one.question && is_mine(one, session)).collect();
    let rank = |one: &Exchange| match state(one) {
        ASKS => 0,
        _ if goes_on(one) => 1,
        _ => 2,
    };
    mine.sort_by_key(|one| (rank(one), Reverse(one.last_at)));
    let mut each: Vec<(&Exchange, usize)> = Vec::new();
    for one in mine {
        match each.iter_mut().find(|(first, _)| first.other.session == one.other.session) {
            Some((_, count)) => *count += 1,
            None => each.push((one, 1)),
        }
    }
    each
}

/// Those that go on first, then the latest.
pub fn arrange(mut all: Vec<Exchange>) -> Vec<Exchange> {
    all.sort_by_key(|one| (!goes_on(one), Reverse(one.last_at)));
    // Two sessions of one chat can both have a part in it.
    let mut seen = std::collections::HashSet::new();
    all.retain(|one| seen.insert(one.key.clone()));
    all
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
}

/// `said` is how a step shows it: in one line, perhaps cut, and without the quote that would end its text.
fn is_same(words_of: &str, said: &str) -> bool {
    let (said, cut) = said.trim_end().strip_suffix('…').map_or((said, false), |said| (said, true));
    let letters = |text: &str| -> String { words(text).collect::<Vec<_>>().join(" ").replace('\'', "’") };
    // Only as much as can fit, because this runs while the window draws.
    let (whole, said) = (letters(crate::app::clip(words_of, said.len() + 200).trim_end_matches('…')), letters(said));
    if cut { whole.starts_with(&said) } else { whole == said }
}

/// `id` as in `ask:57`. Two devices can have the same number, and then the `other` session tells them apart.
pub fn numbered<'a>(all: &'a [Exchange], id: &str, with: Option<&str>) -> Option<&'a Exchange> {
    let (id, named) = id.split_once('@').map_or((id, with), |(id, named)| (id, Some(named)));
    let own = |id: &str| id.rsplit('/').next().unwrap_or_default().trim_start_matches("session:").to_string();
    let fits = |one: &&Exchange| {
        named.is_none_or(|named| [&one.began, &one.other].iter().any(|party| own(&party.session) == own(named)))
    };
    all.iter().filter(|one| one.id == id).find(fits)
}

/// The exchange that a step of `session` is about. A question or work is found by its words, because the step does not
/// have the number.
pub fn of_step<'a>(all: &'a [Exchange], session: &Session, step: &talk::Talk) -> Option<&'a Exchange> {
    match step.verb {
        Verb::Reply | Verb::Read => numbered(all, &step.to, None),
        Verb::Ask | Verb::Tell => all.iter().find(|one| {
            one.question == (step.verb == Verb::Ask)
                && is_mine(one, session)
                && one.said.first().is_some_and(|said| !said.words.is_empty() && is_same(&said.words, &step.says))
        }),
        Verb::Find | Verb::Say => None,
    }
}

/// The quiet line on a card.
pub fn waits(session: &Session, sessions: &[Arc<Session>]) -> Option<String> {
    let title = |id: &str| words::title_of(id, sessions).unwrap_or("another session".into());
    Some(match session.waits.as_ref()? {
        Waits::For(id) => format!("Waits for {}", title(id)),
        Waits::By(id) => format!("Awaited by {}", title(id)),
    })
}

/// None for one that arrived.
pub fn how(said: &Said) -> Option<&'static str> {
    match said.state {
        "Read" => None,
        "Taken" => Some("Being read"),
        state => Some(state),
    }
}

pub fn older(talk: &Talk) -> Option<String> {
    let name = talk.older.as_ref()?;
    Some(format!("{name} has an older AgentMind, so its session cannot reply. Update it there."))
}

#[cfg(test)]
mod tests;
