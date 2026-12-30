//! Everything here runs in the background.

use super::words::{self, Changed, Group, Row};
use crate::ui::secret::{self, Cover};
use agentmind_desktop::app::{App, Compare, Diff, FileChange, Size};
use gpui_kit::SharedString;
use gpui_kit::component::diff::{DiffFile, DiffParseOptions};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, PartialEq)]
pub enum Of {
    Session(String),
    /// A project's folder on this computer. Without a session there is only what is not committed.
    Folder(PathBuf),
}

#[derive(Clone)]
pub struct File {
    pub row: Row,
    pub diff: DiffFile,
    pub body: Body,
    /// Closed at first, and this word says why.
    pub closed: Option<&'static str>,
    /// What git says about the file itself, such as a new mode.
    pub about: Option<SharedString>,
    pub cut: bool,
    pub groups: Vec<Group>,
    pub changed: Vec<Changed>,
    pub covers: Vec<Cover>,
    /// The highest line number.
    last: usize,
    text: String,
}

impl File {
    pub fn changed(&self, added: bool, number: usize) -> Option<&Changed> {
        let of = |c: &Changed| if added { c.new } else { c.old };
        let rest = &self.changed[self.changed.partition_point(|c| of(c) < number)..];
        rest.iter().take_while(|c| of(c) == number).find(|c| c.added == added)
    }

    pub fn text(&self, line: &Changed) -> &str {
        &self.text[line.text.clone()]
    }
}

#[derive(Clone, PartialEq)]
pub enum Body {
    Waiting,
    Lines,
    Nothing(SharedString),
    Failed(SharedString),
}

#[derive(Clone, Default)]
pub struct Shown {
    pub files: Vec<File>,
    /// Where each file is, by the name its diff has.
    pub places: HashMap<SharedString, usize>,
    pub added: usize,
    pub removed: usize,
    pub digits: usize,
    /// Why these are the changes of the session itself and not all changes.
    pub own: Option<SharedString>,
}

impl Shown {
    fn new(files: Vec<File>) -> Self {
        let sum = |count: fn(&Row) -> u32| files.iter().map(|f| count(&f.row) as usize).sum();
        let (added, removed) = (sum(|r| r.file.added), sum(|r| r.file.removed));
        let places = files.iter().enumerate().rev().map(|(ix, f)| (f.diff.path().clone(), ix)).collect();
        let digits = files.iter().map(|f| f.last.max(1).ilog10() as usize + 1).max().unwrap_or(1);
        Self { files, places, added, removed, digits, own: None }
    }

    pub fn file(&self, path: &str) -> Option<&File> {
        self.files.get(*self.places.get(path)?)
    }

    pub fn same(&self, other: &Self) -> bool {
        let same = |(a, b): (&File, &File)| a.row == b.row && a.body == b.body && a.text == b.text && a.cut == b.cut;
        self.own == other.own && self.files.len() == other.files.len() && self.files.iter().zip(&other.files).all(same)
    }
}

/// The second is `Shown::own`: a folder that is gone or has no git has nothing to compare, but the session changed files.
pub fn changed(backend: &App, of: &Of, compare: &Compare) -> Result<(Vec<FileChange>, Option<String>), String> {
    let session = match of {
        Of::Session(session) => session,
        Of::Folder(folder) => return Ok((App::uncommitted(folder)?, None)),
    };
    let found = backend.changed_files(session, compare);
    if let Err(why) = &found
        && *compare == Compare::Branch
        && let Ok(own) = backend.changed_files(session, &Compare::Session)
        && !own.is_empty()
    {
        return Ok((own, Some(why.clone())));
    }
    Ok((found?, None))
}

pub fn size(files: &[FileChange]) -> Size {
    let sum = |count: fn(&FileChange) -> u32| files.iter().map(|file| count(file) as usize).sum();
    Size { files: files.len(), added: sum(|file| file.added), removed: sum(|file| file.removed) }
}

/// The changed files without their lines, and which of them are to be read. `open` has those that a person opened.
pub fn list(backend: &App, of: &Of, compare: &Compare, open: &HashSet<String>) -> Result<(Shown, Vec<usize>), String> {
    let (files, own) = changed(backend, of, compare)?;
    let rows: Vec<Row> = files.into_iter().map(Row::new).collect();
    let closed = words::closed(&rows);
    let files: Vec<File> = rows.into_iter().zip(closed).map(|(row, closed)| waiting(row, closed)).collect();
    let wanted = |f: &File| f.body == Body::Waiting && (f.closed.is_none() || open.contains(&f.row.file.path));
    let wanted = (0..files.len()).filter(|ix| wanted(&files[*ix])).collect();
    Ok((Shown { own: own.map(|why| words::instead(&why).into()), ..Shown::new(files) }, wanted))
}

pub fn fill(shown: &mut Shown, wanted: &[usize], backend: &App, of: &Of, compare: &Compare) -> Result<(), String> {
    if wanted.is_empty() {
        return Ok(());
    }
    let changes: Vec<FileChange> = wanted.iter().map(|ix| shown.files[*ix].row.file.clone()).collect();
    let diffs = match of {
        Of::Session(session) => {
            backend.diffs(session, if shown.own.is_some() { &Compare::Session } else { compare }, &changes)?
        }
        Of::Folder(folder) => App::uncommitted_diffs(folder, &changes)?,
    };
    for (ix, diff) in wanted.iter().zip(diffs) {
        read(&mut shown.files[*ix], diff);
    }
    *shown = Shown { own: shown.own.take(), ..Shown::new(std::mem::take(&mut shown.files)) };
    Ok(())
}

fn waiting(row: Row, closed: Option<&'static str>) -> File {
    let (path, name) = (row.path(), format!("file {}", row.file.path.len()));
    let empty = |path: &str| DiffFile::parse(&format!("--- a/{path}\n+++ b/{path}\n")).ok()?.into_iter().next();
    let diff = empty(&path).or_else(|| empty(&name)).expect("a diff without lines is a diff");
    let body = row.no_lines().map_or(Body::Waiting, |why| Body::Nothing(why.into()));
    File {
        row,
        diff,
        body,
        closed,
        about: None,
        cut: false,
        groups: Vec::new(),
        changed: Vec::new(),
        covers: Vec::new(),
        last: 0,
        text: String::new(),
    }
}

fn read(file: &mut File, diff: Result<Diff, String>) {
    let diff = match diff {
        Ok(diff) => diff,
        Err(why) => return file.body = Body::Failed(why.into()),
    };
    let about = words::about_file(&diff.text);
    if !diff.text.contains("\n@@") {
        return file.body = Body::Nothing(about.unwrap_or(file.row.no_changed_lines().into()).into());
    }
    let (text, covers) = secret::in_diff(file.diff.path(), &diff.text);
    let options = DiffParseOptions::new().truncated_hunks(true);
    match DiffFile::parse_with(&text, options).ok().and_then(|files| files.into_iter().next()) {
        Some(lines) => (file.diff, file.body) = (lines, Body::Lines),
        None => return file.body = Body::Failed("AgentMind does not understand what git said about this file.".into()),
    }
    file.about = about.map(Into::into);
    file.cut = diff.cut;
    file.groups = words::groups(&text);
    file.last = words::lines(&text)
        .map(|line| match line.mark {
            "-" => line.old,
            "+" => line.new,
            _ => line.old.max(line.new),
        })
        .max()
        .unwrap_or(0);
    file.changed = words::changed(&text);
    file.covers = covers;
    file.text = text;
}
