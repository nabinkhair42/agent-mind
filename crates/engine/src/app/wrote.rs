//! The changes of a session as its transcript has them, for when git cannot tell them.

use super::{Reply, folder, text};
use crate::{files, graph};
use agentmind::edits::{self, What};
use agentmind::steps::inside;
use agentmind::store::{Store, held};
use agentmind_changes::{Diff, FileChange, Hunk, Kind, Line, LineKind, is_inside, visible};
use std::collections::HashMap;
use std::sync::Mutex;

const NOTE: &str =
    "Taken from the conversation. The line numbers are not those of the file, and what a command changed is not here.";
/// The most lines of one file. The rest is cut.
const LINES: usize = 20_000;

/// The files with their diffs by path, as the agent left them. Empty when the transcript tells of none.
pub(super) fn wrote(store: &Mutex<Store>, session: &str) -> Reply<(Vec<FileChange>, HashMap<String, Diff>)> {
    // The graph is free for others while the transcript is read.
    let wrote = {
        let store = held(store);
        let mut chat = graph::chain(&store.conn, session).map_err(text)?;
        chat.reverse();
        edits::wrote(&store.conn, &chat).map_err(text)?
    };
    let folder = folder(store, session).unwrap_or_default();
    // An agent may name the folder with its links or without.
    let tops = [files::top(&folder), Some(folder)]
        .map(|top| top.map(|top| slashed(&top.to_string_lossy())).unwrap_or_default());
    let (mut found, mut diffs) = (Vec::new(), HashMap::new());
    let name = |path: &str| {
        let path = slashed(path);
        tops.iter().fold(path.as_str(), |path, top| inside(path, top)).trim_start_matches("./").to_string()
    };
    for edited in wrote.read(name).map_err(text)? {
        let path = edited.path;
        // Teammates see them too, and git would not list these either.
        if !is_inside(&path) || path.contains(':') || path.starts_with('~') || files::has_keys(&path) {
            continue;
        }
        let kind = match edited.what {
            What::Whole(_) => Kind::Added,
            What::Parts(_) => Kind::Modified,
            What::Deleted => Kind::Deleted,
        };
        let diff = diff(&edited.what);
        let count =
            |kind| diff.hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.kind == kind).count() as u32;
        found.push(FileChange {
            path: path.clone(),
            old_path: None,
            kind,
            added: count(LineKind::Added),
            removed: count(LineKind::Removed),
            binary: false,
        });
        diffs.insert(path, diff);
    }
    found.sort_by(|a: &FileChange, b| a.path.cmp(&b.path));
    for (n, file) in found.iter().enumerate() {
        // Once is enough. A file without lines says nothing else.
        if let Some(diff) = diffs.get_mut(&file.path).filter(|diff| n == 0 || diff.hunks.is_empty()) {
            diff.hunks.insert(0, Hunk { heading: NOTE.into(), lines: Vec::new() });
        }
    }
    Ok((found, diffs))
}

fn slashed(path: &str) -> String {
    // Only Windows paths have them as separators.
    if path.as_bytes().get(1) == Some(&b':') { path.replace('\\', "/") } else { path.into() }
}

fn diff(what: &What) -> Diff {
    let (mut hunks, mut cut) = (Vec::new(), false);
    let (mut old_at, mut new_at, mut room) = (1, 1, LINES);
    let parts = match what {
        What::Whole(text) => &[(String::new(), text.clone())][..],
        What::Parts(parts) => parts,
        What::Deleted => &[],
    };
    for (old, new) in parts {
        let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
        let least = old.len().min(new.len());
        let above = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let below = old.iter().rev().zip(new.iter().rev()).take(least - above).take_while(|(a, b)| a == b).count();
        let (from_old, from_new) = (old_at, new_at);
        let same = |lines: &[&str]| lines.iter().map(|line| (LineKind::Same, line.to_string())).collect::<Vec<_>>();
        let lines = same(&old[..above])
            .into_iter()
            .chain(old[above..old.len() - below].iter().map(|line| (LineKind::Removed, line.to_string())))
            .chain(new[above..new.len() - below].iter().map(|line| (LineKind::Added, line.to_string())))
            .chain(same(&old[old.len() - below..]));
        let lines: Vec<Line> = lines
            .take(room)
            .map(|(kind, text)| {
                let numbers =
                    ((kind != LineKind::Added).then_some(old_at), (kind != LineKind::Removed).then_some(new_at));
                old_at += numbers.0.is_some() as u32;
                new_at += numbers.1.is_some() as u32;
                Line { kind, old: numbers.0, new: numbers.1, text: visible(&text) }
            })
            .collect();
        cut |= room - lines.len() == 0;
        room -= lines.len();
        if lines.is_empty() {
            continue;
        }
        let side =
            |from: u32, to: u32| if to == from { format!("{},0", from - 1) } else { format!("{from},{}", to - from) };
        hunks.push(Hunk { heading: format!("@@ -{} +{} @@", side(from_old, old_at), side(from_new, new_at)), lines });
    }
    Diff { hunks, cut }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::ingest::{Agent, Ingester};
    use serde_json::json;

    #[test]
    fn a_file_with_two_names_shows_all_its_changes() {
        let dir = std::env::temp_dir().join(format!("agentmind-two-names-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        let id = "00000000-0000-7000-8000-000000000001";
        let path = dir.join("sessions").join(format!("rollout-2026-01-31T01-02-03-{id}.jsonl"));
        let patch = |id: &str, file: &str, line: &str| {
            let patch = format!("*** Begin Patch\n*** Update File: {file}\n@@\n+{line}\n*** End Patch");
            json!({"type":"response_item","timestamp":"2026-01-31T10:00:00Z","payload":{"type":"custom_tool_call","call_id":id,"name":"apply_patch","input":patch}})
        };
        let meta =
            json!({"type":"session_meta","timestamp":"2026-01-31T10:00:00Z","payload":{"id":id,"cwd":"/none/shop"}});
        let rows = [meta, patch("a", "src/a.rs", "one"), patch("b", "/none/shop/src/a.rs", "two")];
        std::fs::write(&path, rows.map(|row| format!("{row}\n")).concat()).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        Ingester::new().file(&mut store, Agent::Codex, &path).unwrap();
        let store = Mutex::new(store);
        let (files, diffs) = wrote(&store, &format!("session:{id}")).unwrap();
        assert_eq!(files.iter().map(|file| (file.path.as_str(), file.added)).collect::<Vec<_>>(), [("src/a.rs", 2)]);
        let lines = diffs["src/a.rs"].hunks.iter().flat_map(|hunk| &hunk.lines).map(|line| line.text.as_str());
        assert_eq!(lines.collect::<Vec<_>>(), ["one", "two"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn edits_become_a_diff_with_what_stayed_around_them() {
        let two = |old: &str, new: &str| (old.to_string(), new.to_string());
        let shown = |what| {
            let diff = diff(&what);
            diff.hunks
                .iter()
                .flat_map(|hunk| {
                    std::iter::once(hunk.heading.clone()).chain(hunk.lines.iter().map(|line| {
                        let sign = match line.kind {
                            LineKind::Same => ' ',
                            LineKind::Added => '+',
                            LineKind::Removed => '-',
                        };
                        format!("{sign}{}", line.text)
                    }))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(What::Parts(vec![two("a\nb\nc", "a\nB\nB2\nc"), two("x", "")])),
            ["@@ -1,3 +1,4 @@", " a", "-b", "+B", "+B2", " c", "@@ -4,1 +4,0 @@", "-x"]
        );
        assert_eq!(shown(What::Whole("new\n".into())), ["@@ -0,0 +1,1 @@", "+new"]);
        assert!(shown(What::Deleted).is_empty());
    }
}
