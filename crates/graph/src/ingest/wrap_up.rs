//! The question with which an agent ends a turn in the Claude desktop app. The app shows it in a box of its own, and tells the
//! agent not to repeat it in its last message, so without this nobody would read it here.

use super::Res;
use super::rows::{Event, claude_running};
use crate::store::Source;
use serde_json::Value;

/// Stands among `Source::calls` with the place of the row, because the last message can come with a later pass.
const WRAP_UP: &str = "wrap_up";

fn input(row: &Value) -> Option<&Value> {
    let parts = row["message"]["content"].as_array().filter(|_| row["type"] == "assistant")?;
    parts
        .iter()
        .rfind(|part| part["type"] == "tool_use" && part["name"] == "mcp__ccd_turn__wrap_up")
        .map(|part| &part["input"])
}

/// `next_ask` is its name in an older app.
fn question(row: &Value) -> Option<&str> {
    let input = input(row)?;
    input["ask"].as_str().or(input["next_ask"].as_str()).map(str::trim).filter(|ask| !ask.is_empty())
}

/// Takes note of the question, and puts it below the last words of the turn. `read` gives the row at a place.
pub(super) fn wrap_up(
    row: &Value,
    events: &mut Vec<Event>,
    src: &mut Source,
    read: impl FnOnce(u64) -> std::io::Result<Vec<u8>>,
) -> Res<()> {
    let ends = row["type"] == "assistant" && claude_running(row, None).is_none();
    let new = events.iter().any(|event| matches!(event, Event::Said("user", _)));
    let last = events.iter_mut().rev().find_map(|event| match event {
        Event::Said("assistant", text) if ends => Some(text),
        _ => None,
    });
    let again = input(row).is_some();
    if !(again || new || last.is_some()) {
        return Ok(());
    }
    let asked = src.calls.iter().rfind(|call| call.0 == WRAP_UP).map(|call| call.1);
    src.calls.retain(|call| call.0 != WRAP_UP);
    if let Some((at, text)) = asked.zip(last) {
        let asked: Value = serde_json::from_slice(&read(at)?).unwrap_or_default();
        if let Some(ask) = question(&asked).filter(|ask| !text.contains(ask)) {
            *text = format!("{}\n\n{ask}", text.trim_end());
        }
    }
    events.extend(question(row).map(|_| Event::Called(WRAP_UP.into())));
    Ok(())
}
