//! A copy of a Copilot session in VS Code, up to its end or to one of its turns, which goes on with other words.

use super::begin::{first, start};
use super::{ALL, APPROVES, Host, copilot_id, find, fits, setting, used_by};
use crate::agents::SLOW;
use crate::local::{Until, uuid};
use crate::{Res, Sent};
use agentmind::models::Choice;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

const UNFORKED: &str = "VS Code did not make a copy that ends there, so nothing was sent.";

/// A message in the transcript, which names no turn of VS Code: when it was written, and the words when a person wrote it.
pub struct Said<'a> {
    pub at: &'a str,
    pub words: Option<&'a str>,
}

pub enum Keep<'a> {
    All,
    /// All to the end of the turn with this message.
    With(Said<'a>),
    /// All before the turn that this message began.
    Before(Said<'a>),
}

/// Makes the copy, gives it its first words and returns Copilot's id for it. Like `start` it waits for the first answer.
pub fn fork(
    user_data: &Path,
    session: &str,
    folder: &Path,
    keep: Keep,
    text: &str,
    pictures: &[Sent],
    choice: &Choice,
) -> Res<String> {
    let (mut host, chat) = find(user_data, session).ok_or("Open this session in VS Code first. It makes the copy.")?;
    // A long chat takes longer to copy than to find.
    host.stream.get_mut().until(Instant::now() + SLOW);
    if choice.model.is_some() {
        fits(&host.models()?, choice)?;
    }
    let state = host.call("subscribe", json!({ "channel": chat }))?["snapshot"]["state"].take();
    let Some(turn) = last_kept(&state, &keep)? else { return start(user_data, folder, text, pictures, choice) };
    let owner = host.owner(&chat).ok_or(UNFORKED)?;
    // Else the host does not know the session yet.
    host.call("subscribe", json!({ "channel": owner }))?;
    let copy = format!("ahp-chat:/{}", uuid()?);
    host.call(
        "createChat",
        json!({ "channel": owner, "chat": copy, "source": { "kind": "fork", "chat": chat, "turnId": turn["id"] } }),
    )?;
    let made = host.call("subscribe", json!({ "channel": copy }))?["snapshot"]["state"].take();
    // It copies everything when it does not find the turn.
    let turns = |state: &Value| state["turns"].as_array().cloned().unwrap_or_default();
    let kept = turns(&state).iter().position(|other| other["id"] == turn["id"]).map(|place| place + 1);
    let right = if Some(turns(&made).len()) == kept { Ok(()) } else { Err(UNFORKED.into()) };
    let ready = right
        .and_then(|()| changed(choice, &made["config"]["values"]).map_or(Ok(()), |setting| host.set(&copy, &setting)));
    if ready.is_err() {
        let _ = host.ask("disposeChat", json!({ "channel": copy }));
        ready?;
    }
    // A session of its own, where the person switched that on. Else the copy is one more chat of the old one.
    let _ = host.ask("moveChat", json!({ "channel": copy, "destination": { "kind": "newSession" } }));
    first(&mut host, &copy, text, pictures, choice)
}

/// The settings that a copy with these `values` gets. Without a new yes of the person it asks again (ADR 0016).
fn changed(choice: &Choice, values: &Value) -> Option<Value> {
    choice
        .mode
        .as_ref()
        .map(|mode| setting(mode, values))
        .or_else(|| (values[APPROVES] == ALL).then(|| json!({ APPROVES: "default" })))
}

/// The last turn that the copy keeps. None when there is nothing before the message.
fn last_kept<'a>(state: &'a Value, keep: &Keep) -> Res<Option<&'a Value>> {
    let turns = state["turns"].as_array().map(Vec::as_slice).unwrap_or_default();
    let said = match keep {
        Keep::All => return turns.last().map(Some).ok_or(UNFORKED.into()),
        Keep::With(said) | Keep::Before(said) => said,
    };
    // One turn begins after the one before it has ended, and both sides write the time the same way.
    let begun = |turn: &Value| turn["startedAt"].as_str().is_some_and(|at| at <= said.at);
    if begun(&state["activeTurn"]) {
        return Err("Wait until this turn has ended.".into());
    }
    let place = turns.iter().rposition(begun).ok_or(UNFORKED)?;
    if !matches!(keep, Keep::Before(_)) {
        return Ok(Some(&turns[place]));
    }
    if said.words.map(str::trim) != turns[place]["message"]["text"].as_str().map(str::trim) {
        return Err(
            "This message did not begin a turn in VS Code, so it cannot be changed alone. Change the one before it."
                .into(),
        );
    }
    Ok(place.checked_sub(1).map(|before| &turns[before]))
}

/// Copilot's id of a chat. A copy shows the id of the old session on what it took from there, until it has an answer of its own.
pub(super) fn own_id(host: &mut Host, chat: &Value) -> Option<String> {
    let (id, origin) = (copilot_id(chat)?, &chat["snapshot"]["state"]["origin"]);
    let Some(old) = origin["chat"].as_str() else { return Some(id) };
    let old = host.call("subscribe", json!({ "channel": old })).unwrap_or_default();
    let taken = old["snapshot"]["state"]["turns"]
        .as_array()
        .is_some_and(|turns| turns.iter().any(|turn| used_by(&turn["usage"]).as_ref() == Some(&id)));
    (!taken).then_some(id)
}

/// The chats of a session as the host lists it, each with what it does. A session can have more than one, and those of
/// sub-agents are left out.
pub(super) fn chats(item: &Value) -> Vec<(String, u64)> {
    let status = |chat: &Value| chat["status"].as_u64().or(item["status"].as_u64()).unwrap_or(0);
    let all: Vec<_> =
        item["chats"].as_array().into_iter().flatten().filter(|chat| chat["origin"]["kind"] != "tool").collect();
    if all.len() < 2 {
        let only = item["defaultChat"].as_str().or(all.first().and_then(|chat| chat["resource"].as_str()));
        return only.map(|chat| (chat.into(), item["status"].as_u64().unwrap_or(0))).into_iter().collect();
    }
    all.into_iter().filter_map(|chat| Some((chat["resource"].as_str()?.into(), status(chat)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_found_in_its_turn() {
        let turn = |id: &str, at: &str, text: &str| json!({ "id": id, "startedAt": format!("2026-01-02T03:04:{at}Z"), "message": { "text": text } });
        let mut state = json!({ "turns": [turn("a", "01.100", "one"), turn("b", "05.000", "two\n")] });
        let kept = |state: &Value, keep: Keep| {
            last_kept(state, &keep)
                .map(|turn| turn.map(|turn| turn["id"].as_str().unwrap().to_string()))
                .map_err(|e| e.to_string())
        };
        let said = |at: &'static str, words: &'static str| Said { at, words: Some(words) };
        let answer = |at: &'static str| Said { at, words: None };
        assert_eq!(kept(&state, Keep::All), Ok(Some("b".into())));
        assert_eq!(kept(&state, Keep::With(answer("2026-01-02T03:04:04.999Z"))), Ok(Some("a".into())));
        assert_eq!(kept(&state, Keep::Before(said("2026-01-02T03:04:05.040Z", "two"))), Ok(Some("a".into())));
        assert_eq!(kept(&state, Keep::Before(said("2026-01-02T03:04:01.100Z", "one"))), Ok(None), "nothing before it");
        assert!(
            kept(&state, Keep::Before(said("2026-01-02T03:04:06.000Z", "and this")))
                .unwrap_err()
                .contains("did not begin"),
            "it joined a turn"
        );
        assert!(kept(&state, Keep::With(answer("2026-01-02T03:04:00.000Z"))).is_err(), "older than all of them");
        state["activeTurn"] = turn("c", "09.000", "three");
        assert_eq!(kept(&state, Keep::With(answer("2026-01-02T03:04:07.000Z"))), Ok(Some("b".into())));
        assert!(kept(&state, Keep::With(answer("2026-01-02T03:04:10.000Z"))).unwrap_err().contains("Wait"));
    }

    #[test]
    fn a_copy_asks_again() {
        let mode = |id: &str| Choice { mode: Some(id.into()), ..Choice::default() };
        let (free, asks) = (json!({ APPROVES: ALL }), json!({ APPROVES: "default" }));
        assert_eq!(changed(&Choice::default(), &free), Some(asks.clone()));
        assert_eq!(changed(&Choice::default(), &asks), None);
        assert_eq!(changed(&mode("plan"), &free), Some(json!({ "mode": "plan", APPROVES: "default" })));
        assert_eq!(changed(&mode("allow-all"), &asks), Some(free));
    }

    #[test]
    fn a_session_with_two_chats_is_two_sessions() {
        let mut item = json!({ "status": 8, "defaultChat": "x", "chats": [{ "resource": "x", "status": 1 }, { "resource": "t", "origin": { "kind": "tool" }, "status": 8 }] });
        assert_eq!(chats(&item), [("x".to_string(), 8)]);
        item["chats"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "resource": "f", "origin": { "kind": "fork" }, "status": 8 }));
        assert_eq!(chats(&item), [("x".to_string(), 1), ("f".to_string(), 8)]);
        assert_eq!(chats(&json!({ "defaultChat": "x" })), [("x".to_string(), 0)]);
    }
}
