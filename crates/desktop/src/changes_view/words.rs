//! What the changes panel says, which files it opens at first, and which line it stays at. No window code.

use agentmind_desktop::app::{Compare, FileChange, Kind, shown_path};

/// A changed file with its names as they may be drawn.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub file: FileChange,
    pub name: String,
    /// Empty for a file at the top of the project.
    pub folder: String,
    /// The path before a rename.
    pub from: Option<String>,
}

impl Row {
    pub fn new(file: FileChange) -> Self {
        let path = shown_path(&file.path);
        // An untracked project inside this one ends with a slash, which belongs to its name.
        let split = path.trim_end_matches('/').rfind('/').map_or(0, |ix| ix + 1);
        let from = file.old_path.as_deref().map(shown_path);
        Self { name: path[split..].into(), folder: path[..split].trim_end_matches('/').into(), from, file }
    }

    pub fn path(&self) -> String {
        if self.folder.is_empty() { self.name.clone() } else { format!("{}/{}", self.folder, self.name) }
    }

    /// Where the ending of the name starts, which stays when the rest is cut: ".test.ts" says what kind of file it is.
    pub fn ending(&self) -> usize {
        const LONGEST: usize = 12;
        let dots = self.name.char_indices().skip(1).filter(|(_, c)| *c == '.').map(|(ix, _)| ix);
        dots.into_iter().find(|ix| self.name.len() - ix <= LONGEST).unwrap_or(self.name.len())
    }

    /// The whole row as a sentence, for screen readers and the tooltip.
    pub fn label(&self) -> String {
        let mut label = format!("{}, {}", self.path(), kind(self.file.kind));
        if let Some(from) = &self.from {
            label += &format!(" from {from}");
        }
        for (count, word) in [(self.file.added, "added"), (self.file.removed, "removed")] {
            if count > 0 {
                label += &format!(", {count} {word}");
            }
        }
        label
    }

    /// Why this file has no lines to show, when that is known before git is asked.
    pub fn no_lines(&self) -> Option<&'static str> {
        if self.file.path.ends_with('/') {
            Some("This is another git project inside this one. Its own changes are not shown here.")
        } else if self.file.binary {
            Some("This file is binary or too large, so it has no lines to show.")
        } else {
            None
        }
    }

    /// Why git gave no lines for this file.
    pub fn no_changed_lines(&self) -> &'static str {
        match self.file.kind {
            Kind::Added => "This new file is empty.",
            Kind::Deleted => "The deleted file was empty.",
            Kind::Renamed => "The file was renamed. Its lines did not change.",
            Kind::Modified => "No lines changed, only the file's settings, such as its permissions.",
        }
    }
}

/// What a diff says about the file itself, before its first lines.
pub fn about_file(diff: &str) -> Option<String> {
    let notes: Vec<_> = diff.lines().skip(2).map_while(|line| line.strip_prefix("\\ ")).collect();
    (!notes.is_empty()).then(|| notes.join(" "))
}

pub fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => "added",
        Kind::Modified => "modified",
        Kind::Deleted => "deleted",
        Kind::Renamed => "renamed",
    }
}

/// A choice of the menu.
pub struct Scope {
    pub compare: Compare,
    pub title: &'static str,
    /// What it holds.
    pub about: &'static str,
}

pub fn scopes() -> [Scope; 3] {
    [
        Scope { compare: Compare::Session, title: "This session", about: "Files it edited, with later work in them" },
        Scope { compare: Compare::Uncommitted, title: "Uncommitted", about: "All since the last commit" },
        Scope { compare: Compare::Branch, title: "Whole branch", about: "Since the default branch" },
    ]
}

/// A file with more changed lines than this is closed at first.
const LARGE: u32 = 2_000;
/// So are the files after this many lines, or this many files.
const MOST_LINES: u32 = 20_000;
const MOST_FILES: usize = 1_000;

/// Whether each file is closed at first, and the word that says why. Empty when there is only too much before it.
pub fn closed(rows: &[Row]) -> Vec<Option<&'static str>> {
    let (mut files, mut lines) = (0, 0);
    let closed = |row: &Row| {
        let size = row.file.added.saturating_add(row.file.removed);
        if generated(&row.file.path) {
            return Some("Generated");
        }
        if size > LARGE {
            return Some("Large");
        }
        if files >= MOST_FILES || lines + size > MOST_LINES {
            return Some("");
        }
        (files, lines) = (files + 1, lines + size);
        None
    };
    rows.iter().map(closed).collect()
}

/// Written by a program, going by its name, so few people read it line by line.
fn generated(path: &str) -> bool {
    const NAMES: [&str; 12] = [
        "Cargo.lock",
        "Gemfile.lock",
        "Pipfile.lock",
        "Podfile.lock",
        "bun.lock",
        "composer.lock",
        "flake.lock",
        "go.sum",
        "package-lock.json",
        "pnpm-lock.yaml",
        "poetry.lock",
        "yarn.lock",
    ];
    const ENDS: [&str; 9] =
        [".min.js", ".min.css", ".js.map", ".css.map", ".pb.go", "_pb2.py", ".g.dart", ".freezed.dart", ".snap"];
    let name = path.rsplit('/').next().unwrap_or(path);
    NAMES.contains(&name)
        || name == "uv.lock"
        || name.contains(".generated.")
        || ENDS.iter().any(|end| name.ends_with(end))
}

/// Lines next to each other that changed: where they start on each side, and how many there are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Group {
    pub old: usize,
    pub new: usize,
    pub removed: usize,
    pub added: usize,
}

/// Whether a line, of the old file or the new one, stands so close to a change that it is always shown.
pub fn near(group: &Group, (old, line): (bool, usize)) -> bool {
    let (start, count) = if old { (group.old, group.removed) } else { (group.new, group.added) };
    line + 3 >= start && line < start + count + 3
}

/// A line of a diff, with the number that it has or would have in the old and the new file.
pub struct Line<'a> {
    /// "+", "-" or " ".
    pub mark: &'a str,
    pub text: &'a str,
    pub old: usize,
    pub new: usize,
}

pub fn lines(diff: &str) -> impl Iterator<Item = Line<'_>> {
    let (mut old, mut new) = (0, 0);
    diff.lines().skip(2).filter_map(move |line| {
        if let Some(numbers) = line.strip_prefix("@@ -") {
            let mut starts = numbers.split(['-', '+', ' ', ',']).filter_map(|n| n.parse::<usize>().ok());
            // "-3,2 +3,4" or, for one line, "-3 +3".
            old = starts.next().unwrap_or(1);
            new = numbers.split_once('+').and_then(|(_, new)| new.split([',', ' ']).next()?.parse().ok()).unwrap_or(1);
            return None;
        }
        let mark = line.get(..1).unwrap_or(" ");
        if mark == "\\" {
            return None;
        }
        let line = Line { mark, text: line.get(1..).unwrap_or_default(), old, new };
        old += (mark != "+") as usize;
        new += (mark != "-") as usize;
        Some(line)
    })
}

/// A line that was added or removed, the numbers it has or would have on both sides, and where its text is in the diff.
#[derive(Clone, PartialEq, Debug)]
pub struct Changed {
    pub added: bool,
    pub old: usize,
    pub new: usize,
    pub text: std::ops::Range<usize>,
}

pub fn changed(diff: &str) -> Vec<Changed> {
    let place = |line: &str| {
        let start = line.as_ptr() as usize - diff.as_ptr() as usize;
        start..start + line.len()
    };
    let changed = lines(diff).filter(|line| line.mark != " ");
    changed
        .map(|line| Changed { added: line.mark == "+", old: line.old, new: line.new, text: place(line.text) })
        .collect()
}

pub fn groups(diff: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut inside = false;
    for Line { mark, old, new, .. } in lines(diff) {
        if mark != " " {
            if !inside {
                groups.push(Group { old, new, removed: 0, added: 0 });
            }
            if let Some(group) = groups.last_mut() {
                group.removed += (mark == "-") as usize;
                group.added += (mark == "+") as usize;
            }
        }
        inside = mark != " ";
    }
    groups
}

/// What is known of the session itself.
#[derive(Clone, Copy)]
pub struct Did {
    pub edited: bool,
    pub committed: bool,
}

/// What to say when git lists no files.
pub fn no_files(compare: &Compare, did: Did) -> (&'static str, &'static str) {
    let words = match compare {
        Compare::Session if did.committed => {
            return (
                "No changes found",
                "AgentMind found no changes in the files this session edited. Its commits show what it did.",
            );
        }
        Compare::Session if did.edited => {
            return ("No changes found", "This session edited files, but AgentMind found no changes in them.");
        }
        Compare::Session | Compare::Between { .. } | Compare::Known(_) => "This session has not changed any files.",
        Compare::Uncommitted => "Everything is committed.",
        Compare::Branch => "This branch has not changed any files.",
        Compare::Commit(_) => "This commit did not change any files.",
    };
    ("No changes", words)
}

/// The row of a file the agent edited. The graph has its path from the project, from the session's folder, or in full.
pub fn row_of<'a>(rows: impl Iterator<Item = &'a Row>, path: &str) -> Option<usize> {
    let path = &path.replace('\\', "/");
    let inside =
        |long: &str, short: &str| long.strip_suffix(short).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
    let same = |row: &Row| {
        [Some(&row.file.path), row.file.old_path.as_ref()]
            .into_iter()
            .flatten()
            .any(|p| inside(p, path) || inside(path, p))
    };
    let near = |(_, row): &(usize, &Row)| row.file.path.len().abs_diff(path.len());
    rows.enumerate().filter(|(_, row)| same(row)).min_by_key(near).map(|(ix, _)| ix)
}

/// The line to keep at the top after a file changed: the closest one with the same text, or else the same number.
/// `lines` are the new lines of the new diff, with their numbers.
pub fn same_line<'a>(number: usize, text: &str, lines: impl Iterator<Item = (usize, &'a str)>) -> Option<usize> {
    lines.min_by_key(|(n, t)| (*t != text, n.abs_diff(number))).map(|(n, _)| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str, kind: Kind) -> Row {
        Row::new(FileChange { path: path.into(), old_path: None, kind, added: 2, removed: 0, binary: false })
    }

    #[test]
    fn a_path_is_split_so_its_name_stays_visible() {
        let parts = |path| (row(path, Kind::Added).folder, row(path, Kind::Added).name);
        assert_eq!(parts("src/ui/list.rs"), ("src/ui".into(), "list.rs".into()));
        assert_eq!(parts("list.rs"), ("".into(), "list.rs".into()));
        assert_eq!(parts("vendor/other/"), ("vendor".into(), "other/".into()));
        assert_eq!(parts("a/\u{1b}[2Jb\u{202e}.rs"), ("a".into(), "␛[2Jb<U+202E>.rs".into()));
    }

    #[test]
    fn a_name_that_is_cut_keeps_its_ending() {
        let ending = |name| {
            let row = row(name, Kind::Added);
            row.name[row.ending()..].to_string()
        };
        let found = ["card.test.ts", "cart.rs", ".env", "Makefile", "a.very-long-word-that-is-no-ending.rs", "notes."]
            .map(ending);
        assert_eq!(found, [".test.ts", ".rs", "", "", ".rs", "."]);
    }

    #[test]
    fn notes_about_the_file_are_not_those_about_its_lines() {
        let notes = "\\ File mode changed.\n\\ Now a link.\n";
        assert_eq!(about_file(&format!("--- a/x\n+++ b/x\n{notes}")), Some("File mode changed. Now a link.".into()));
        assert_eq!(about_file("--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n"), None);
    }

    #[test]
    fn long_and_generated_files_are_closed_at_first() {
        let row = |path: &str, added| {
            let mut row = row(path, Kind::Modified);
            row.file.added = added;
            row
        };
        let rows = [("src/a.rs", 5), ("web/yarn.lock", 5), ("src/api.generated.ts", 5), ("src/big.rs", 2_001)]
            .map(|(path, n)| row(path, n));
        assert_eq!(closed(&rows), [None, Some("Generated"), Some("Generated"), Some("Large")]);
        let many: Vec<_> = (0..12).map(|n| row(&format!("{n}.rs"), 1_900)).collect();
        assert_eq!(closed(&many).iter().filter(|c| c.is_none()).count(), 10);
        assert_eq!(closed(&many)[11], Some(""));
    }

    #[test]
    fn changed_lines_next_to_each_other_are_one_change() {
        let diff = "--- a/x\n+++ b/x\n@@ -1,3 +1,4 @@\n a\n-b\n\\ No newline at end of file\n+c\n+d\n e\n@@ -9 +10,2 @@ f\n g\n+h\n";
        let group = |old, new, removed, added| Group { old, new, removed, added };
        assert_eq!(groups(diff), [group(2, 2, 1, 2), group(10, 11, 0, 1)]);
        let changed: Vec<_> = changed(diff).into_iter().map(|c| (c.added, c.old, c.new, &diff[c.text])).collect();
        assert_eq!(changed, [(false, 2, 2, "b"), (true, 3, 2, "c"), (true, 3, 3, "d"), (true, 10, 11, "h")]);
    }

    #[test]
    fn a_session_that_edited_or_committed_is_never_said_to_have_changed_nothing() {
        let says = |edited, committed| no_files(&Compare::Session, Did { edited, committed }).1;
        assert!(says(false, false).contains("has not changed any files"));
        for (edited, committed) in [(true, false), (false, true), (true, true)] {
            assert!(!says(edited, committed).contains("has not changed"));
            assert_eq!(says(edited, committed).contains("commits"), committed);
        }
    }

    #[test]
    fn a_row_reads_as_a_sentence() {
        assert_eq!(row("src/a.rs", Kind::Added).label(), "src/a.rs, added, 2 added");
        let mut renamed = row("b.rs", Kind::Renamed).file;
        (renamed.old_path, renamed.removed) = (Some("a.rs".into()), 1);
        assert_eq!(Row::new(renamed).label(), "b.rs, renamed from a.rs, 2 added, 1 removed");
    }

    #[test]
    fn the_top_line_is_followed_when_lines_above_it_change() {
        let lines = [(1, "}"), (8, "fn b() {"), (9, "}"), (30, "fn b() {")];
        assert_eq!(same_line(5, "fn b() {", lines.into_iter()), Some(8));
        assert_eq!(same_line(10, "gone", lines.into_iter()), Some(9));
        assert_eq!(same_line(10, "gone", [].into_iter()), None);
    }

    #[test]
    fn an_edited_file_finds_its_row_however_its_path_is_written() {
        let rows = ["cart.rs", "src/cart.rs", "tests/cart.rs", "src/smart.rs"].map(|path| row(path, Kind::Modified));
        let found = ["src/cart.rs", "/work/shop/tests/cart.rs", "src\\cart.rs", "cart.rs", "art.rs", "README.md"]
            .map(|path| row_of(rows.iter(), path));
        assert_eq!(found, [Some(1), Some(2), Some(1), Some(0), None, None]);
    }
}
