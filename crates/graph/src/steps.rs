//! What an agent did between two messages, and when its turns ended. The graph keeps only what the closed line of a
//! conversation shows, in tables of this computer alone that no search reads. The rest stays in the agent's transcript
//! and is read there when somebody opens the line.

mod notes;
mod output;
mod shots;
mod stretch;
mod thoughts;
mod tools;

use crate::attached::MOST_SHOWN;
use crate::error::Res;
use crate::ingest::{Agent, can_commit};
use crate::secrets::clean;
use crate::store::{clean_body, clip};
pub use notes::{Notes, Unnoted, unnoted};
pub(crate) use notes::{end_turn, forget, put_model, put_thought, put_worked};
use output::last_lines;
pub(crate) use output::{LONGEST_OUTPUT, end_of};
pub use output::{Output, Record, record};
use rusqlite::{Connection, Result};
use serde::{Deserialize, Serialize};
pub use shots::{Shots, shots};
use std::path::PathBuf;
pub use stretch::{Stretch, stretch};
pub(crate) use thoughts::thought_id;
pub use thoughts::{thought, titled};
pub use tools::tool;
pub(crate) use tools::{Item, antigravity_call, codex_item, copilot_end, exits_badly, texts};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Thought,
    Ran,
    Read,
    Searched,
    /// Several files read and searches in a row, as one step. Only the window makes these.
    Looked,
    Changed,
    /// Started an agent.
    Asked,
    /// Any other tool.
    Used,
    Committed,
}

/// One thing an agent did. Its texts went through the secret filter.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Step {
    pub kind: Kind,
    /// The title of a thought, which can be empty, or what `tool` says, or what a commit says.
    pub text: String,
    /// What a thought says, as Markdown, the last lines of a failed step, or the short hash of a commit.
    pub more: String,
    /// How long it took, in milliseconds, when that is known.
    pub ms: Option<i64>,
    pub failed: bool,
    /// The agent's own id of it, by which `Record::output` finds the rest. Empty when there is none.
    #[serde(default)]
    pub id: String,
    /// How many pictures came back from it.
    #[serde(default)]
    pub pictures: usize,
}

impl Step {
    pub fn new(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.into(), more: String::new(), ms: None, failed: false, id: String::new(), pictures: 0 }
    }

    /// Whether it opens to what came back. A changed file opens its diff instead, and a file that was read is in the project,
    /// unless it is a picture.
    pub fn opens(&self) -> bool {
        !self.id.is_empty() && (returns(self.kind) || self.kind == Kind::Read && self.pictures > 0)
    }
}

fn returns(kind: Kind) -> bool {
    matches!(kind, Kind::Ran | Kind::Searched | Kind::Asked | Kind::Used)
}

/// Longest time that is believed. A clock that was corrected can say anything.
const LONGEST: i64 = 7 * 86_400_000;

/// The transcript of a session or a sub-agent as `source` names it, when it was read on this computer, and whether it is
/// that of a sub-agent. For OpenCode it is `<its database>#<the session>`.
pub fn transcript(conn: &Connection, owner: &str) -> Result<(Option<String>, bool)> {
    let (paths, sub) = transcripts(conn, owner)?;
    Ok((paths.into_iter().next(), sub))
}

/// All of them, the newest first. A session that went on in another folder can have one in each.
pub(crate) fn transcripts(conn: &Connection, owner: &str) -> Result<(Vec<String>, bool)> {
    // A sub-agent is `<its session>/<its own id>`.
    let (lead, own) = match owner.strip_prefix("subagent:").and_then(|id| id.split_once('/')) {
        Some(ids) => ids,
        None => ("", owner.strip_prefix("session:").unwrap_or(owner)),
    };
    // The reader keeps the end of a long name, see `session_id`.
    let short = own.get(own.len().saturating_sub(36)..).unwrap_or(own);
    let paths: Vec<String> = conn
        .prepare_cached("SELECT path FROM source WHERE session IN (?1, ?2) ORDER BY modified DESC")?
        .query_map([own, short], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let own = format!("#{own}");
    // The ids of Codex and OpenCode are the only ones, those of Claude Code can come again in another session.
    let its = |path: &String| path.contains(lead) || path.ends_with(&own) || Agent::of_source(path) == Agent::Codex;
    let paths: Vec<String> = paths.into_iter().filter(its).collect();
    if paths.is_empty() && !lead.is_empty() {
        // Copilot writes them into the transcript of their session.
        let (all, _) = transcripts(conn, &format!("session:{lead}"))?;
        return Ok((all.into_iter().filter(|path| Agent::of_source(path) == Agent::Copilot).collect(), true));
    }
    Ok((paths, !lead.is_empty()))
}

/// The file of a transcript. Codex compresses old ones.
pub fn file(path: &str) -> Option<PathBuf> {
    [path.into(), format!("{path}.zst")].into_iter().map(PathBuf::from).find(|path| path.exists())
}

/// A step as it may be shown.
pub(crate) fn shown(mut step: Step) -> Step {
    if step.kind == Kind::Thought {
        // As a whole, because half a secret is not recognized.
        let more = clean_body(&step.more);
        let (title, rest) = titled(&more);
        (step.text, step.more) = (clip(title, 80), rest.into());
    } else {
        (step.text, step.more) =
            (clip(&clean(&step.text).split_whitespace().collect::<Vec<_>>().join(" "), 300), last_lines(&step.more));
    }
    step.ms = step.ms.filter(|ms| (0..LONGEST).contains(ms));
    step
}

/// A step that another computer prepared with `shown`, as far as it is believed here.
pub fn checked(step: Step) -> Step {
    let text = clip(&clean(&step.text).split_whitespace().collect::<Vec<_>>().join(" "), 300);
    let id = Some(step.id).filter(|id| id.len() <= 200).unwrap_or_default();
    let ms = step.ms.filter(|ms| (0..LONGEST).contains(ms));
    Step { text, more: clean_body(&step.more), ms, id, pictures: step.pictures.min(MOST_SHOWN), ..step }
}

/// A thought of which nothing is known.
pub(crate) fn nothing(step: &Step) -> bool {
    step.kind == Kind::Thought && step.ms.is_none() && step.text.is_empty() && step.more.is_empty()
}

/// The path of a file as somebody in the folder of the session names it.
pub fn inside<'a>(path: &'a str, folder: &str) -> &'a str {
    path.strip_prefix(folder)
        .and_then(|name| name.strip_prefix(['/', '\\']))
        .filter(|_| !folder.is_empty())
        .unwrap_or(path)
}

/// Puts the files and commits that the graph knows into the steps of a transcript. `files` are all files of the session as
/// the graph names them. What the transcript does not say, such as what a sub-agent changed, comes last.
pub fn merge(mut steps: Vec<Step>, known: Vec<Step>, files: &[String]) -> Vec<Step> {
    for step in steps.iter_mut().filter(|step| step.kind == Kind::Changed) {
        let path = step.text.replace('\\', "/");
        let same = |file: &&String| {
            path.strip_suffix(file.as_str()).is_some_and(|folder| folder.is_empty() || folder.ends_with('/'))
        };
        if let Some(file) = files.iter().filter(same).max_by_key(|file| file.len()) {
            step.text = file.clone();
        }
    }
    // One file is often edited many times in a row.
    steps.dedup_by(|next, step| {
        step.kind == Kind::Changed && !next.failed && !step.failed && (next.kind, &next.text) == (step.kind, &step.text)
    });
    for step in known {
        if step.kind == Kind::Changed && steps.iter().any(|read| read.kind == Kind::Changed && read.text == step.text) {
            continue;
        }
        let made = |ix: &usize| {
            steps[*ix].kind == Kind::Ran
                && can_commit(&steps[*ix].text)
                && steps.get(ix + 1).is_none_or(|next| next.kind != Kind::Committed)
        };
        let place = (0..steps.len()).find(made).filter(|_| step.kind == Kind::Committed);
        steps.insert(place.map_or(steps.len(), |ix| ix + 1), step);
    }
    steps
}

#[cfg(test)]
mod tests;
