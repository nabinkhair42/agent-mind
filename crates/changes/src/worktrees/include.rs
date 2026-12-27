//! The files that a project wants in every new worktree although git ignores them, as its `.worktreeinclude` says. The rules
//! are those of Claude Code: patterns as in `.gitignore`, and only files that fit one and that git ignores.

use super::super::*;

const LIST: &str = ".worktreeinclude";
const MOST_BYTES: u64 = 1 << 30;

impl Repo {
    /// Looks before anything is written, so that too much of it is said first.
    pub(super) fn included(&self) -> Res<Vec<String>> {
        let list = self.root.join(LIST);
        if !list.symlink_metadata().is_ok_and(|about| about.is_file()) {
            return Ok(Vec::new());
        }
        let much = "The files in .worktreeinclude are more than 1 GB or 50,000 files. Name fewer there.";
        let names = |what: &[&str]| -> Res<Vec<String>> {
            let out = self.need(&[&["ls-files", "-z", "--others"], what].concat(), LIST_BYTES)?;
            if out.cut { Err(much.into()) } else { Ok(split(&out.out)) }
        };
        let (ignored, fits) = ("--ignored", format!("--exclude-from={LIST}"));
        let shared: HashSet<String> = names(&["--exclude-standard"])?.into_iter().collect();
        // A folder that git ignores as a whole counts only when a pattern begins with one of its names. Else a plain `.env`
        // would take those of all packages in it.
        let text = String::from_utf8_lossy(&std::fs::read(list)?).into_owned();
        let begins: Vec<&str> = text
            .lines()
            .filter(|line| !line.starts_with(['#', '!']))
            .filter_map(|line| line.trim().trim_start_matches('/').trim_start_matches("**/").split('/').next())
            .filter(|name| !name.is_empty())
            .collect();
        let meant = |folder: &str| folder.split('/').any(|name| begins.iter().any(|begin| is_like(begin, name)));
        let mut closed: HashSet<String> = names(&[ignored, "--exclude-standard", "--directory"])?.into_iter().collect();
        closed.retain(|name| name.ends_with('/') && !meant(name));

        let (mut found, mut size) = (Vec::new(), 0);
        for path in names(&[ignored, &fits])? {
            let hidden = path.match_indices('/').any(|(at, _)| closed.contains(&path[..=at]));
            if hidden || shared.contains(&path) || !is_inside(&path) {
                continue;
            }
            // Not a link: it can lead out of the project.
            let Ok(about) = self.root.join(&path).symlink_metadata() else { continue };
            if about.is_file() {
                size += about.len();
                found.push(path);
            }
            if size > MOST_BYTES || found.len() > LIST_FILES {
                return Err(much.into());
            }
        }
        Ok(found)
    }

    /// Copies what `included` found into a new worktree, and never over a file that is there.
    pub(super) fn include(&self, files: &[String], tree: &Repo) -> Res<()> {
        if files.is_empty() {
            return Ok(());
        }
        let (mut copied, mut failed) = (HashSet::new(), Ok(()));
        for path in files {
            let place = tree.root.join(path);
            if place.symlink_metadata().is_ok() || !stays_inside(&tree.root, path) {
                continue;
            }
            let copy = || {
                place.parent().map_or(Ok(()), std::fs::create_dir_all)?;
                std::fs::copy(self.root.join(path), &place)
            };
            if let Err(e) = copy() {
                failed = Err(format!("{} from .worktreeinclude could not be copied: {e}", visible(path)).into());
                break;
            }
            copied.insert(path);
        }
        // An older branch can ignore less, and there the agent would commit them.
        let seen = tree.need(&["ls-files", "-z", "--others", "--exclude-standard"], LIST_BYTES)?;
        for path in split(&seen.out).iter().filter(|path| copied.contains(path)) {
            std::fs::remove_file(tree.root.join(path))?;
        }
        failed
    }
}

// shortcut: knows one `*` in the name of a folder and no `?` or `[`, ask git for each folder if somebody writes those.
fn is_like(pattern: &str, name: &str) -> bool {
    pattern.split_once('*').map_or(pattern == name, |(begin, end)| {
        name.len() >= begin.len() + end.len() && name.starts_with(begin) && name.ends_with(end)
    })
}

fn split(out: &[u8]) -> Vec<String> {
    out.split(|b| *b == 0)
        .filter_map(|name| String::from_utf8(name.to_vec()).ok())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Whether no folder on the way to a file is a link, which the branch can have in place of one.
fn stays_inside(root: &Path, path: &str) -> bool {
    path.match_indices('/')
        .all(|(at, _)| root.join(&path[..at]).symlink_metadata().map_or(true, |about| about.is_dir()))
}
