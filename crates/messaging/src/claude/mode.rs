//! In which mode a session goes on.

use super::{ASKS, MODE};
use crate::Res;
use agentmind::ingest;
use agentmind::modes::BYPASS;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

/// The mode of a session at one moment, and whether it ran in the background then.
pub(super) struct Mode {
    pub(super) name: String,
    background: bool,
    /// The row is a prompt, so the mode was used.
    pub(super) prompt: bool,
    pub(super) at: i64,
}

/// Every mode that a transcript names, in order. It also notes one that was chosen and never used.
pub(super) fn modes(transcript: &Path) -> Res<Vec<Mode>> {
    let mut modes = Vec::new();
    for line in ingest::open(transcript, 0)?.split(b'\n') {
        let line = line?;
        if !line.windows(16).any(|part| part == b"\"permissionMode\"") {
            continue;
        }
        let row: Value = serde_json::from_slice(&line).unwrap_or_default();
        // A helper can have a mode of its own.
        if let Some(name) = row["permissionMode"].as_str().filter(|_| row["isSidechain"] != true) {
            modes.push(Mode {
                name: name.into(),
                background: row["sessionKind"] == "bg",
                prompt: row["type"] == "user",
                at: row["timestamp"].as_str().and_then(agentmind::live::seconds).unwrap_or(0),
            });
        }
    }
    Ok(modes)
}

/// The mode that a session is in, as its transcript says it.
pub(crate) fn present(transcript: &Path) -> Option<String> {
    modes(transcript).ok()?.pop().map(|mode| mode.name)
}

/// The mode to go on in: the last one. Where that is not known, and instead of the one that allows everything, it asks
/// before each change. `plan` is stricter, but there nothing could be done. `freed` says that the person turned that one on
/// for this session in AgentMind, and that these are their words.
pub(super) fn mode(modes: &[Mode], freed: bool) -> &str {
    const KNOWN: [&str; 5] = [ASKS, "acceptEdits", "plan", "auto", "dontAsk"];
    modes
        .last()
        .map(|mode| mode.name.as_str())
        .filter(|name| KNOWN.contains(name) || freed && *name == BYPASS)
        .unwrap_or(ASKS)
}

pub(crate) fn last_mode(transcript: &Path) -> Res<String> {
    Ok(mode(&modes(transcript)?, false).into())
}

/// Whether a background session that is started again without any option has no more rights than it had last. That holds
/// for the mode in the options it was started with. Without one it gets the mode of new sessions, which it had from the
/// start if it always ran in the background and never changed.
pub(super) fn keeps(kept: &[String], modes: &[Mode], mode: &str) -> bool {
    if kept.iter().any(|flag| flag.contains("skip-permissions")) {
        return false;
    }
    match kept.iter().position(|flag| flag == MODE) {
        Some(at) => kept.get(at + 1).is_some_and(|kept| [mode, ASKS, "manual"].contains(&kept.as_str())),
        None => {
            modes.iter().filter(|m| m.prompt).all(|m| m.background && m.name == mode) && modes.iter().any(|m| m.prompt)
        }
    }
}
