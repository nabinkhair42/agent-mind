//! Only `worktrees` writes. The repository is untrusted, so every program its settings can name is switched off.

mod error;
mod parse;
mod repo;
mod run;

pub use error::{Error, Res};
pub use parse::{is_branch, is_id, visible, whole};
use parse::{measure, os_path, parse_list, split, tidy};
use repo::{COMMAND_CHARS, Repo, owned};
use run::{Out, line};

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub mod worktrees;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Scope {
    /// The same as `Branch` in this crate. Whoever knows the session's commits and edits asks `session_scope` first.
    Session,
    /// Including new files.
    Uncommitted,
    /// Everything on this branch since it left the default branch, committed or not.
    Branch,
    /// The same since it left this branch, which is a full name from `others`. An older AgentMind does not know it.
    Against(String),
    /// A full or shortened commit id.
    Commit(String),
    /// Without `to`, to the files on disk. Only `session_scope` and `of_session` make it.
    #[serde(skip)]
    Between { from: String, to: Option<String> },
    /// Not from git: the diffs by path, as somebody else found them.
    #[serde(skip)]
    Known(Arc<HashMap<String, Diff>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    /// With forward slashes. The exact name, so pass it through `visible` before drawing it. Ends with a slash for an
    /// untracked repository inside this one, which has no diff.
    pub path: String,
    pub old_path: Option<String>,
    pub kind: Kind,
    pub added: u32,
    pub removed: u32,
    /// Also true for a text file over 64 MB, which is not read line by line.
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

/// A line with neither number is a note, such as "\\ No newline at end of file".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// Already passed through `visible`. A carriage return at the end is shown as ␍ when the diff mixes line endings.
    #[serde(deserialize_with = "shown")]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hunk {
    /// "@@ -1,3 +1,4 @@", or a sentence about a changed file mode, which has no lines.
    #[serde(deserialize_with = "shown")]
    pub heading: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    pub cut: bool,
}

/// How far a commit went, as git knows it without the network.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Went {
    GitHub,
    /// The repository has a remote on GitHub, and this commit is on none.
    OnlyHere,
    /// To a remote that is not on GitHub.
    Pushed,
    NotPushed,
}

/// What git knows about the branches and the commits of a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Around {
    /// As `others` has them, or why there is nothing to compare.
    pub branches: Result<Vec<String>, String>,
    /// By the ids that the graph has. Without those that are not in the repository.
    pub commits: Vec<(String, Went)>,
}

/// Another computer may not have run `visible`, and doing it twice changes nothing.
fn shown<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    String::deserialize(from).map(|text| visible(&text))
}

const LIST_BYTES: usize = 32 << 20;
const LIST_FILES: usize = 50_000;
/// All names of `files` together, so that the list fits in an answer to another computer.
const NAME_BYTES: usize = 4 << 20;
const WALK: Duration = Duration::from_secs(3);
const DIFF_BYTES: usize = 4 << 20;
const TOGETHER_BYTES: usize = 32 << 20;
/// More lines around a change than any file has, so that the unchanged ones can be shown too.
const WHOLE_FILE: &str = "--unified=10000000";
const NEAR_CHANGES: &str = "--unified=3";

const DIFF: [&str; 9] = [
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "--submodule=short",
    // Looking for edits inside a submodule would run git there, under that repository's own settings.
    "--ignore-submodules=dirty",
    "--find-renames",
    "--inter-hunk-context=0",
];

pub fn changed_files(folder: &Path, scope: &Scope) -> Res<Vec<FileChange>> {
    let repo = Repo::open(folder)?;
    let (base, target) = repo.range(scope)?;
    changed_in(&repo, &base, target.as_deref())
}

/// The files of one session, and what was compared to find them. Whoever asks for their diffs passes that on, so that they
/// begin at the same commit and git need not look for it again. `commits` and `edited` are as in `session_scope`.
pub fn of_session(folder: &Path, commits: &[String], edited: &[String]) -> Res<(Scope, Vec<FileChange>)> {
    let repo = Repo::open(folder)?;
    let (from, to) = repo.range(&scope_in(&repo, folder, commits, edited)?)?;
    let files = edited_in(&repo, folder, changed_in(&repo, &from, to.as_deref())?, edited);
    Ok((Scope::Between { from, to }, files))
}

fn changed_in(repo: &Repo, base: &str, target: Option<&str>) -> Res<Vec<FileChange>> {
    let mut args = DIFF.to_vec();
    args.extend(["--raw", "--numstat", "-z", base]);
    args.extend(target);
    args.push("--");
    let listed = repo.need(&args, LIST_BYTES)?;
    let untracked = match target {
        None => repo.need(&["ls-files", "--others", "--exclude-standard", "-z"], LIST_BYTES)?,
        Some(_) => Out::default(),
    };
    let new_files = || untracked.out.split(|b| *b == 0).filter(|name| !name.is_empty());
    let mut files = parse_list(&listed.out);
    if listed.cut || untracked.cut || files.len() + new_files().count() > LIST_FILES {
        return Err(format!(
            "More than {LIST_FILES} files changed, which is too many to list. If they are generated files, add their folder to .gitignore."
        )
        .into());
    }
    files.extend(new_files().map(|name| {
        let (added, binary) = measure(&repo.root.join(os_path(name))).unwrap_or_default();
        let path = String::from_utf8_lossy(name).into_owned();
        FileChange { path, old_path: None, kind: Kind::Added, added, removed: 0, binary }
    }));
    // One that git ignores since then is not deleted. One that it does not ignore stands there as a new file too.
    let there = |path: &str| repo.root.join(path).symlink_metadata().is_ok_and(|file| !file.is_dir());
    let listed = |path: &str| new_files().any(|name| name == path.as_bytes());
    files.retain(|file| target.is_some() || file.kind != Kind::Deleted || !there(&file.path) || listed(&file.path));
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Tracked ones, and new ones that git does not ignore. Without git, what lies there. None that `visible` changes.
// shortcut: leaves out what is over `LIST_FILES` or `NAME_BYTES`, let git filter by what was typed if projects get there.
pub fn files(folder: &Path) -> Res<Vec<String>> {
    if !folder.is_dir() {
        return Err(format!("The folder {} does not exist.", visible(&folder.to_string_lossy())).into());
    }
    match Repo::open(folder) {
        Ok(repo) => repo.files(folder),
        Err(_) => Ok(short_enough(walk(folder).0)),
    }
}

/// What `files` leaves out: what git ignores, and without git the hidden folders. A folder ends with a slash. Only of those
/// in `open` it says what lies in them, and not what lies deeper. Never what is in `.git`.
pub fn ignored(folder: &Path, open: &[String]) -> Res<Vec<String>> {
    let mut found = match Repo::open(folder) {
        Ok(repo) => {
            let here = Repo { root: folder.to_path_buf(), ..repo };
            let args = ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory", "--"];
            names(&here.need(&args, LIST_BYTES)?)
        }
        Err(_) => walk(folder).1,
    };
    // So git says that it ignores this folder itself.
    let itself = found.iter().any(|path| path == "./").then(String::new);
    for within in itself.iter().chain(open) {
        found.extend(directly_in(folder, within));
    }
    found.retain(|path| !path.split('/').any(|part| part.eq_ignore_ascii_case(".git")));
    found.sort_unstable();
    found.dedup();
    Ok(short_enough(found))
}

fn directly_in(folder: &Path, within: &str) -> Vec<String> {
    // On Windows a path can name another computer, and looking connects to it.
    if !within.is_empty() && !is_inside(within) {
        return Vec::new();
    }
    let place = folder.join(within);
    let real = |path: &Path| path.canonicalize().ok();
    if !real(&place).zip(real(folder)).is_some_and(|(place, folder)| place.starts_with(folder)) {
        return Vec::new();
    }
    let above = if within.is_empty() { String::new() } else { format!("{within}/") };
    let entries = std::fs::read_dir(place).into_iter().flatten().flatten();
    let named = entries.filter_map(|entry| {
        let end = if entry.file_type().ok()?.is_dir() { "/" } else { "" };
        Some(format!("{above}{}{end}", entry.file_name().into_string().ok()?))
    });
    named.collect()
}

/// What was cut off can end in the middle of a name.
fn names(listed: &Out) -> Vec<String> {
    split(&listed.out[..listed.out.iter().rposition(|b| *b == 0).unwrap_or(0)])
}

fn short_enough(listed: Vec<String>) -> Vec<String> {
    let mut room = NAME_BYTES;
    listed
        .into_iter()
        .filter(|path| is_inside(path) && visible(path) == *path)
        .take(LIST_FILES)
        .take_while(|path| {
            room = room.saturating_sub(path.len() + 3);
            room > 0
        })
        .collect()
}

impl Repo {
    fn files(self, folder: &Path) -> Res<Vec<String>> {
        // From here git lists only this folder, and names each file relative to it.
        let here = Repo { root: folder.to_path_buf(), ..self };
        let list = |what: &[&str]| here.need(&[&["ls-files", "-z"], what, &["--"]].concat(), LIST_BYTES);
        let (listed, gone) =
            (list(&["--cached", "--others", "--exclude-standard", "--deduplicate"])?, list(&["--deleted"])?);
        let gone: HashSet<String> = split(&gone.out).into_iter().collect();
        let mut files = names(&listed);
        files.retain(|path| !path.ends_with('/') && !gone.contains(path));
        Ok(short_enough(files))
    }
}

/// Whether `files` probably left some out.
pub fn is_full(files: &[String]) -> bool {
    files.len() >= LIST_FILES || files.iter().map(|path| path.len() + 3).sum::<usize>() + 1024 > NAME_BYTES
}

/// The files, the nearest first, and the hidden folders, which it does not go into. Follows no links.
fn walk(folder: &Path) -> (Vec<String>, Vec<String>) {
    let begun = Instant::now();
    // A folder that holds the person's whole home is no project, and macOS asks the person about some folders in there.
    let whole_home = std::env::home_dir().is_some_and(|home| home.starts_with(folder));
    let (mut found, mut hidden, mut next) = (Vec::new(), Vec::new(), VecDeque::from([String::new()]));
    while let Some(within) = next.pop_front() {
        let mut entries: Vec<_> = std::fs::read_dir(folder.join(&within)).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if found.len() >= LIST_FILES || begun.elapsed() > WALK {
                return (found, hidden);
            }
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else { continue };
            if kind.is_file() {
                found.push(format!("{within}{name}"));
            } else if kind.is_dir() && !whole_home {
                let path = format!("{within}{name}/");
                if name.starts_with('.') { hidden.push(path) } else { next.push_back(path) }
            }
        }
    }
    (found, hidden)
}

pub fn diff(folder: &Path, scope: &Scope, file: &FileChange) -> Res<Diff> {
    if let Scope::Known(known) = scope {
        return known.get(&file.path).cloned().ok_or("This file has no changes.".into());
    }
    inside(file)?;
    let repo = Repo::open(folder)?;
    let (base, target) = repo.range(scope)?;
    repo.diff(&base, target.as_deref(), file)
}

/// The branch that is checked out, and the one that "since it left" means. Without a branch the first is a commit's id.
pub fn branches(folder: &Path) -> Res<(String, String)> {
    let repo = Repo::open(folder)?;
    let base = short_name(&repo.branch_start()?.1).to_string();
    let current = line(&repo.git(&["symbolic-ref", "--quiet", "--short", "HEAD"], LIST_BYTES)?.out);
    let current =
        if current.is_empty() { line(&repo.need(&["rev-parse", "--short", "HEAD"], LIST_BYTES)?.out) } else { current };
    Ok((current, base))
}

/// Whether all work that is committed in `folder` is in the branch that `branches` compares with, also after a rebase or a
/// squash. None when git cannot say.
pub fn merged(folder: &Path) -> Res<Option<bool>> {
    let repo = Repo::open(folder)?;
    let Ok((_, base)) = repo.branch_start() else { return Ok(None) };
    let yes = |args: &[&str]| -> Res<Option<Out>> {
        let out = repo.git(args, LIST_BYTES)?;
        Ok(Some(out).filter(|out| !out.cut && matches!(out.code, Some(0 | 1))))
    };
    let Some(ancestor) = yes(&["merge-base", "--is-ancestor", "HEAD", &base])? else { return Ok(None) };
    if ancestor.code == Some(0) {
        return Ok(Some(true));
    }
    // A "-" stands before each commit whose change is in the base already, which a rebase leaves.
    let Some(cherry) = yes(&["cherry", &base, "HEAD"])?.filter(|out| out.code == Some(0)) else { return Ok(None) };
    if String::from_utf8_lossy(&cherry.out).lines().all(|commit| commit.starts_with("- ")) {
        return Ok(Some(true));
    }
    // A squash is one new commit: then a merge into the base changes nothing. Git knows `--write-tree` since 2.38.
    let Some(tree) = yes(&["merge-tree", "--write-tree", &base, "HEAD"])? else { return Ok(None) };
    let base_tree = repo.need(&["rev-parse", &format!("{base}^{{tree}}")], LIST_BYTES)?;
    Ok(Some(tree.code == Some(0) && tree.out.split(|b| *b == b'\n').next() == Some(line(&base_tree.out).as_bytes())))
}

fn short_name(branch: &str) -> &str {
    ["refs/heads/", "refs/remotes/"].iter().find_map(|kind| branch.strip_prefix(kind)).unwrap_or(branch)
}

/// Full names for `Scope::Against`, without the branch that is checked out: the one of `Scope::Branch`, then the latest.
pub fn others(folder: &Path) -> Res<Vec<String>> {
    let mut all = worktrees::starts(folder)?;
    let current = all.remove(0);
    let base = Repo::open(folder)?.branch_start().map(|(_, base)| base).ok();
    all.retain(|name| base.as_ref() != Some(name));
    Ok(base.filter(|base| *base != current).into_iter().chain(all).collect())
}

pub fn went(folder: &Path, commits: &[String]) -> Res<Vec<(String, Went)>> {
    let ids: Vec<&str> = commits.iter().map(String::as_str).filter(|id| is_id(id)).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let repo = Repo::open(folder)?;
    let found = repo.known(&ids)?;
    let own = owned(&found);
    // It ends with 1 when there is no remote.
    let remotes = repo.git(&["config", "-z", "--get-regexp", r"^remote\..*\.url$"], LIST_BYTES)?;
    let remotes = String::from_utf8_lossy(&remotes.out);
    // shortcut: an address that the person's ssh settings rename is not known as GitHub, read those if people miss it.
    let on_github = |entry: &&str| entry.contains("github.com/") || entry.contains("github.com:");
    let names = remotes.split('\0').filter(on_github).filter_map(|entry| entry.lines().next());
    let names: Vec<&str> = names.filter_map(|key| key.strip_prefix("remote.")?.strip_suffix(".url")).collect();
    let mut github = HashSet::new();
    for name in &names {
        github.extend(repo.part_of(&format!("--remotes={name}"), &own)?);
    }
    let pushed: HashSet<_> = repo.part_of("--remotes", &own)?.into_iter().collect();
    let state = |commit| match () {
        _ if github.contains(commit) => Went::GitHub,
        _ if pushed.contains(commit) => Went::Pushed,
        _ if names.is_empty() => Went::NotPushed,
        _ => Went::OnlyHere,
    };
    let known =
        ids.iter().filter_map(|id| Some((id.to_string(), state(own.iter().find(|(full, _)| full.starts_with(id))?))));
    Ok(known.collect())
}

/// Much faster than one `diff` after the other. A diff has the whole file where that is not too much.
pub fn diffs(folder: &Path, scope: &Scope, files: &[FileChange]) -> Res<Vec<Result<Diff, String>>> {
    if let Scope::Known(_) = scope {
        return Ok(files.iter().map(|file| diff(folder, scope, file).map_err(|e| e.to_string())).collect());
    }
    let repo = Repo::open(folder)?;
    let (base, target) = repo.range(scope)?;
    let untracked = match target {
        None => repo.need(&["ls-files", "--others", "--exclude-standard", "-z"], LIST_BYTES)?.out,
        Some(_) => Vec::new(),
    };
    let untracked: HashSet<_> = untracked.split(|b| *b == 0).map(String::from_utf8_lossy).collect();
    let mut found: Vec<Option<Diff>> = vec![None; files.len()];
    for context in [WHOLE_FILE, NEAR_CHANGES] {
        let missing: Vec<usize> = (0..files.len())
            .filter(|ix| {
                found[*ix].is_none() && !untracked.contains(files[*ix].path.as_str()) && inside(&files[*ix]).is_ok()
            })
            .collect();
        let mut rest = &missing[..];
        while !rest.is_empty() {
            let mut chars = 0;
            let fits = rest.iter().take_while(|ix| {
                chars += files[**ix].path.len() + files[**ix].old_path.as_ref().map_or(0, String::len) + 32;
                chars <= COMMAND_CHARS
            });
            let (now, later) = rest.split_at(fits.count().max(1));
            repo.together(&base, target.as_deref(), files, now, context, &mut found)?;
            rest = later;
        }
    }
    // New files, odd names and very large changes need a git of their own.
    let missing: Vec<usize> = (0..files.len()).filter(|ix| found[*ix].is_none()).collect();
    let (next, alone) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    thread::scope(|scope| {
        for _ in 0..missing.len().min(8) {
            scope.spawn(|| {
                while let Some(&ix) = missing.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let diff = inside(&files[ix]).and_then(|_| repo.diff(&base, target.as_deref(), &files[ix]));
                    alone.lock().expect("no thread panics with it").push((ix, diff.map_err(|e| e.to_string())));
                }
            });
        }
    });
    let mut all: Vec<Result<Diff, String>> = found.into_iter().map(|diff| Ok(diff.unwrap_or_default())).collect();
    for (ix, diff) in alone.into_inner().expect("no thread panics with it") {
        all[ix] = diff;
    }
    Ok(all)
}

/// The request may come from another computer. An empty path would match every file.
fn inside(file: &FileChange) -> Res<()> {
    for path in std::iter::once(&file.path).chain(&file.old_path) {
        if !is_inside(path) {
            return Err(format!("\"{}\" is not a path inside this repository.", visible(path)).into());
        }
    }
    Ok(())
}

pub fn is_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

/// `commits` are its own, the newest first; some may be gone, or in another repository. After a push or a merge it
/// begins before the first of them, and has what others changed since then in the same files.
pub fn session_scope(folder: &Path, commits: &[String], edited: &[String]) -> Res<Scope> {
    scope_in(&Repo::open(folder)?, folder, commits, edited)
}

fn scope_in(repo: &Repo, folder: &Path, commits: &[String], edited: &[String]) -> Res<Scope> {
    let ids: Vec<&str> = commits.iter().map(String::as_str).filter(|id| is_id(id)).collect();
    if ids.is_empty() {
        return Ok(Scope::Session);
    }
    if repo.commit("HEAD")?.is_none() {
        return Ok(Scope::Session);
    }
    let found = repo.known(&ids)?;
    let own = owned(&found);
    if own.is_empty() {
        return Ok(Scope::Session);
    }

    let base = repo.branch_start().map_or("HEAD".to_string(), |(commit, _)| commit);
    let mut part = repo.part_of(&base, &own)?;
    let mut to = None;
    if part.is_empty() {
        let edits = || {
            let (head, _) = repo.range(&Scope::Uncommitted)?;
            Ok::<_, Error>(edited_in(repo, folder, changed_in(repo, &head, None)?, edited))
        };
        if !repo.part_of("HEAD", &own)?.is_empty() || !edits()?.is_empty() {
            return Ok(Scope::Session);
        }
        // Another branch is checked out, or a rebase or squash made new commits of these. The old ones still say it.
        // shortcut: of commits on several branches only the newest one's branch is shown; join them if people miss it.
        let Some(newest) = repo.newest_tip(&own)? else { return Ok(Scope::Session) };
        part = repo.part_of(newest, &own)?;
        to = Some(newest.to_string());
    }
    Ok(repo.before(&part)?.map_or(Scope::Session, |from| Scope::Between { from, to }))
}

/// For a session whose own folder is gone: only what its commits hold, never the files on disk, which are not its own.
pub fn committed_scope(folder: &Path, commits: &[String]) -> Res<Option<Scope>> {
    let ids: Vec<&str> = commits.iter().map(String::as_str).filter(|id| is_id(id)).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let repo = Repo::open(folder)?;
    let found = repo.known(&ids)?;
    let own = owned(&found);
    let Some(newest) = repo.newest_tip(&own)? else { return Ok(None) };
    let from = repo.before(&repo.part_of(newest, &own)?)?;
    Ok(Some(from.map_or_else(|| Scope::Commit(newest.into()), |from| Scope::Between { from, to: Some(newest.into()) })))
}

/// `edited` holds paths as the graph stores them: relative to the repository or to the session's folder, or absolute
/// with or without the leading slash.
// shortcut: in a session folder below the root, "src/a.rs" can mean two files and both are kept; read it only as
// relative to the root once no graph holds paths relative to the folder.
pub fn session_files(folder: &Path, files: Vec<FileChange>, edited: &[String]) -> Res<Vec<FileChange>> {
    Ok(edited_in(&Repo::open(folder)?, folder, files, edited))
}

fn edited_in(repo: &Repo, folder: &Path, files: Vec<FileChange>, edited: &[String]) -> Vec<FileChange> {
    let Repo { root, prefix, .. } = repo;
    // The session may have reached the repository through a symlink, so accept that spelling of its root as well.
    let roots = [Some(root.as_path()), folder.ancestors().nth(prefix.matches('/').count())];
    let roots: Vec<String> = roots.into_iter().flatten().filter_map(|r| tidy(&r.to_string_lossy())).collect();

    let mut touched = HashSet::new();
    for path in edited {
        let absolute = tidy(path).and_then(|path| {
            roots.iter().find_map(|root| path.strip_prefix(root.as_str())?.strip_prefix('/').map(String::from))
        });
        let meant = match absolute {
            Some(path) => [Some(path), None],
            None => [tidy(path), tidy(&format!("{prefix}{path}"))],
        };
        for path in meant.into_iter().flatten() {
            // Folders too: a submodule or an untracked repository is listed as one entry for everything inside it.
            touched.extend(path.match_indices('/').map(|(i, _)| path[..i].to_string()));
            touched.insert(path);
        }
    }
    let hit = |path: &str| touched.contains(path.trim_end_matches('/'));
    files.into_iter().filter(|f| hit(&f.path) || f.old_path.as_deref().is_some_and(hit)).collect()
}

#[cfg(test)]
mod tests;
