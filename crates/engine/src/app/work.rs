//! The files that a session changed, and their lines.

use super::files::there;
use super::wrote::wrote;
use super::{App, Compare, Diff, FileChange, Reply, hide, text};
use crate::graph;
use agentmind::ingest::main_of_removed;
use agentmind::store::{Store, held};
use agentmind_changes as changes;
use agentmind_sync::Changed;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

impl App {
    pub fn changed_files(&self, session: &str, compare: &Compare) -> Reply<Vec<FileChange>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.changed_files(&computer, &there, compare.clone()).await)
            }
            None => {
                let found = changed_files(&self.graph()?.main, session, compare)?;
                if *compare == Compare::Session {
                    // Neither git nor the transcript is asked for this once more for the diffs.
                    *held(&self.known) = Some((session.into(), found.folder, found.scope));
                }
                Ok(found.files)
            }
        }
    }

    /// The session's branch and the one it is compared with. None for a teammate, whose computer does not say it.
    pub fn branches(&self, session: &str) -> Reply<Option<(String, String)>> {
        if self.elsewhere(session)?.is_some() {
            return Ok(None);
        }
        let (current, base) = changes::branches(&folder(&self.graph()?.main, session)?).map_err(text)?;
        Ok(Some((shown_path(&current), shown_path(&base))))
    }

    /// The diffs of some changed files, in their order. Each can fail on its own.
    pub fn diffs(&self, session: &str, compare: &Compare, files: &[FileChange]) -> Reply<Vec<Reply<Diff>>> {
        let diffs: Vec<Reply<changes::Diff>> = match self.elsewhere(session)? {
            // shortcut: one question for each file over one connection, ask for all in one message once teams wait for this.
            Some((computer, there)) => {
                let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
                let diffs =
                    self.team.ask(&computer, async |team| team.diffs(&computer, &there, compare, &paths).await)?;
                diffs.into_iter().map(|diff| diff.map_err(text)).collect()
            }
            None => {
                let known = held(&self.known)
                    .as_ref()
                    .filter(|(of, ..)| of == session && *compare == Compare::Session)
                    .map(|(_, folder, known)| (folder.clone(), known.clone()));
                let (folder, compare) = known.map_or_else(|| compared(&self.graph()?.main, session, compare), Ok)?;
                changes::diffs(&folder, &compare, files).map_err(text)?
            }
        };
        Ok(as_texts(files, diffs))
    }

    /// What is not committed in a project's folder on this computer, where no session works yet.
    pub fn uncommitted(folder: &Path) -> Reply<Vec<FileChange>> {
        changes::changed_files(there(&folder.to_string_lossy())?, &Compare::Uncommitted).map_err(text)
    }

    /// Like `diffs`, for files that `uncommitted` found.
    pub fn uncommitted_diffs(folder: &Path, files: &[FileChange]) -> Reply<Vec<Reply<Diff>>> {
        changes::diffs(folder, &Compare::Uncommitted, files).map(|diffs| as_texts(files, diffs)).map_err(text)
    }
}

fn as_texts(files: &[FileChange], diffs: Vec<Reply<changes::Diff>>) -> Vec<Reply<Diff>> {
    let shown = |(file, diff): (&FileChange, Reply<changes::Diff>)| {
        diff.map(|diff| Diff { text: as_text(&file.path, &diff), cut: diff.cut })
    };
    files.iter().zip(diffs).map(shown).collect()
}

/// The folder of a session on this computer.
pub(crate) fn folder(store: &Mutex<Store>, session: &str) -> Reply<PathBuf> {
    let folder = graph::folder(store, session).map_err(text)?;
    folder.ok_or("The folder of this session is not known on this computer.".into())
}

/// Why nothing can be compared for a session whose folder is not there any more.
pub const GONE: &str = "This session's folder is gone.";

/// The folder of a session on this computer, and what is compared there. The list and its diffs must begin at the same
/// commit, so the diffs only ask this when no list came before them.
fn compared(store: &Mutex<Store>, session: &str, compare: &Compare) -> Reply<(PathBuf, Compare)> {
    let folder = folder(store, session)?;
    if !folder.is_dir() {
        return elsewhere_committed(store, session, compare, &folder);
    }
    if *compare != Compare::Session {
        return Ok((folder, compare.clone()));
    }
    let (commits, edited) = own(store, session)?;
    let scope = changes::session_scope(&folder, &commits, &edited).map_err(text)?;
    Ok((folder, scope))
}

/// The commits that a session made, and the files that it edited.
fn own(store: &Mutex<Store>, session: &str) -> Reply<(Vec<String>, Vec<String>)> {
    let store = held(store);
    let commits = graph::commits(&store.conn, session).map_err(text)?;
    Ok((commits.into_iter().map(|commit| commit.hash).collect(), graph::files(&store.conn, session).map_err(text)?))
}

/// The commits of a session outlast its worktree, in the main checkout. What lies there on disk is not the session's.
fn elsewhere_committed(
    store: &Mutex<Store>,
    session: &str,
    compare: &Compare,
    folder: &Path,
) -> Reply<(PathBuf, Compare)> {
    let (main, commits) = {
        let store = held(store);
        let main = main_of_removed(&store.conn, &folder.to_string_lossy()).map_err(text)?;
        (main, graph::commits(&store.conn, session).map_err(text)?)
    };
    let main = main.map(PathBuf::from).filter(|main| main.is_dir()).ok_or(GONE)?;
    let scope = match compare {
        Compare::Commit(_) => Some(compare.clone()),
        Compare::Session => {
            changes::committed_scope(&main, &commits.into_iter().map(|commit| commit.hash).collect::<Vec<_>>())
                .map_err(text)?
        }
        _ => None,
    };
    Ok((main, scope.ok_or(GONE)?))
}

/// What git finds, or else what the transcript tells: when the folder is gone, is no repository, or when others committed
/// the work, so that nothing in it is this session's own any more.
pub(crate) fn changed_files(store: &Mutex<Store>, session: &str, compare: &Compare) -> Reply<Changed> {
    let found = in_git(store, session, compare);
    if *compare != Compare::Session || found.as_ref().is_ok_and(|found| !found.files.is_empty()) {
        return found;
    }
    match wrote(store, session) {
        Ok((files, diffs)) if !files.is_empty() => {
            Ok(Changed { folder: PathBuf::new(), scope: Compare::Known(Arc::new(diffs)), files })
        }
        _ => found,
    }
}

pub(super) fn in_git(store: &Mutex<Store>, session: &str, compare: &Compare) -> Reply<Changed> {
    if *compare == Compare::Session
        && let folder = folder(store, session)?
        && folder.is_dir()
    {
        let (commits, edited) = own(store, session)?;
        let (scope, files) = changes::of_session(&folder, &commits, &edited).map_err(text)?;
        return Ok(Changed { folder, scope, files });
    }
    let (folder, scope) = compared(store, session, compare)?;
    let mut files = changes::changed_files(&folder, &scope).map_err(text)?;
    if *compare == Compare::Session {
        let edited = graph::files(&held(store).conn, session).map_err(text)?;
        files = changes::session_files(&folder, files, &edited).map_err(text)?;
    }
    Ok(Changed { folder, scope, files })
}

/// A file's name as it may be drawn.
pub fn shown_path(path: &str) -> String {
    hide(&changes::visible(path))
}

pub(super) fn as_text(path: &str, diff: &changes::Diff) -> String {
    use changes::LineKind::{Added, Removed, Same};
    let path = shown_path(path);
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    for hunk in &diff.hunks {
        // A sentence about the file's mode has no lines. The backslash makes it a note, as Git does with its own.
        out += if hunk.heading.starts_with("@@") { "" } else { "\\ " };
        out += &hide(&hunk.heading);
        out.push('\n');
        let lines: Vec<&str> = hunk.lines.iter().map(|l| l.text.as_str()).collect();
        for (line, text) in hunk.lines.iter().zip(hide_lines(&lines)) {
            out += match line.kind {
                _ if line.old.is_none() && line.new.is_none() => "",
                Same => " ",
                Added => "+",
                Removed => "-",
            };
            out += &text;
            out.push('\n');
        }
    }
    out
}

/// The whole text of a file, as a diff in which nothing changed: the window then draws it like any other, and it has gone
/// through the same filter. None when it is binary.
pub fn whole(path: &str, file: &[u8]) -> Option<Diff> {
    changes::whole(file).map(|diff| Diff { text: as_text(path, &diff), cut: diff.cut })
}

/// Like `hide`, but keeps the number of lines, which a diff needs. A secret can span several lines.
pub(super) fn hide_lines(lines: &[&str]) -> Vec<String> {
    // A hunk can start inside a private key. Then only the key's last line says what the lines above it are.
    let edge = |line: &&str, word: &str| line.contains(word) && line.contains("PRIVATE KEY-----");
    let begin = lines.iter().position(|l| edge(l, "-----BEGIN")).unwrap_or(lines.len());
    if let Some(end) = lines[..begin].iter().rposition(|l| edge(l, "-----END")) {
        let covered = std::iter::repeat_n("[secret removed]".to_string(), end + 1);
        return covered.chain(hide_lines(&lines[end + 1..])).collect();
    }
    let clean = hide(&lines.join("\n"));
    let clean: Vec<&str> = clean.split('\n').collect();
    if clean.len() == lines.len() {
        return clean.into_iter().map(String::from).collect();
    }
    // Lines that match from the top and from the bottom were not touched; everything between them is covered.
    let same = lines.iter().zip(&clean).take_while(|(a, b)| a == b).count();
    let rest = lines.len().min(clean.len()) - same;
    let end = lines.iter().rev().zip(clean.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let covered = |ix| if (same..lines.len() - end).contains(&ix) { "[secret removed]" } else { lines[ix] };
    (0..lines.len()).map(|ix| covered(ix).to_string()).collect()
}
