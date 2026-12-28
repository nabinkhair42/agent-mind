//! In which mode a session goes on.

use super::ASKS;
use crate::Res;
use agentmind::ingest;
use agentmind::modes::BYPASS;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

/// The mode of a session at one moment.
pub(super) struct Mode {
    pub(super) name: String,
    /// The row is a prompt, so the mode was used.
    pub(super) prompt: bool,
    pub(super) at: i64,
}

/// Every mode that a transcript names, in order. It also notes one that was chosen and never used.
pub(super) fn modes(transcript: &Path) -> Res<Vec<Mode>> {
    let mut modes = Vec::new();
    // The app of Claude and its extension for VS Code write a row `permission-mode` after each prompt that repeats an old mode.
    // So such a row counts only when it says something else than the one before it, and a first one not behind their prompt.
    let (mut chosen, mut in_app) = (None, false);
    for line in ingest::open(transcript, 0)?.split(b'\n') {
        let line = line?;
        if !line.windows(16).any(|part| part == b"\"permissionMode\"") {
            continue;
        }
        let row: Value = serde_json::from_slice(&line).unwrap_or_default();
        // A helper can have a mode of its own.
        if let Some(name) = row["permissionMode"].as_str().filter(|_| row["isSidechain"] != true) {
            if row["type"] == "permission-mode" {
                let before = chosen.replace(name.to_string());
                if before.map_or(in_app, |before| before == name) {
                    continue;
                }
            } else if row["type"] == "user" {
                in_app = row["entrypoint"].as_str().is_some_and(|from| from.starts_with("claude-"));
            }
            modes.push(Mode {
                name: name.into(),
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
/// for this session, in AgentMind or in Claude Code, and that these are their words.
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
