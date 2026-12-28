//! Worktrees that AgentMind makes for a task: a second checkout with a branch of its own, so that an agent works beside
//! the person and not in their files. The only part of AgentMind that writes to a repository, see `docs/adr/0008`.

mod include;

use super::*;

/// The branches that AgentMind makes begin with this. It deletes no other one.
pub const OURS: &str = "agentmind/";

/// Each worktree has its own `refs/worktree`, and git removes them with it. The branch that the work began on.
const START: &str = "refs/worktree/agentmind-start";
/// The files that the worktree and the main checkout had in common last, as a tree.
const SHARED: &str = "refs/worktree/agentmind-shared";

/// Writing out a large project takes longer than any question.
const WRITING: Duration = Duration::from_secs(10 * 60);
const PATCH_BYTES: usize = 256 << 20;
const BRANCHES: &str = "--count=1000";

/// What would be lost with a worktree, or stay behind.
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    /// Files that are changed or new, and not committed.
    pub files: usize,
    /// Commits that no other branch has.
    pub commits: usize,
    /// None when a commit is checked out without a branch. Then nothing keeps those commits.
    pub branch: Option<String>,
}

/// Where a new worktree can begin, as full names: the branch that is checked out first, then the latest ones.
/// `HEAD` is first when no branch is checked out.
// shortcut: the newest 1000 branches, let git search if a project has more that people start from.
pub fn starts(folder: &Path) -> Res<Vec<String>> {
    let repo = Repo::open(folder)?;
    if repo.commit("HEAD")?.is_none() {
        return Err("This repository has no commits yet.".into());
    }
    let current = repo.current()?.unwrap_or("HEAD".into());
    let args = [
        "for-each-ref",
        "--sort=-committerdate",
        BRANCHES,
        "--format=%(refname) %(symref)",
        "refs/heads",
        "refs/remotes",
    ];
    let found = String::from_utf8_lossy(&repo.need(&args, LIST_BYTES)?.out).into_owned();
    let others = found
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, link)| link.is_empty() && *name != current);
    let others = others.map(|(name, _)| name.to_string()).collect::<Vec<_>>();
    Ok(std::iter::once(current).chain(others).collect())
}

/// Makes a worktree at `root` with a new branch that begins at `start`, one of `starts`. When that is checked out in
/// `folder`, what is not committed there comes along, and so do the files of `.worktreeinclude`. Returns the folder in
/// it that is the same as `folder`.
pub fn make(folder: &Path, start: &str, root: &Path, branch: &str) -> Res<PathBuf> {
    let repo = Repo::open(folder)?.patient();
    let commit = repo.commit(start)?.ok_or("That branch is no longer there. Choose another one.")?;
    let current = repo.current()?.unwrap_or("HEAD".into());
    let along = if start == current { Some(repo.snapshot()?) } else { None };
    let included = repo.included()?;
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let to = root.to_str().ok_or("The name of AgentMind's own folder cannot be given to git.")?;
    repo.act(&["worktree", "add", "--quiet", "--no-track", "-b", branch, "--", to, &commit])?;
    let fill = || {
        let made = Repo::open(root)?.patient();
        if start.starts_with("refs/") {
            made.act(&["symbolic-ref", START, start])?;
        }
        if let Some(tree) = &along {
            let patch = repo.patch(&commit, tree)?;
            if !patch.is_empty() {
                made.apply(&patch)?;
            }
            made.act(&["update-ref", SHARED, tree])?;
        }
        repo.include(&included, &made)
    };
    if let Err(e) = fill() {
        // Nothing is in it that is not in the main checkout, and without force git would refuse otherwise.
        let _ = remove(folder, root, &Left { files: 0, commits: 0, branch: Some(branch.into()) });
        return Err(e);
    }
    let same = root.join(&repo.prefix);
    Ok(if same.is_dir() { same } else { root.to_path_buf() })
}

/// What a person should know before the worktree at `root` is removed.
pub fn left(root: &Path) -> Res<Left> {
    let repo = Repo::open(root)?;
    let branch = repo.current()?.and_then(|name| name.strip_prefix("refs/heads/").map(String::from));
    let but = branch.as_ref().map(|name| format!("--exclude={name}"));
    let mut args = vec!["rev-list", "--count", "HEAD", "--not"];
    args.extend(but.as_deref());
    args.extend(["--branches", "--remotes", "--tags"]);
    let commits = line(&repo.need(&args, LIST_BYTES)?.out).parse()?;
    Ok(Left { files: changed_files(root, &Scope::Uncommitted)?.len(), commits, branch })
}

/// Removes the worktree at `root`, with the work in it that `seen` names and nothing more. `main` is another checkout of
/// the repository. Commits that no other branch has stay on theirs. Returns the branch when it stays.
pub fn remove(main: &Path, root: &Path, seen: &Left) -> Res<Option<String>> {
    if left(root)? != *seen {
        return Err("Something changed in the worktree since you were asked. Look again before you remove it.".into());
    }
    let (repo, there) = (Repo::open(main)?.patient(), Repo::open(root)?);
    let tip = there.commit("HEAD")?.unwrap_or_default();
    if there.own_folder()?.join("modules").is_dir() {
        return Err(
            "This worktree has submodules, which can hold work that AgentMind does not see. Remove it with git.".into(),
        );
    }
    let to = root.to_str().ok_or("The name of this folder cannot be given to git.")?;
    let force: &[&str] = if seen.files > 0 { &["--force"] } else { &[] };
    repo.act(&[&["worktree", "remove"], force, &["--", to]].concat())?;
    if let Some(name) = seen.branch.as_ref().filter(|name| seen.commits == 0 && name.starts_with(OURS)) {
        // Only while it is where it was looked at. A branch that stays does no harm.
        if repo.act(&["update-ref", "-d", &format!("refs/heads/{name}"), &tip]).is_ok() {
            return Ok(None);
        }
    }
    Ok(seen.branch.clone())
}

/// Makes a worktree that was removed again, in the same place and with the same branch, as that is now. Never over
/// something that is there.
// shortcut: the notes START and SHARED went with it, so its changes are compared with the default branch, keep them if
// people restore worktrees that began on another one.
pub fn restore(main: &Path, root: &Path, branch: &str) -> Res<()> {
    if root.symlink_metadata().is_ok() {
        return Err("There is something else in its place now.".into());
    }
    let repo = Repo::open(main)?.patient();
    if repo.commit(&format!("refs/heads/{branch}"))?.is_none() {
        return Err("Its branch is gone too.".into());
    }
    let included = repo.included()?;
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let to = root.to_str().ok_or("The name of AgentMind's own folder cannot be given to git.")?;
    repo.act(&["worktree", "add", "--quiet", "--", to, branch])?;
    repo.include(&included, &Repo::open(root)?.patient())
}

/// Removes a worktree that was made a moment ago, when its task did not begin. Only as long as it holds nothing but copies
/// from the main checkout.
pub fn undo(main: &Path, root: &Path) -> Res<()> {
    let (repo, seen) = (Repo::open(root)?.patient(), left(root)?);
    if seen.commits > 0
        || seen.files > 0 && line(&repo.act(&["rev-parse", "--verify", SHARED])?.out) != repo.snapshot()?
    {
        return Err("Somebody worked in it.".into());
    }
    remove(main, root, &seen)?;
    Ok(())
}

/// Brings all work of the worktree at `root` into the main checkout, as changes that are not committed there. Either all of
/// it or nothing: a file that is different there is not written over. Returns how many files it changed.
pub fn bring_back(root: &Path, main: &Path) -> Res<usize> {
    let (from, to) = (Repo::open(root)?.patient(), Repo::open(main)?.patient());
    if !from.need(&["ls-files", "--unmerged"], LIST_BYTES)?.out.is_empty() {
        return Err("A merge is not finished in the worktree. Finish it there first.".into());
    }
    let now = from.snapshot()?;
    let head = to.commit("HEAD")?.ok_or("The main checkout has no commits yet.")?;
    let begin = from.git(&["merge-base", "HEAD", &head], LIST_BYTES)?;
    let shared = from.git(&["rev-parse", "--quiet", "--verify", SHARED], LIST_BYTES)?;
    let (begin, shared) =
        ((begin.code == Some(0)).then(|| line(&begin.out)), (shared.code == Some(0)).then(|| line(&shared.out)));
    // Only what is new since the last time. When that does not fit, somebody may have dropped it there or merged here.
    let mut failed: Option<Error> = None;
    for base in [shared, begin].into_iter().flatten() {
        let patch = from.patch(&base, &now)?;
        if patch.is_empty() {
            return Err("The main checkout already has all work of this worktree.".into());
        }
        match to.apply(&patch) {
            Ok(()) => {
                from.act(&["update-ref", SHARED, &now])?;
                return Ok(patch.split(|b| *b == b'\n').filter(|line| line.starts_with(b"diff --git ")).count());
            }
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    Err(failed.unwrap_or_else(|| "The worktree and the main checkout share no history.".into()))
}

impl Repo {
    fn patient(self) -> Self {
        Self { time: WRITING, ..self }
    }

    /// The full name of the branch that is checked out.
    fn current(&self) -> Res<Option<String>> {
        let out = self.git(&["symbolic-ref", "--quiet", "HEAD"], LIST_BYTES)?;
        Ok((out.code == Some(0)).then(|| line(&out.out)))
    }

    /// The branch that this worktree was made from, as long as that is there.
    pub(super) fn made_from(&self) -> Res<Option<String>> {
        let start = line(&self.git(&["symbolic-ref", "--quiet", START], LIST_BYTES)?.out);
        Ok(if start.is_empty() || self.commit(&start)?.is_none() { None } else { Some(start) })
    }

    /// Runs a git that writes.
    fn act(&self, args: &[&str]) -> Res<Out> {
        let out = self.git(args, LIST_BYTES)?;
        if out.code == Some(0) { Ok(out) } else { Err(refusal(&out.err)) }
    }

    /// Where git keeps what belongs to this checkout alone.
    fn own_folder(&self) -> Res<PathBuf> {
        let out = self.need(&["rev-parse", "--absolute-git-dir"], LIST_BYTES)?.out;
        Ok(os_path(out.strip_suffix(b"\n").unwrap_or(&out)))
    }

    /// A place for a moment, beside git's own files, because they are as private.
    fn passing(&self, name: &str) -> Res<Passing> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("agentmind-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        Ok(Passing(self.own_folder()?.join(name)))
    }

    /// All files as they are now, also new ones, as a tree. Neither the files nor git's index are touched.
    fn snapshot(&self) -> Res<String> {
        let (index, own) = (self.passing("index")?, self.own_folder()?.join("index"));
        if own.is_file() {
            std::fs::copy(own, &index.0)?; // It knows which files did not change.
        }
        let aside = Repo {
            index: Some(index.0.clone()),
            root: self.root.clone(),
            prefix: String::new(),
            settings: self.settings.clone(),
            time: self.time,
        };
        aside.act(&["-c", "core.safecrlf=false", "add", "--all", "--", "."])?;
        Ok(line(&aside.act(&["write-tree"])?.out))
    }

    // shortcut: leaves out submodules and repositories inside this one, carry their commits if people work in them.
    fn patch(&self, from: &str, to: &str) -> Res<Vec<u8>> {
        let args = [
            "diff",
            "--binary",
            "--full-index",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-relative",
            "--ignore-submodules=all",
        ];
        let args = [&args[..], &[NEAR_CHANGES, "--src-prefix=a/", "--dst-prefix=b/", from, to, "--"]].concat();
        let out = self.need(&args, PATCH_BYTES)?;
        if out.cut {
            Err("There are more than 256 MB of changes, which is too much to carry over.".into())
        } else {
            Ok(out.out)
        }
    }

    /// Changes the files on disk, all or none. Git refuses when one of them is not as the patch says.
    fn apply(&self, patch: &[u8]) -> Res<()> {
        let file = self.passing("patch")?;
        std::fs::write(&file.0, patch)?;
        let path = file.0.to_str().ok_or("The name of this folder cannot be given to git.")?;
        let out = self.git(&["apply", "--whitespace=nowarn", "--no-ignore-whitespace", "--", path], LIST_BYTES)?;
        if out.code == Some(0) { Ok(()) } else { Err(in_the_way(&out.err)) }
    }
}

/// A file that is gone when this is.
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

fn refusal(err: &[u8]) -> Error {
    let err = String::from_utf8_lossy(err);
    let reason = err.lines().find_map(|l| l.strip_prefix("fatal: ").or(l.strip_prefix("error: ")));
    format!("Git refused: {}", visible(reason.unwrap_or("it gave no reason."))).into()
}

/// Names the files that kept a patch out.
fn in_the_way(err: &[u8]) -> Error {
    let text = String::from_utf8_lossy(err);
    let ends = [
        ": patch does not apply",
        ": already exists in working directory",
        ": No such file or directory",
        ": wrong type",
    ];
    let named: BTreeSet<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("error: "))
        .filter_map(|l| ends.iter().find_map(|end| l.strip_suffix(end)))
        .collect();
    if named.is_empty() {
        return refusal(err);
    }
    let shown = named.iter().take(3).map(|name| visible(name)).collect::<Vec<_>>().join(", ");
    let more = if named.len() > 3 { format!(" and {} more", named.len() - 3) } else { String::new() };
    format!("Nothing was changed, because the same places are different in the main checkout: {shown}{more}. Commit or undo that there, or ask the agent to merge it.").into()
}
