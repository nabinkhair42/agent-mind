//! What a follow-up to Codex can begin with. Codex has no list of its commands for another program, and reads none in a
//! text it is handed. But it lists its skills, begins one that a text names with `$`, and has requests for two commands.

use super::{ELSEWHERE, Place, first_row, is_open, server, transcript};
use crate::accounts;
use crate::agents::{QUICK, ask_codex};
use crate::queue::{command, offered};
use crate::{Command, Res};
use agentmind::models::Choice;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Those with a request of their own, for a session in the shared server or in a program of AgentMind.
const OWN: [(&str, &str); 2] = [
    ("compact", "Summarize the conversation to free context"),
    ("review", "Review uncommitted changes, or what you name"),
];

pub fn commands(place: &Place, session: &str) -> Vec<Command> {
    let home = &place.home;
    let folder = || first_row(&transcript(home, session)?)?["payload"]["cwd"].as_str().map(PathBuf::from);
    let folder = folder();
    let skills = folder.as_ref().map(|folder| skills(&place.login, folder)).unwrap_or_default();
    // A finished one goes on in a program of AgentMind.
    let takes = if is_open(home, session) { server::has(home, session).is_ok() } else { folder.is_some() };
    if takes { with_own(skills) } else { skills }
}

/// The two and the skills, of which none hides one of the two.
pub(super) fn with_own(skills: Vec<Command>) -> Vec<Command> {
    let own = OWN.iter().map(|(name, about)| Command { name: (*name).into(), about: (*about).into() });
    own.chain(skills.into_iter().filter(|skill| OWN.iter().all(|(name, _)| *name != skill.name))).collect()
}

/// Those that Codex has in a folder. Empty when it does not answer.
pub fn skills(home: &Path, folder: &Path) -> Vec<Command> {
    let answer = ask_codex(accounts::codex(home), "skills/list", Some(json!({ "cwds": [folder] })), QUICK);
    listed(&answer.unwrap_or_default()["result"])
}

/// A text that begins with a skill, as Codex reads it.
pub fn skill(name: &str, rest: &str) -> String {
    format!("${name} {rest}").trim_end().into()
}

pub(super) fn listed(answer: &Value) -> Vec<Command> {
    let skills =
        answer["data"].as_array().into_iter().flatten().filter_map(|folder| folder["skills"].as_array()).flatten();
    let mut found: Vec<Command> = Vec::new();
    for skill in skills.filter(|skill| skill["enabled"] == true) {
        let Some(name) = skill["name"].as_str().filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
        else {
            continue;
        };
        let short = [&skill["interface"]["shortDescription"], &skill["shortDescription"], &skill["description"]];
        let about =
            short.into_iter().find_map(|text| text.as_str().filter(|text| !text.is_empty())).unwrap_or_default();
        // The same name can stand in the project and in the home folder. Codex takes the name, not the place.
        if found.iter().all(|other| other.name != name) {
            found.push(Command { name: name.into(), about: about.into() });
        }
    }
    found
}

pub(super) enum Said<'a> {
    Words(Cow<'a, str>),
    Asks(&'static str, Value),
}

pub(super) fn said<'a>(session: &str, text: &'a str, listed: impl FnOnce() -> Vec<Command>) -> Res<Said<'a>> {
    offered(text, listed)?;
    let Some((name, rest)) = command(text) else { return Ok(Said::Words(text.into())) };
    if OWN.iter().all(|(own, _)| *own != name) {
        return Ok(Said::Words(skill(name, rest).into()));
    }
    request(session, name, rest).map(|(method, params)| Said::Asks(method, params))
}

/// Runs the command that a follow-up begins with, or gives the words that Codex gets for it. For a session in the shared
/// server.
pub(super) fn run<'a>(place: &Place, session: &str, text: &'a str, choice: &Choice) -> Res<Option<Cow<'a, str>>> {
    let (method, params) = match said(session, text, || commands(place, session))? {
        Said::Words(words) => return Ok(Some(words)),
        Said::Asks(method, params) => (method, params),
    };
    if *choice != Choice::default() {
        server::switch(&place.home, session, choice)?;
    }
    server::with(&place.home, session)?.ok_or(ELSEWHERE)?.call(method, params)?;
    Ok(None)
}

fn request(session: &str, name: &str, rest: &str) -> Res<(&'static str, Value)> {
    match (name, rest) {
        ("compact", "") => Ok(("thread/compact/start", json!({ "threadId": session }))),
        ("compact", _) => Err("Codex takes no words after /compact, so nothing was sent.".into()),
        (_, "") => Ok(("review/start", json!({ "threadId": session, "target": { "type": "uncommittedChanges" } }))),
        _ => Ok(("review/start", json!({ "threadId": session, "target": { "type": "custom", "instructions": rest } }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_skills_and_two_requests_stand_for_commands() {
        let skill = |name: &str, enabled: bool| json!({ "name": name, "enabled": enabled, "description": "Long words", "path": "/s", "scope": "user" });
        let mut short = skill("fruit:count", true);
        short["interface"] = json!({ "shortDescription": "Counts" });
        let answer = json!({ "data": [{ "cwd": "/shop", "errors": [], "skills": [skill("tidy", true), short, skill("off", false), skill("two words", true), skill("tidy", true)] }] });
        let got: Vec<_> = listed(&answer).into_iter().map(|command| (command.name, command.about)).collect();
        assert_eq!(got, [("tidy".into(), "Long words".into()), ("fruit:count".to_string(), "Counts".to_string())]);
        assert!(listed(&json!({ "error": "unknown" })).is_empty());

        assert_eq!(request("a", "compact", "").unwrap(), ("thread/compact/start", json!({ "threadId": "a" })));
        assert!(request("a", "compact", "keep names").is_err());
        assert_eq!(request("a", "review", "").unwrap().1["target"], json!({ "type": "uncommittedChanges" }));
        assert_eq!(
            request("a", "review", "the cart").unwrap().1["target"],
            json!({ "type": "custom", "instructions": "the cart" })
        );
    }
}
