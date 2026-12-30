use super::parse::{is_branch, is_id, os_path, parse_diff, visible};
use super::run::{Out, TIMEOUT, explain, line, run};
use super::{
    DIFF, DIFF_BYTES, Diff, FileChange, Kind, LIST_BYTES, NEAR_CHANGES, Res, Scope, TOGETHER_BYTES, short_name,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Windows takes about 32,000 characters in one command.
pub(super) const COMMAND_CHARS: usize = 16_000;

/// An id has at most 64 characters.
pub(super) const COMMAND_IDS: usize = COMMAND_CHARS / 80;

const _: () = assert!(COMMAND_IDS * 65 + 200 < COMMAND_CHARS);

/// A commit and its first parent.
type Own<'a> = (&'a str, Option<&'a str>);

pub(super) fn owned(found: &str) -> Vec<Own<'_>> {
    found
        .lines()
        .map(|l| l.split_once(' ').map_or((l, None), |(id, parents)| (id, parents.split(' ').next())))
        .collect()
}

#[derive(Clone)]
pub(super) struct Repo {
    pub(super) root: PathBuf,
    /// From the root to the session's folder: empty, or ending with a slash.
    pub(super) prefix: String,
    pub(super) settings: Vec<(String, &'static str)>,
    pub(super) index: Option<PathBuf>,
    pub(super) time: Duration,
}

impl Repo {
    pub(super) fn open(folder: &Path) -> Res<Repo> {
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

    pub(super) fn git(&self, args: &[&str], limit: usize) -> Res<Out> {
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

    pub(super) fn need(&self, args: &[&str], limit: usize) -> Res<Out> {
        let out = self.git(args, limit)?;
        if out.cut || out.code == Some(0) { Ok(out) } else { Err(explain(&out.err)) }
    }

    pub(super) fn diff(&self, base: &str, target: Option<&str>, file: &FileChange) -> Res<Diff> {
        let only = format!(":(literal){}", file.path);
        let mut args = DIFF.to_vec();
        args.push(NEAR_CHANGES);

        if file.kind == Kind::Added && target.is_none() {
            let untracked =
                self.need(&["ls-files", "--others", "--exclude-standard", "-z", "--", &only], LIST_BYTES)?;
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
                return if out.cut || matches!(out.code, Some(0 | 1)) {
                    Ok(parse_diff(&out, false))
                } else {
                    Err(explain(&out.err))
                };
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

    /// Leaves out what it cannot tell apart for sure, or not completely.
    pub(super) fn together(
        &self,
        base: &str,
        target: Option<&str>,
        files: &[FileChange],
        which: &[usize],
        context: &str,
        found: &mut [Option<Diff>],
    ) -> Res<()> {
        let mut args: Vec<String> =
            DIFF.iter().chain(&["--src-prefix=a/", "--dst-prefix=b/", context, base]).map(|a| a.to_string()).collect();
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

    pub(super) fn commit(&self, name: &str) -> Res<Option<String>> {
        let name = format!("{name}^{{commit}}");
        let out = self.git(&["rev-parse", "--quiet", "--verify", "--end-of-options", &name], LIST_BYTES)?;
        Ok((out.code == Some(0)).then(|| line(&out.out)))
    }

    /// Those of the commits that are in the repository, one in each line with its parents.
    pub(super) fn known(&self, ids: &[&str]) -> Res<String> {
        let mut found = String::new();
        for ids in ids.chunks(COMMAND_IDS) {
            let args = [&["rev-list", "--no-walk=unsorted", "--parents", "--ignore-missing"][..], ids].concat();
            found += &String::from_utf8_lossy(&self.need(&args, LIST_BYTES)?.out);
        }
        Ok(found)
    }

    /// Those of the commits that `tip` has in its history.
    pub(super) fn part_of<'a>(&self, tip: &str, own: &[Own<'a>]) -> Res<Vec<Own<'a>>> {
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
    pub(super) fn newest_tip<'a>(&self, own: &[Own<'a>]) -> Res<Option<&'a str>> {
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
    pub(super) fn before(&self, own: &[Own]) -> Res<Option<String>> {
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

    fn before_first(&self) -> Res<String> {
        if line(&self.need(&["rev-parse", "--is-shallow-repository"], LIST_BYTES)?.out) == "true" {
            return Err("This copy of the repository is not complete. It has nothing from before the commit where these changes begin.".into());
        }
        self.empty()
    }

    fn empty(&self) -> Res<String> {
        // Reads nothing from stdin and stores nothing; the answer depends on the repository's hash type.
        Ok(line(&self.need(&["hash-object", "-t", "tree", "--stdin"], LIST_BYTES)?.out))
    }

    /// From the first to the second, or to the files on disk.
    pub(super) fn range(&self, scope: &Scope) -> Res<(String, Option<String>)> {
        match scope {
            Scope::Uncommitted => Ok((self.commit("HEAD")?.map_or_else(|| self.empty(), Ok)?, None)),
            Scope::Branch => Ok((self.branch_start()?.0, None)),
            Scope::Against(name) if !is_branch(name) => Err(format!("\"{}\" is not a branch.", visible(name)).into()),
            Scope::Against(name) => {
                let branch = visible(short_name(name));
                let commit = self.commit(name)?.ok_or_else(|| format!("The branch {branch} is no longer there."))?;
                let out = self.git(&["merge-base", "HEAD", &commit], LIST_BYTES)?;
                match out.code {
                    Some(0) => Ok((line(&out.out), None)),
                    Some(1) => Err(format!("This branch shares no history with {branch}.").into()),
                    _ => Err(explain(&out.err)),
                }
            }
            // Where no branch says where it began, what is not committed yet is still its own.
            Scope::Session => {
                self.branch_start().map(|(start, _)| (start, None)).or_else(|_| self.range(&Scope::Uncommitted))
            }
            Scope::Known(_) => Err("Git does not know these changes.".into()),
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

    /// Also the full name of the default branch.
    pub(super) fn branch_start(&self) -> Res<(String, String)> {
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
        let head =
            |name: &str| refs.iter().find(|r| r.0.ends_with(name)).map(|r| if r.1.is_empty() { r.0 } else { r.1 });
        let remote =
            ["/origin/HEAD", "/HEAD", "/origin/main", "/origin/master", "/main", "/master"].into_iter().find_map(head);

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
