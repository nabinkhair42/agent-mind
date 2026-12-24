//! What the changes panel says, and which line it stays at. No window code.

use agentmind_desktop::app::{Compare, FileChange, Kind, shown_path};
use agentmind_desktop::secrets::hide;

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
        let path = hide(&shown_path(&file.path));
        // An untracked project inside this one ends with a slash, which belongs to its name.
        let split = path.trim_end_matches('/').rfind('/').map_or(0, |ix| ix + 1);
        let from = file.old_path.as_deref().map(|p| hide(&shown_path(p)));
        Self { name: path[split..].into(), folder: path[..split].trim_end_matches('/').into(), from, file }
    }

    pub fn path(&self) -> String {
        if self.folder.is_empty() { self.name.clone() } else { format!("{}/{}", self.folder, self.name) }
    }

    /// The whole row as a sentence, for screen readers and the tooltip.
    pub fn label(&self) -> String {
        let mut label = format!("{}, {}", self.path(), kind(self.file.kind).1);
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
            Some("This is a binary file, or a very large one, so it has no lines to show.")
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

/// The letter git uses, and the word it stands for.
pub fn kind(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Added => ("A", "added"),
        Kind::Modified => ("M", "modified"),
        Kind::Deleted => ("D", "deleted"),
        Kind::Renamed => ("R", "renamed"),
    }
}

pub fn no_files(compare: &Compare) -> &'static str {
    match compare {
        Compare::Session => "This session has not changed any files.",
        Compare::Uncommitted => "Everything is committed.",
        Compare::Branch => "This branch has not changed any files.",
        Compare::Commit(_) => "This commit did not change any files.",
    }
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
    fn notes_about_the_file_are_not_those_about_its_lines() {
        let notes = "\\ File mode changed.\n\\ Now a link.\n";
        assert_eq!(about_file(&format!("--- a/x\n+++ b/x\n{notes}")), Some("File mode changed. Now a link.".into()));
        assert_eq!(about_file("--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n"), None);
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
}
