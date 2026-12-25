//! What changed in a session's project folder, read from git.
//!
//! Only `worktrees` writes. The repository is untrusted, so every program its settings can name is switched off (see `Repo`).

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub mod worktrees;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Scope {
    /// The same as `Branch` in this crate. Whoever knows the session's commits and edits asks `session_scope` first, and
    /// passes the list on to `session_files`.
    Session,
    /// Everything not committed yet, including new files.
    Uncommitted,
    /// Everything on this branch since it left the default branch, committed or not.
    Branch,
    /// A full or shortened commit id.
    Commit(String),
    /// From one commit to another, or to the files on disk. Only `session_scope` makes it, and it is never sent.
    #[serde(skip)]
    Between { from: String, to: Option<String> },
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
    /// Relative to the repository, always with forward slashes. This is the exact name, needed to ask for the
    /// diff, so pass it through `visible` before drawing it. Ends with a slash for an untracked repository
    /// inside this one, which has no diff.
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
    /// Already passed through `visible`. A carriage return at the end is shown as ␍, but only when the diff mixes
    /// line endings; when every line has one it is left out.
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
    /// True when the file was too large to show completely.
    pub cut: bool,
}

/// Another computer may not have run `visible`, and doing it twice changes nothing.
fn shown<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    String::deserialize(from).map(|text| visible(&text))
}

const TIMEOUT: Duration = Duration::from_secs(20);
const LIST_BYTES: usize = 32 << 20;
const LIST_FILES: usize = 50_000;
/// All names of `files` together, so that the list fits in an answer to another computer.
const NAME_BYTES: usize = 4 << 20;
/// How long `files` looks around without git.
const WALK: Duration = Duration::from_secs(3);
const DIFF_BYTES: usize = 4 << 20;
const DIFF_LINES: usize = 20_000;
const LINE_CHARS: usize = 4_000;
const BIG_FILE: u64 = 64 << 20;
/// How much one git may say about many files at once.
const TOGETHER_BYTES: usize = 32 << 20;
/// Windows takes about 32,000 characters in one command.
const COMMAND_CHARS: usize = 16_000;
/// How many commits one command names. An id has at most 64 characters.
const COMMAND_IDS: usize = COMMAND_CHARS / 80;
const _: () = assert!(COMMAND_IDS * 65 + 200 < COMMAND_CHARS);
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
    let mut args = DIFF.to_vec();
    args.extend(["--raw", "--numstat", "-z", &base]);
    args.extend(target.as_deref());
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
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The files in a project's folder, relative to it and with forward slashes: those git tracks, and new ones it does not
/// ignore. Without git, what lies there. Names that cannot be shown as they are, are left out.
// shortcut: leaves out what is over `LIST_FILES` or `NAME_BYTES`, let git filter by what was typed if projects get there.
pub fn files(folder: &Path) -> Res<Vec<String>> {
    if !folder.is_dir() {
        return Err(format!("The folder {} does not exist.", visible(&folder.to_string_lossy())).into());
    }
    let (listed, gone) = match Repo::open(folder) {
        Ok(repo) => {
            // From here git lists only this folder, and names each file relative to it.
            let here = Repo { root: folder.to_path_buf(), ..repo };
            let list = |what: &[&str]| here.need(&[&["ls-files", "-z"], what].concat(), LIST_BYTES);
            let (listed, gone) = (list(&["--cached", "--others", "--exclude-standard", "--deduplicate"])?, list(&["--deleted"])?);
            // What was cut off can end in the middle of a name.
            let whole = listed.out.iter().rposition(|b| *b == 0).unwrap_or(0);
            let names = |out: &[u8]| out.split(|b| *b == 0).filter_map(|name| String::from_utf8(name.to_vec()).ok()).collect::<Vec<_>>();
            (names(&listed.out[..whole]), names(&gone.out).into_iter().collect())
        }
        Err(_) => (walk(folder), HashSet::new()),
    };
    let mut room = NAME_BYTES;
    let named = listed.into_iter().filter(|path| is_inside(path) && !path.ends_with('/') && !gone.contains(path) && visible(path) == *path);
    Ok(named.take(LIST_FILES).take_while(|path| { room = room.saturating_sub(path.len() + 3); room > 0 }).collect())
}

/// Whether `files` probably left some out, because there are too many.
pub fn is_full(files: &[String]) -> bool {
    files.len() >= LIST_FILES || files.iter().map(|path| path.len() + 3).sum::<usize>() + 1024 > NAME_BYTES
}

/// What lies in a folder without git, the nearest first. Follows no links and leaves out hidden folders.
fn walk(folder: &Path) -> Vec<String> {
    let begun = Instant::now();
    // A folder that holds the person's whole home is no project, and macOS asks the person about some folders in there.
    let whole_home = std::env::home_dir().is_some_and(|home| home.starts_with(folder));
    let (mut found, mut next) = (Vec::new(), VecDeque::from([String::new()]));
    while let Some(within) = next.pop_front() {
        let mut entries: Vec<_> = std::fs::read_dir(folder.join(&within)).into_iter().flatten().flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if found.len() >= LIST_FILES || begun.elapsed() > WALK {
                return found;
            }
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else { continue };
            if kind.is_file() {
                found.push(format!("{within}{name}"));
            } else if kind.is_dir() && !whole_home && !name.starts_with('.') {
                next.push_back(format!("{within}{name}/"));
            }
        }
    }
    found
}

pub fn diff(folder: &Path, scope: &Scope, file: &FileChange) -> Res<Diff> {
    inside(file)?;
    let repo = Repo::open(folder)?;
    let (base, target) = repo.range(scope)?;
    repo.diff(&base, target.as_deref(), file)
}

/// The branch that is checked out, and the one that "since it left" means. Without a branch the first is a commit's id.
pub fn branches(folder: &Path) -> Res<(String, String)> {
    let repo = Repo::open(folder)?;
    let (_, base) = repo.branch_start()?;
    let base = ["refs/heads/", "refs/remotes/"].iter().find_map(|kind| base.strip_prefix(kind)).unwrap_or(&base).to_string();
    let current = line(&repo.git(&["symbolic-ref", "--quiet", "--short", "HEAD"], LIST_BYTES)?.out);
    let current = if current.is_empty() { line(&repo.need(&["rev-parse", "--short", "HEAD"], LIST_BYTES)?.out) } else { current };
    Ok((current, base))
}

/// The same for many files, in their order, and much faster than one after the other. Where it is not too much, a diff
/// has the whole file and not only the lines near a change.
pub fn diffs(folder: &Path, scope: &Scope, files: &[FileChange]) -> Res<Vec<Result<Diff, String>>> {
    let repo = Repo::open(folder)?;
    let (base, target) = repo.range(scope)?;
    let untracked = match target {
        None => repo.need(&["ls-files", "--others", "--exclude-standard", "-z"], LIST_BYTES)?.out,
        Some(_) => Vec::new(),
    };
    let untracked: HashSet<_> = untracked.split(|b| *b == 0).map(String::from_utf8_lossy).collect();
    let mut found: Vec<Option<Diff>> = vec![None; files.len()];
    for context in [WHOLE_FILE, NEAR_CHANGES] {
        let missing: Vec<usize> = (0..files.len()).filter(|ix| found[*ix].is_none() && !untracked.contains(files[*ix].path.as_str()) && inside(&files[*ix]).is_ok()).collect();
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
                    alone.lock().unwrap().push((ix, diff.map_err(|e| e.to_string())));
                }
            });
        }
    });
    let mut all: Vec<Result<Diff, String>> = found.into_iter().map(|diff| Ok(diff.unwrap_or_default())).collect();
    for (ix, diff) in alone.into_inner().unwrap() {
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

/// Whether a path stays inside the folder it is relative to.
pub fn is_inside(path: &str) -> bool {
    !path.is_empty() && !path.contains('\0') && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

/// What to compare for one session, in the list and in the diffs alike. `commits` are its own, the newest first; some may
/// be gone, or in another repository. `edited` is as in `session_files`.
///
/// Work that is not on the default branch yet is what `Branch` shows. After a push or a merge it begins before the
/// session's first commit instead, and has what others changed since then in the same files.
pub fn session_scope(folder: &Path, commits: &[String], edited: &[String]) -> Res<Scope> {
    let ids: Vec<&str> = commits.iter().map(String::as_str).filter(|id| is_id(id)).collect();
    if ids.is_empty() {
        return Ok(Scope::Session);
    }
    let repo = Repo::open(folder)?;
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
        let edits = || session_files(folder, changed_files(folder, &Scope::Uncommitted)?, edited);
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

/// The same in another checkout of the repository, for a session whose own folder is gone: only what its commits hold,
/// never the files on disk, which are not its own. None when none of the commits is there.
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

/// Keeps the files one session edited. `edited` holds paths as the graph stores them: relative to the repository
/// or to the session's folder, or absolute with or without the leading slash for a file outside that folder.
// shortcut: in a session folder below the root, "src/a.rs" can mean two files and both are kept; read it only as
// relative to the root once no graph holds paths relative to the folder.
pub fn session_files(folder: &Path, files: Vec<FileChange>, edited: &[String]) -> Res<Vec<FileChange>> {
    let Repo { root, prefix, .. } = Repo::open(folder)?;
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
    Ok(files.into_iter().filter(|f| hit(&f.path) || f.old_path.as_deref().is_some_and(hit)).collect())
}

/// Shows what would otherwise be invisible or would reorder the text around it: control characters become their
/// Unicode pictures (␀ ␛ ␡), and hidden or direction-changing characters become their code, <U+202E>. Tabs stay.
/// Bytes that are not UTF-8 have already become �.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.push(c),
            '\0'..='\x1f' => out.extend(char::from_u32(0x2400 + c as u32)),
            '\x7f' => out.push('␡'),
            '\u{80}'..='\u{9f}' | '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}' => {
                let _ = write!(out, "<U+{:04X}>", c as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Git reads much more than ids, such as searches through every commit message.
fn is_id(name: &str) -> bool {
    (4..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A commit and its first parent.
type Own<'a> = (&'a str, Option<&'a str>);

/// Reads what `Repo::known` found.
fn owned(found: &str) -> Vec<Own<'_>> {
    found.lines().map(|l| l.split_once(' ').map_or((l, None), |(id, parents)| (id, parents.split(' ').next()))).collect()
}

#[derive(Default)]
struct Out {
    code: Option<i32>,
    out: Vec<u8>,
    err: Vec<u8>,
    /// There was more output than allowed, so git was stopped.
    cut: bool,
}

struct Repo {
    root: PathBuf,
    /// From the root to the session's folder: empty, or ending with a slash.
    prefix: String,
    settings: Vec<(String, &'static str)>,
    /// In place of git's own index.
    index: Option<PathBuf>,
    /// How long one git may take.
    time: Duration,
}

impl Repo {
    fn open(folder: &Path) -> Res<Repo> {
        if !folder.is_dir() {
            return Err(format!("The folder {} does not exist.", visible(&folder.to_string_lossy())).into());
        }
        let settings = [
            ("core.fsmonitor", "false"),
            ("core.hooksPath", "/dev/null"),
            ("core.bigFileThreshold", "64m"),
            ("core.quotePath", "false"),
            ("diff.renameLimit", "1000"),
            ("diff.suppressBlankEmpty", "false"),
            ("filter.agentmind.clean", ""),
            // Only Windows looks at it: a worktree lies deeper than the project.
            ("core.longpaths", "true"),
        ];
        let settings = settings.map(|(k, v)| (k.to_string(), v)).to_vec();
        let mut repo = Repo { root: folder.to_path_buf(), prefix: String::new(), settings, index: None, time: TIMEOUT };

        // Git has no single switch for content filters or named hooks, so switch off each one by name.
        // shortcut: this includes the user's own filters, so an edited Git LFS or git-crypt file is compared with
        // its stored form; run trusted filters if people need real diffs of those.
        let named = repo.need(&["config", "--name-only", "-z", "--get-regexp", r"^(filter|hook)\."], LIST_BYTES)?;
        let named = String::from_utf8(named.out).map_err(|_| "This repository's git settings are not valid text.")?;
        let named: BTreeSet<&str> = named.split('\0').filter_map(|key| Some(key.rsplit_once('.')?.0)).collect();
        if !named.contains("filter.agentmind") {
            return Err("This version of git is too old. AgentMind needs git 2.31 or newer.".into());
        }
        for name in named {
            let off: &[_] = match name.starts_with("hook.") {
                true => &[("enabled", "false")],
                false => &[("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")],
            };
            repo.settings.extend(off.iter().map(|(key, value)| (format!("{name}.{key}"), *value)));
        }

        let place = repo.need(&["rev-parse", "--show-toplevel", "--show-prefix"], LIST_BYTES)?.out;
        let place = place.strip_suffix(b"\n").unwrap_or(&place);
        let split = place.iter().rposition(|b| *b == b'\n').unwrap_or(place.len());
        repo.root = os_path(&place[..split]);
        repo.prefix = String::from_utf8_lossy(&place[split..]).trim_start_matches('\n').to_string();
        Ok(repo)
    }

    fn git(&self, args: &[&str], limit: usize) -> Res<Out> {
        let mut cmd = Command::new("git");
        // A GIT_ variable inherited from the shell could point at another repository or name a program to run.
        for (key, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().to_uppercase().starts_with("GIT_")) {
            cmd.env_remove(key);
        }
        cmd.args(["--no-optional-locks", "--no-pager", "-C"]).arg(&self.root).args(args);
        cmd.env("LC_ALL", "C");
        // A partial clone would otherwise fetch missing files, through a command its settings can name.
        cmd.env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "");
        cmd.env("GIT_CONFIG_COUNT", self.settings.len().to_string());
        for (i, (key, value)) in self.settings.iter().enumerate() {
            cmd.env(format!("GIT_CONFIG_KEY_{i}"), key).env(format!("GIT_CONFIG_VALUE_{i}"), value);
        }
        cmd.envs(self.index.iter().map(|path| ("GIT_INDEX_FILE", path)));
        run(cmd, limit, self.time)
    }

    fn need(&self, args: &[&str], limit: usize) -> Res<Out> {
        let out = self.git(args, limit)?;
        if out.cut || out.code == Some(0) { Ok(out) } else { Err(explain(&out.err)) }
    }

    fn diff(&self, base: &str, target: Option<&str>, file: &FileChange) -> Res<Diff> {
        let only = format!(":(literal){}", file.path);
        let mut args = DIFF.to_vec();
        args.push(NEAR_CHANGES);

        if file.kind == Kind::Added && target.is_none() {
            let untracked = self.need(&["ls-files", "--others", "--exclude-standard", "-z", "--", &only], LIST_BYTES)?;
            // Exactly this file: a folder's name would match everything in it.
            if untracked.out.split(|b| *b == 0).any(|name| String::from_utf8_lossy(name) == file.path) {
                if file.path.ends_with('/') {
                    return Ok(Diff::default());
                }
                // Git would follow a link to a folder here.
                if let Ok(target) = self.root.join(&file.path).read_link() {
                    let target = target.to_string_lossy().replace('\n', "␊");
                    let out = format!("@@ -0,0 +1 @@\n+{target}\n\\ No newline at end of file\n").into_bytes();
                    return Ok(parse_diff(&Out { out, ..Out::default() }, false));
                }
                let path = format!("./{}", file.path);
                args.extend(["--no-index", "--", "/dev/null", &path]);
                let out = self.git(&args, DIFF_BYTES)?;
                // With --no-index, 1 means the files differ.
                return if out.cut || matches!(out.code, Some(0 | 1)) { Ok(parse_diff(&out, false)) } else { Err(explain(&out.err)) };
            }
        }

        // A file replaced by a folder of the same name would otherwise match everything in that folder. This is a
        // pattern because the literal "name/" would also drop a submodule of that name.
        let escaped = file.path.replace('\\', r"\\").replace('[', r"\[").replace('*', r"\*").replace('?', r"\?");
        let not_inside = format!(":(exclude,glob){escaped}/**");
        let old = file.old_path.as_ref().map(|p| format!(":(literal){p}"));
        args.push(base);
        args.extend(target);
        args.extend(["--", &only, old.as_deref().unwrap_or(&not_inside)]);
        Ok(parse_diff(&self.need(&args, DIFF_BYTES)?, old.is_some()))
    }

    /// Fills `found` for the files at `which`. Leaves out what it cannot tell apart for sure, or not completely.
    fn together(&self, base: &str, target: Option<&str>, files: &[FileChange], which: &[usize], context: &str, found: &mut [Option<Diff>]) -> Res<()> {
        let mut args: Vec<String> = DIFF.iter().chain(&["--src-prefix=a/", "--dst-prefix=b/", context, base]).map(|a| a.to_string()).collect();
        args.extend(target.map(String::from));
        args.push("--".into());
        let mut parts = HashMap::new();
        for &ix in which {
            let (path, old) = (&files[ix].path, files[ix].old_path.as_ref());
            args.extend([Some(path), old].into_iter().flatten().map(|path| format!(":(literal){path}")));
            parts.insert(format!("diff --git a/{} b/{path}\n", old.unwrap_or(path)), (ix, Vec::new()));
        }
        let out = self.need(&args.iter().map(String::as_str).collect::<Vec<_>>(), TOGETHER_BYTES)?;
        // Lines of a file start with a space or a sign, so this starts only a new file.
        let mut starts: Vec<usize> = Vec::new();
        let mut at = 0;
        for line in out.out.split_inclusive(|b| *b == b'\n') {
            if line.starts_with(b"diff --git ") {
                starts.push(at);
            }
            at += line.len();
        }
        let ends = starts.iter().skip(1).copied().chain((!out.cut).then_some(out.out.len()));
        for (start, end) in starts.iter().zip(ends) {
            let part = &out.out[*start..end];
            let header = part.split_inclusive(|b| *b == b'\n').next().unwrap_or_default();
            // A file that became a link has two parts.
            if let Some((_, text)) = std::str::from_utf8(header).ok().and_then(|header| parts.get_mut(header)) {
                text.extend_from_slice(part);
            }
        }
        for (ix, text) in parts.into_values().filter(|(_, text)| !text.is_empty()) {
            let diff = parse_diff(&Out { out: text, ..Out::default() }, files[ix].old_path.is_some());
            found[ix] = Some(diff).filter(|diff| !diff.cut);
        }
        Ok(())
    }

    fn commit(&self, name: &str) -> Res<Option<String>> {
        let name = format!("{name}^{{commit}}");
        let out = self.git(&["rev-parse", "--quiet", "--verify", "--end-of-options", &name], LIST_BYTES)?;
        Ok((out.code == Some(0)).then(|| line(&out.out)))
    }

    /// Those of the commits that are in the repository, one in each line with its parents.
    fn known(&self, ids: &[&str]) -> Res<String> {
        let mut found = String::new();
        for ids in ids.chunks(COMMAND_IDS) {
            let args = [&["rev-list", "--no-walk=unsorted", "--parents", "--ignore-missing"][..], ids].concat();
            found += &String::from_utf8_lossy(&self.need(&args, LIST_BYTES)?.out);
        }
        Ok(found)
    }

    /// Those of the commits that `tip` has in its history.
    fn part_of<'a>(&self, tip: &str, own: &[Own<'a>]) -> Res<Vec<Own<'a>>> {
        let mut outside = HashSet::new();
        for own in own.chunks(COMMAND_IDS) {
            let mut args = vec!["rev-list"];
            args.extend(own.iter().map(|(id, _)| *id));
            args.extend(["--not", tip]);
            outside.extend(String::from_utf8_lossy(&self.need(&args, LIST_BYTES)?.out).lines().map(String::from));
        }
        Ok(own.iter().filter(|(id, _)| !outside.contains(*id)).copied().collect())
    }

    /// The first of these commits that none of the others has in its history.
    fn newest_tip<'a>(&self, own: &[Own<'a>]) -> Res<Option<&'a str>> {
        let mut newest = None;
        for own in own.chunks(COMMAND_IDS) {
            let ids: Vec<&str> = newest.into_iter().chain(own.iter().map(|(id, _)| *id)).collect();
            let tips = self.need(&[&["merge-base", "--independent"][..], &ids].concat(), LIST_BYTES)?;
            let tips = String::from_utf8_lossy(&tips.out);
            newest = ids.into_iter().find(|id| tips.lines().any(|tip| tip == *id));
        }
        Ok(newest)
    }

    /// Where the parents of these commits meet, which is before all of them. None when their histories never meet.
    fn before(&self, own: &[Own]) -> Res<Option<String>> {
        let Some(parents) = own.iter().map(|(_, parent)| *parent).collect::<Option<Vec<&str>>>() else {
            return self.before_first().map(Some);
        };
        let mut start: Option<String> = None;
        for parents in parents.chunks(COMMAND_IDS) {
            let args = [&["merge-base", "--octopus"][..], start.as_deref().as_slice(), parents].concat();
            let out = self.git(&args, LIST_BYTES)?;
            if out.code != Some(0) {
                return Ok(None);
            }
            start = Some(line(&out.out));
        }
        Ok(start)
    }

    /// What a commit without a parent is compared with.
    fn before_first(&self) -> Res<String> {
        if line(&self.need(&["rev-parse", "--is-shallow-repository"], LIST_BYTES)?.out) == "true" {
            return Err("This copy of the repository is not complete. It has nothing from before the commit where these changes begin.".into());
        }
        self.empty()
    }

    /// The id of a tree without files.
    fn empty(&self) -> Res<String> {
        // Reads nothing from stdin and stores nothing; the answer depends on the repository's hash type.
        Ok(line(&self.need(&["hash-object", "-t", "tree", "--stdin"], LIST_BYTES)?.out))
    }

    /// What to compare: from the first to the second, or to the files on disk.
    fn range(&self, scope: &Scope) -> Res<(String, Option<String>)> {
        match scope {
            Scope::Uncommitted => Ok((self.commit("HEAD")?.map_or_else(|| self.empty(), Ok)?, None)),
            Scope::Session | Scope::Branch => Ok((self.branch_start()?.0, None)),
            Scope::Between { from, to } => Ok((from.clone(), to.clone())),
            Scope::Commit(name) if !is_id(name) => Err(format!("\"{}\" is not a commit id.", visible(name)).into()),
            Scope::Commit(name) => {
                let commit = self.commit(name)?;
                let commit = commit.ok_or_else(|| format!("Commit {} is not in this repository.", visible(name)))?;
                // A merge is compared with its first parent: what it brought into the branch.
                Ok((self.commit(&format!("{commit}^1"))?.map_or_else(|| self.before_first(), Ok)?, Some(commit)))
            }
        }
    }

    /// The commit where this branch left the default branch, and the full name of that branch.
    fn branch_start(&self) -> Res<(String, String)> {
        if self.commit("HEAD")?.is_none() {
            return Err("This repository has no commits yet, so there is no branch to compare.".into());
        }
        if let Some(start) = self.made_from()? {
            let out = self.git(&["merge-base", "HEAD", &start], LIST_BYTES)?;
            if out.code == Some(0) {
                return Ok((line(&out.out), start));
            }
        }
        let patterns = ["refs/remotes/*/HEAD", "refs/remotes/*/main", "refs/remotes/*/master"];
        let args = [&["for-each-ref", "--format=%(refname) %(symref)"][..], &patterns].concat();
        let refs = String::from_utf8_lossy(&self.need(&args, LIST_BYTES)?.out).into_owned();
        let refs: Vec<(&str, &str)> = refs.lines().filter_map(|l| l.split_once(' ')).collect();
        let head = |name: &str| refs.iter().find(|r| r.0.ends_with(name)).map(|r| if r.1.is_empty() { r.0 } else { r.1 });
        let remote = ["/origin/HEAD", "/HEAD", "/origin/main", "/origin/master", "/main", "/master"].into_iter().find_map(head);

        let current = line(&self.git(&["symbolic-ref", "--quiet", "HEAD"], LIST_BYTES)?.out);
        let short = remote.and_then(|r| r.splitn(4, '/').nth(3));
        let mut starts: Vec<String> = remote.map(String::from).into_iter().collect();
        for name in short.map_or(vec!["main", "master"], |s| vec![s]) {
            let local = format!("refs/heads/{name}");
            // On the default branch itself, "since it left" means since the remote copy.
            if (remote.is_none() || local != current) && self.commit(&local)?.is_some() {
                starts.push(local);
                break;
            }
        }
        if starts.is_empty() {
            return Err("There is no main or master branch to compare with.".into());
        }
        // Given both the remote and the local copy, git picks the later of the two starting points.
        let mut args = vec!["merge-base", "HEAD"];
        args.extend(starts.iter().map(String::as_str));
        let out = self.git(&args, LIST_BYTES)?;
        match out.code {
            Some(0) => Ok((line(&out.out), starts.swap_remove(0))),
            Some(1) => Err(format!("This branch shares no history with {}.", visible(&starts[0])).into()),
            _ => Err(explain(&out.err)),
        }
    }
}

fn run(mut cmd: Command, limit: usize, timeout: Duration) -> Res<Out> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // No console window.
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| {
        match e.kind() {
            io::ErrorKind::NotFound => "Git was not found. Install it to see changes.".to_string(),
            _ => format!("Git could not be started: {e}"),
        }
    })?;
    let (stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let (done, result) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout.take(limit as u64 + 1).read_to_end(&mut out);
        let _ = done.send(read.map(|_| out));
    });
    let errors = thread::spawn(move || {
        let mut err = Vec::new();
        let _ = stderr.by_ref().take(64 << 10).read_to_end(&mut err);
        let _ = io::copy(&mut stderr, &mut io::sink());
        err
    });

    let result = result.recv_timeout(timeout);
    let cut = matches!(&result, Ok(Ok(out)) if out.len() > limit);
    if cut || !matches!(result, Ok(Ok(_))) {
        let _ = child.kill();
    }
    let code = child.wait()?.code();
    let Ok(out) = result else {
        return Err(format!("Git took longer than {} seconds, so it was stopped.", timeout.as_secs()).into());
    };
    let mut out = out?;
    out.truncate(limit);
    Ok(Out { code, out, err: errors.join().unwrap_or_default(), cut })
}

fn explain(err: &[u8]) -> Box<dyn std::error::Error + Send + Sync> {
    let err = String::from_utf8_lossy(err);
    if err.contains("not a git repository") {
        return "This folder is not in a git repository, so there are no changes to show.".into();
    }
    if err.contains("must be run in a work tree") {
        return "This folder holds only git's own data, with no files to compare.".into();
    }
    if err.contains("dubious ownership") {
        return "Another user owns this repository, so git will not read it. To trust it, add it to git's safe.directory setting.".into();
    }
    let reason = err.lines().find_map(|l| l.strip_prefix("fatal: ").or(l.strip_prefix("error: ")));
    format!("Git could not read the changes: {}", visible(reason.unwrap_or("it gave no reason."))).into()
}

fn line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim_end().to_string()
}

#[cfg(unix)]
fn os_path(name: &[u8]) -> PathBuf {
    <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(name).into()
}

#[cfg(not(unix))]
fn os_path(name: &[u8]) -> PathBuf {
    String::from_utf8_lossy(name).into_owned().into()
}

/// Forward slashes, with no empty, "." or ".." parts. None when it climbs out of the top.
fn tidy(path: &str) -> Option<String> {
    let mut path = path.to_string();
    if cfg!(windows) {
        path = path.replace('\\', "/");
        if path.as_bytes().get(1) == Some(&b':') {
            path[..1].make_ascii_lowercase(); // The same drive can be written C: or c:.
        }
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Lines in a new file, and whether it is binary, judged the way git does.
fn measure(path: &Path) -> io::Result<(u32, bool)> {
    let meta = path.symlink_metadata()?;
    if meta.is_symlink() {
        return Ok((1, false)); // Its content is the path it points to.
    }
    if !meta.is_file() || meta.len() > BIG_FILE {
        return Ok((0, meta.is_file()));
    }
    let mut file = std::fs::File::open(path)?.take(BIG_FILE);
    let (mut buf, mut lines, mut last, mut seen) = (vec![0; 64 << 10], 0, b'\n', 0);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok((lines + u32::from(last != b'\n'), false));
        }
        if seen < 8000 && buf[..n.min(8000 - seen)].contains(&0) {
            return Ok((0, true));
        }
        seen += n;
        lines += buf[..n].iter().filter(|b| **b == b'\n').count() as u32;
        last = buf[n - 1];
    }
}

/// A whole file as a diff in which every line stayed the same, so that it is cut and made visible like one. None when it
/// is binary, judged the way git does.
pub fn whole(file: &[u8]) -> Option<Diff> {
    if file[..file.len().min(8000)].contains(&0) {
        return None;
    }
    let lines = || file.split_inclusive(|b| *b == b'\n');
    let count = lines().count();
    let mut out = format!("@@ -1,{count} +1,{count} @@\n").into_bytes();
    lines().for_each(|line| out.extend([b" ", line].concat()));
    if !file.ends_with(b"\n") {
        // The last line ends like the one before it, or a file from Windows would seem to mix its line endings.
        let windows = lines().rev().nth(1).is_some_and(|line| line.ends_with(b"\r\n"));
        out.extend(if windows { &b"\r\n"[..] } else { b"\n" });
    }
    Some(parse_diff(&Out { out, ..Out::default() }, false))
}

/// Reads `git diff --raw --numstat -z`: first a kind for every file, then its line counts.
fn parse_list(out: &[u8]) -> Vec<FileChange> {
    let mut parts = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    let (mut files, mut index) = (Vec::<FileChange>::new(), HashMap::<String, usize>::new());
    while let Some(part) = parts.next() {
        if part.starts_with(':') {
            let status = part.rsplit(' ').next().unwrap_or_default();
            let kind = match status.as_bytes().first() {
                Some(b'A') => Kind::Added,
                Some(b'D') => Kind::Deleted,
                Some(b'R') => Kind::Renamed,
                _ => Kind::Modified,
            };
            let old_path = if kind == Kind::Renamed { parts.next().map(|p| p.into_owned()) } else { None };
            let Some(path) = parts.next().map(|p| p.into_owned()) else { break };
            // A merge conflict can list its file twice: once as unmerged, once with the real change.
            let at = *index.entry(path.clone()).or_insert(files.len());
            let file = FileChange { path, old_path, kind, added: 0, removed: 0, binary: false };
            if at == files.len() {
                files.push(file);
            } else if status != "U" {
                files[at] = file;
            }
        } else if let [added, removed, path] = part.splitn(3, '\t').collect::<Vec<_>>()[..] {
            let path = if path.is_empty() { parts.nth(1).unwrap_or_default().into_owned() } else { path.to_string() };
            if let Some(file) = index.get(&path).map(|i| &mut files[*i]) {
                file.binary = added == "-";
                file.added += added.parse().unwrap_or(0);
                file.removed += removed.parse().unwrap_or(0);
            }
        }
    }
    files
}

/// For a renamed file only the section that renames counts; its two paths can match other files as well.
fn parse_diff(out: &Out, renamed: bool) -> Diff {
    let mut diff = Diff { hunks: Vec::new(), cut: out.cut };
    let (mut wanted, mut in_hunk, mut old_mode) = (!renamed, false, String::new());
    let (mut old, mut new, mut count) = (0, 0, 0);
    // Lines that end in a bare \n, to tell a CRLF file from one with mixed endings.
    let (mut bare, mut last_bare) = (0, false);
    for raw in out.out.split_inclusive(|b| *b == b'\n') {
        let Some(raw) = raw.strip_suffix(b"\n") else { break }; // Only output that was cut stops mid-line.
        let text = String::from_utf8_lossy(raw);
        if text.starts_with("diff --git ") {
            (wanted, in_hunk) = (!renamed, false);
        } else if text.starts_with("rename from ") {
            wanted = true;
        } else if let Some(mode) = text.strip_prefix("old mode ") {
            old_mode = mode.to_string();
        } else if let Some(mode) = text.strip_prefix("new mode ") {
            diff.hunks.push(Hunk { heading: format!("File mode changed from {old_mode} to {mode}"), lines: Vec::new() });
        } else if let Some(ranges) = text.strip_prefix("@@ ") {
            let start = |sign| text.split(' ').find_map(|p| p.strip_prefix(sign)?.split(',').next()?.parse::<u32>().ok());
            (old, new) = (start('-').unwrap_or(0), start('+').unwrap_or(0));
            in_hunk = wanted;
            if in_hunk {
                // Git adds a line from further up in the file. It can be part of a private key that no filter recognizes.
                let ranges = ranges.split(" @@").next().unwrap_or_default();
                diff.hunks.push(Hunk { heading: visible(&format!("@@ {ranges} @@")), lines: Vec::new() });
            }
        } else if in_hunk && let Some(hunk) = diff.hunks.last_mut() {
            if count == DIFF_LINES {
                diff.cut = true;
                break;
            }
            count += 1;
            let kind = match raw.first() {
                Some(b'+') => LineKind::Added,
                Some(b'-') => LineKind::Removed,
                _ => LineKind::Same,
            };
            if raw.first() == Some(&b'\\') {
                bare -= usize::from(last_bare);
                hunk.lines.push(Line { kind, old: None, new: None, text: text.into_owned() });
                continue;
            }
            last_bare = !raw.ends_with(b"\r");
            bare += usize::from(last_bare);
            let mut line = Line { kind, old: None, new: None, text: text.get(1..).unwrap_or_default().to_string() };
            if kind != LineKind::Added {
                line.old = Some(old);
                old += 1;
            }
            if kind != LineKind::Removed {
                line.new = Some(new);
                new += 1;
            }
            hunk.lines.push(line);
        }
    }
    for line in diff.hunks.iter_mut().flat_map(|h| &mut h.lines) {
        if bare == 0 && line.text.ends_with('\r') {
            line.text.pop();
        }
        if let Some((end, _)) = line.text.char_indices().nth(LINE_CHARS) {
            line.text.truncate(end);
            line.text.push('…');
            diff.cut = true;
        }
        line.text = visible(&line.text);
    }
    diff
}

#[cfg(test)]
mod tests;
