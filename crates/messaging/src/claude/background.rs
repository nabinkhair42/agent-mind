//! A session that ran in Claude Code's own background before: what it was started with, and its end there.

use super::MODE;
use crate::accounts::Own;
use crate::agents::{QUICK, claude};
use crate::{Blocked, Res};
use agentmind::models::Choice;
use serde_json::Value;
use std::path::Path;

/// The options that a session from the background was started with, as far as they still count: the mode is always given anew.
/// An error where it would lose something that forbids it things.
pub(super) fn carried(data: &Path, transcript: &Path, row: &Value, choice: &Choice) -> Res<Vec<String>> {
    if row["kind"] != "background" {
        return Ok(Vec::new());
    }
    let flags = job(transcript, row).and_then(|job| flags(&job)).ok_or(Blocked::OtherRights)?;
    let (mut flags, mut kept, ours) = (flags.into_iter(), Vec::new(), data.join("claude-mod"));
    while let Some(flag) = flags.next() {
        let (name, value) =
            flag.split_once('=').map_or((flag.as_str(), None), |(name, value)| (name, Some(value.to_string())));
        if name.contains("skip-permissions") {
            continue;
        }
        if !["--plugin-dir", "--settings", MODE, "--model", "--effort"].contains(&name) {
            kept.push(flag);
            continue;
        }
        let (name, value) = (name.to_string(), value.or_else(|| flags.next()).ok_or(Blocked::OtherRights)?);
        match name.as_str() {
            "--plugin-dir" if Path::new(&value) != ours => kept.push(format!("{name}={value}")),
            // Claude Code takes only one of them, and theirs can forbid something.
            "--settings" if !value.contains("agentmind@inline") => return Err(Blocked::OtherRights.into()),
            "--model" if choice.model.is_none() => kept.push(format!("{name}={value}")),
            "--effort" if choice.effort.is_none() => kept.push(format!("{name}={value}")),
            _ => {}
        }
    }
    Ok(kept)
}

/// Ends a session in Claude Code's own background. Its conversation stays, and it goes on in a program of ours.
pub(super) fn put_down(own: Own, session: &str, row: &Value) -> Res<()> {
    let short =
        row["id"].as_str().filter(|id| session.starts_with(id) && !id.is_empty()).ok_or(Blocked::OpenElsewhere)?;
    claude(own, &["stop", short], QUICK)?.checked().map(drop)
}

/// What Claude Code notes of a session in the background (tried with 2.1.352).
// shortcut: that file is not documented. When it changes, such a session has to be opened in Claude Code.
fn job(transcript: &Path, row: &Value) -> Option<Value> {
    let folder = transcript.ancestors().nth(3)?; // `<folder>/projects/<project>/<id>.jsonl`
    let state = std::fs::read(folder.join("jobs").join(row["id"].as_str()?).join("state.json")).ok()?;
    serde_json::from_slice(&state).ok()
}

/// The options that it was started with. Empty when there were none.
pub(super) fn flags(job: &Value) -> Option<Vec<String>> {
    Some(job["respawnFlags"].as_array()?.iter().filter_map(Value::as_str).map(String::from).collect())
}
