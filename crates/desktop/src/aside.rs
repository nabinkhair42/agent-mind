//! Questions on the side: a copy of the session answers the person, and the session does not hear of it.

use crate::app::{Command, MAX_BYTES, can_answer};
use crate::graph::{Agent, Session};
use crate::pictures::{MOST, noted, taken};
use std::sync::LazyLock;

/// It stands among the commands of the agent, which never gets it.
pub static BTW: LazyLock<Command> =
    LazyLock::new(|| Command { name: "btw".into(), about: "Ask on the side while the session goes on".into() });

/// For the words around the questions.
const ROOM: usize = 1000;

/// Characters of an answer that a question about it brings: about 2,000 tokens, its beginning and its end.
const QUOTED: usize = 8000;

/// What a text asks on the side. Empty for the command alone.
pub fn question(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/btw")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Every question goes to a new copy, so it brings those before it, the oldest left out first where there is no room. The same
/// goes for their pictures.
pub fn with_earlier<'a>(earlier: impl DoubleEndedIterator<Item = (&'a str, &'a str)>, question: &str) -> String {
    let mut room = MAX_BYTES.saturating_sub(question.len() + ROOM);
    let fits = |part: &String| {
        let fits = part.len() <= room;
        room = room.saturating_sub(part.len());
        fits
    };
    let mut pictures = MOST.saturating_sub(taken(question).1.len());
    let mut shows = |asked: &str| match pictures.checked_sub(taken(asked).1.len()) {
        Some(left) => {
            pictures = left;
            asked.to_string()
        }
        None => noted(asked).into_owned(),
    };
    let told = earlier.rev().map(|(asked, said)| (shows(asked), said));
    let told = told.map(|(asked, said)| format!("The person asked:\n{asked}\n\nYou answered:\n{said}\n\n"));
    let mut parts: Vec<_> = told.take_while(fits).collect();
    if parts.is_empty() {
        return question.into();
    }
    parts.reverse();
    format!("Before this one, on the side:\n\n{}The question now:\n{question}", parts.concat())
}

/// For the prompt box.
pub fn quote(answer: &str) -> String {
    let lines: Vec<_> = answer.trim().lines().map(|line| format!("> {line}").trim_end().to_string()).collect();
    lines.join("\n")
}

/// A question about one answer of the session, so that the copy knows which one is meant.
pub fn about(answer: &str, question: &str) -> String {
    let answer = crate::app::hide(answer.trim());
    let count = answer.chars().count();
    let answer = if count > QUOTED {
        let start: String = answer.chars().take(QUOTED / 2).collect();
        let end: String = answer.chars().skip(count - QUOTED / 2).collect();
        format!("{start}\n\n[…]\n\n{end}")
    } else {
        answer
    };
    format!("About this answer of yours:\n\n{}\n\n{question}", quote(&answer))
}

/// An answer in one row of plain words, as on a card. More than a row shows: the whole answer goes along anyway.
pub fn line(answer: &str) -> String {
    let words = crate::graph::lines(&crate::app::hide(answer)).collect::<Vec<_>>().join(" ");
    words.chars().take(300).collect()
}

/// Why nobody can ask it on the side from here. The Side chat says what works instead.
pub fn refused(session: &Session) -> Option<String> {
    let name = crate::words::agent(session.agent).unwrap_or("This agent");
    (!answers(session)).then(|| format!("{name} cannot answer on the side from here"))
}

/// Nobody knows the agent of some sessions on another device. That device then says whether it answers.
pub fn can(agent: Option<Agent>, elsewhere: bool) -> bool {
    agent.map_or(elsewhere, can_answer)
}

pub fn answers(session: &Session) -> bool {
    can(session.agent, session.computer.is_some())
}

/// What works in place of it, as far as the agent's own documentation says.
pub fn instead(session: &Session) -> String {
    if let Err(why) = crate::words::sending(session) {
        return why;
    }
    if session.needs_app {
        return "Open VS Code to continue there.".into();
    }
    match session.agent {
        Some(Agent::Copilot) => "In a terminal its own /ask does. Here, send a follow-up.",
        Some(Agent::Grok | Agent::Antigravity) => "In its own window /btw does. Here, send a follow-up.",
        Some(Agent::Cursor) => "In Cursor itself a side chat does. Here, send a follow-up.",
        _ => "Send a follow-up, which it answers when it is free.",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_command_itself_asks_on_the_side() {
        assert_eq!(question(" /btw  why cents? \n"), Some("why cents?"));
        assert_eq!([question("/btw"), question("/btw\n")], [Some(""), Some("")]);
        assert_eq!([question("/btwo x"), question("see /btw x"), question("")], [None; 3]);
    }

    #[test]
    fn a_question_brings_the_newest_ones_before_it_that_fit() {
        assert_eq!(with_earlier([].into_iter(), "Why?"), "Why?");
        let all = with_earlier([("a?", "A."), ("b?", "B.")].into_iter(), "c?");
        assert!(all.find("a?") < all.find("A.") && all.find("A.") < all.find("b?") && all.ends_with(":\nc?"), "{all}");
        let long = "x".repeat(MAX_BYTES / 2);
        let all = with_earlier([("old?", long.as_str()), ("new?", &long)].into_iter(), "c?");
        assert!(all.len() <= MAX_BYTES && all.contains("new?") && !all.contains("old?"));
        let with = |words: &str, count: usize| {
            let copy = |n| format!("/made/up/agentmind-{n:032x}.png");
            crate::pictures::with(words, &(0..count).map(copy).collect::<Vec<_>>())
        };
        let (old, new) = (with("old?", MOST), with("new?", 2));
        let all = with_earlier([(&*old, "A."), (&*new, "B.")].into_iter(), &with("c?", 1));
        assert!(taken(&all).1.len() == 3 && all.contains("[Picture]\nold?"), "{all}");
    }

    #[test]
    fn an_answer_is_quoted_line_by_line() {
        assert_eq!(quote("Two:\n\n- a\n"), "> Two:\n>\n> - a");
    }

    #[test]
    fn a_question_about_an_answer_brings_it_filtered_and_a_long_one_cut_in_the_middle() {
        let asked = about("Use password=zebrafish1 there.", "Why there?");
        assert_eq!(
            asked,
            "About this answer of yours:\n\n> Use password=[secret removed: password] there.\n\nWhy there?"
        );
        let long = format!("begin {} end", "x".repeat(QUOTED * 2));
        let asked = about(&long, "Why?");
        assert!(asked.contains("> begin") && asked.contains("end\n\nWhy?") && asked.contains("[…]"), "{asked}");
        assert!(asked.chars().count() < QUOTED + 100);
    }

    #[test]
    fn the_row_of_a_quoted_answer_has_no_marks_of_markdown() {
        let answer = "## Cart\n\nThe `total` is **rounded**:\n\n- in cents\n- once";
        assert_eq!(line(answer), "Cart The total is rounded: in cents once");
    }

    #[test]
    fn three_agents_answer_and_the_others_say_what_works() {
        for agent in Agent::ALL {
            let can = matches!(agent, Agent::Claude | Agent::Codex | Agent::OpenCode);
            assert_eq!(answers(&Session { agent: Some(agent), ..Session::default() }), can, "{agent:?}");
            let session = Session { agent: Some(agent), state: crate::graph::State::Ready, ..Session::default() };
            assert_eq!(instead(&session).contains("end a follow-up"), agent != Agent::Cline);
            let blocked = Session { blocked: Some("Open it there.".into()), ..session };
            assert!(!instead(&blocked).contains("send a follow-up"));
        }
        assert_eq!([can(None, true), can(None, false)], [true, false]);
        let copilot = Session { agent: Some(Agent::Copilot), ..Session::default() };
        assert!(refused(&copilot).is_some_and(|why| why.ends_with(" cannot answer on the side from here")));
        assert_eq!(refused(&Session { agent: Some(Agent::Claude), ..Session::default() }), None);
    }
}
