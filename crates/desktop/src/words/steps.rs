//! The words for what an agent does now or did in a step.

use super::{count, number, thinking};
use crate::graph::{Doing, Kind};
use crate::live::todo;
use crate::talk::{Talk, Verb, called, talk};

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
