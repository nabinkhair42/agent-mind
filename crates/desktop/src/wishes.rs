//! What the window decides about the wish list.

use crate::app::{Wish, wisher};
use crate::graph::{Paused, Session, State};
use crate::mention;
use crate::pictures::{brief, noted, split};
use crate::task::NO_PROJECT;
use crate::words::{self, Notice, sending};
use std::sync::Arc;

/// More letters than a card has room for.
const SHOWN: usize = 400;

/// How many pictures go with it, and its words in one line, as its card shows them.
pub fn shown(text: &str) -> (usize, String) {
    let said = noted(mention::sentence(text));
    let (pictures, words) = split(&said);
    let words = brief(words);
    (pictures, words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SHOWN).collect())
}

/// The words behind `/wish`, which can be none.
pub fn asked(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/wish")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Not a session of a device with an older AgentMind.
pub fn has_list(session: &Session) -> bool {
    session.computer.is_none() || session.system.is_some()
}

/// The ids of a chat as `Wish::session` has them.
pub fn chat(session: &Session) -> impl Iterator<Item = &str> {
    std::iter::once(&session.id).chain(&session.earlier).map(|id| wisher(id))
}

/// Whether a wish can go now: the session rests, and takes a message.
pub fn can_start(session: &Session) -> bool {
    let rests = matches!(session.state, State::Ready | State::Closed | State::Limit | State::Failed);
    rests && session.agents_working == 0 && sending(session).is_ok()
}

/// What the list does next, or why the session cannot take even the first wish.
pub fn next(session: &Session, wishes: &[&Wish], paused: bool) -> Option<String> {
    if let Err(why) = sending(session) {
        return Some(why);
    }
    if wishes.is_empty() {
        return None;
    }
    if session.state == State::Elsewhere {
        return Some(format!(
            "The next one starts when {} is online.",
            words::computer(session).unwrap_or("its device")
        ));
    }
    if let Some(why) = session.blocked.as_ref().filter(|_| !session.is_closed()) {
        return Some(why.clone());
    }
    let says = match &session.paused {
        _ if paused => "Paused. Nothing starts by itself.",
        _ if !wishes.iter().any(|wish| wish.may_run()) => "Nothing starts before you allow it.",
        _ if session.failed.is_some() => "Waits, because a message was not delivered.",
        _ if session.state == State::NeedsYou => "Waits, because the session needs you.",
        _ if session.works() => "The next one starts when this turn ends.",
        Some(Paused::Stopped) => "Waits, because you stopped the session.",
        Some(Paused::Error) => "Waits, because the session stopped with an error.",
        Some(Paused::Credit { .. }) => "Waits, because the session is out of credit.",
        None if session.agents_working > 0 => "The next one starts when its agents are done.",
        None if session.queued > 0 => "The next one starts after the message that waits.",
        None => "The next one starts after the next turn.",
    };
    Some(says.into())
}

/// Who works in this project now, for a person who is about to start one more there.
pub fn working(project: &str, sessions: &[Arc<Session>]) -> Option<Notice> {
    let works = |s: &&Arc<Session>| project != NO_PROJECT && s.own_project() == project && s.works();
    let name = |s: &Arc<Session>| match words::computer(s) {
        Some(on) => format!("{} on {on}", s.title),
        None => s.title.clone(),
    };
    let names: Vec<_> = sessions.iter().filter(works).map(name).collect();
    let short = match names.len() {
        0 => return None,
        1 => "1 session works in this project now".into(),
        n => format!("{n} sessions work in this project now"),
    };
    Some(Notice { short, whole: names.join("\n"), step: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Agent;

    #[test]
    fn only_the_command_itself_is_a_wish() {
        assert_eq!(asked(" /wish Dark icons\nfor all "), Some("Dark icons\nfor all"));
        assert_eq!([asked("/wish"), asked("/wish  ")], [Some(""); 2]);
        assert_eq!([asked("/wishes"), asked("/wishlist a"), asked("a /wish b"), asked("wish b")], [None; 4]);
    }

    #[test]
    fn a_card_shows_the_words_in_one_line_and_not_all_of_a_long_text() {
        assert_eq!(shown("Dark\n\n icons"), (0, "Dark icons".into()));
        assert_eq!(shown(&"é".repeat(9000)).1.chars().count(), SHOWN);
    }

    #[test]
    fn the_line_names_who_works_in_the_same_project_now() {
        let one = |title: &str, project: &str, state| {
            Arc::new(Session { title: title.into(), project: project.into(), state, ..Session::default() })
        };
        let all = [
            one("Cart", "shop", State::Working),
            one("Coupon", "shop", State::Working),
            one("Rest", "shop", State::Ready),
            one("Post", "blog", State::Working),
        ];
        let said = working("shop", &all).unwrap();
        assert_eq!((said.short.as_str(), said.whole.as_str()), ("2 sessions work in this project now", "Cart\nCoupon"));
        assert_eq!(working("blog", &all).unwrap().short, "1 session works in this project now");
        assert!(working("none", &all).is_none());
    }

    #[test]
    fn the_tab_says_what_comes_next_and_what_it_waits_for() {
        let rests =
            Session { id: "session:a".into(), agent: Some(Agent::Claude), state: State::Ready, ..Session::default() };
        let mine = Wish { session: "a".into(), text: "Dark icons".into(), ..Wish::default() };
        let theirs = Wish { writer: "Cart".into(), ..mine.clone() };
        let says = |session: &Session| next(session, &[&theirs, &mine], false).unwrap();
        assert_eq!(next(&rests, &[], true), None);
        assert_eq!(says(&rests), "The next one starts after the next turn.");
        assert_eq!(next(&rests, &[&mine], true).unwrap(), "Paused. Nothing starts by itself.");
        assert_eq!(next(&rests, &[&theirs], false).unwrap(), "Nothing starts before you allow it.");
        let works = Session { state: State::Working, ..rests.clone() };
        assert_eq!(says(&works), "The next one starts when this turn ends.");
        let stopped = Session { paused: Some(Paused::Stopped), ..rests.clone() };
        assert!(says(&stopped).contains("you stopped") && can_start(&stopped));
        assert!(says(&Session { failed: Some("made up".into()), ..rests.clone() }).contains("not delivered"));
        // Nothing can be sent there, and the reason is the one of the prompt box.
        let cline = Session { agent: Some(Agent::Cline), ..rests.clone() };
        assert_eq!(says(&cline), sending(&cline).unwrap_err());
        assert_eq!(next(&cline, &[], false), sending(&cline).err(), "only project wishes");
        assert_eq!([can_start(&rests), can_start(&works), can_start(&cline)], [true, false, false]);
        let there = Session { computer: Some("Ben".into()), ..rests };
        assert!(!has_list(&there) && has_list(&Session { system: Some(String::new()), ..there }));
    }
}
