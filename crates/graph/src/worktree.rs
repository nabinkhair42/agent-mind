//! Which repository a folder belongs to, read from git's own small files, so nothing is started and it is quick.

use std::path::{Component, Path, PathBuf};

/// A linked worktree: a second checkout that shares the history of its repository.
#[derive(Clone, PartialEq, Debug)]
pub struct Worktree {
    pub root: PathBuf,
    /// The checkout that the repository itself is in. None when it is in none, as with a bare repository.
    pub main: Option<PathBuf>,
    /// None when a commit is checked out without a branch.
    pub branch: Option<String>,
    /// AgentMind made it, so it may remove it. Only the engine knows that.
    pub ours: bool,
}

/// The linked worktree that a folder is in. None in a main checkout, outside git, and when the folder is gone.
pub fn of(folder: &Path) -> Option<Worktree> {
    let root = folder.ancestors().find(|folder| folder.is_absolute() && folder.join(".git").exists())?;
    let own = own(root)?;
    let head = std::fs::read_to_string(own.join("HEAD")).unwrap_or_default();
    let branch = head.trim().strip_prefix("ref: refs/heads/").map(String::from);
    let shared = shared(&own)?;
    Some(Worktree {
        root: root.into(),
        main: checkout(&shared).filter(|main| main.join(".git").exists()),
        branch,
        ours: false,
    })
}

/// What all worktrees of a repository have in common: its main checkout, or else the repository. None in a main checkout.
pub(crate) fn home(root: &Path) -> Option<PathBuf> {
    let shared = shared(&own(root)?)?;
    Some(checkout(&shared).unwrap_or(shared))
}

/// The `.git` of a worktree is a file that names a folder in its repository, `worktrees/<name>`.
fn own(root: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(root.join(".git")).ok()?;
    // Git can write it relative to the worktree.
    let path = root.join(link.strip_prefix("gitdir:")?.trim());
    Some(path.components().fold(PathBuf::new(), |mut path, part| {
        match part {
            Component::ParentDir => drop(path.pop()),
            Component::CurDir => {}
            part => path.push(part),
        }
        path
    }))
}

/// The `.git` of a submodule names a folder too, but none in `worktrees`.
fn shared(own: &Path) -> Option<PathBuf> {
    let all = own.parent().filter(|all| all.file_name().is_some_and(|name| name == "worktrees"))?;
    all.parent().map(Path::to_path_buf)
}

fn checkout(shared: &Path) -> Option<PathBuf> {
    shared.parent().filter(|_| shared.file_name().is_some_and(|name| name == ".git")).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn a_worktree_leads_to_its_repository() {
        let dir = std::env::temp_dir().join(format!("agentmind worktree {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let git = |folder: &str, args: &[&str]| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            let out = Command::new("git").current_dir(dir.join(folder)).args(who).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git("shop", &["init", "-q", "-b", "main"]);
        git("shop", &["commit", "-q", "--allow-empty", "-m", "first"]);
        git("shop", &["worktree", "add", "-q", "-b", "me/cart", "../far away"]);
        git("shop", &["worktree", "add", "-q", "--detach", ".claude/worktrees/near"]);
        git(".", &["clone", "-q", "--bare", "shop", "bare.git"]);
        git("bare.git", &["worktree", "add", "-q", "../of-bare", "main"]);

        std::fs::create_dir_all(dir.join("far away/src")).unwrap();
        let far = of(&dir.join("far away/src")).unwrap();
        assert_eq!((far.root, far.branch.as_deref()), (dir.join("far away"), Some("me/cart")));
        // Git writes the real path, and the temporary folder can be a link.
        assert_eq!(far.main.unwrap().canonicalize().unwrap(), dir.join("shop").canonicalize().unwrap());
        assert_eq!(of(&dir.join("shop/.claude/worktrees/near")).unwrap().branch, None);
        assert_eq!([of(&dir.join("shop")), of(&dir)], [None, None]);
        assert_eq!(of(&dir.join("of-bare")).unwrap().main, None);
        assert!(home(&dir.join("of-bare")).unwrap().ends_with("bare.git"));

        std::fs::create_dir_all(dir.join("shop/.git/worktrees/other")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("other/.git"), "gitdir: ../shop/.git/worktrees/other\n").unwrap();
        assert_eq!(home(&dir.join("other")), Some(dir.join("shop")), "a relative link");
        std::fs::write(dir.join("other/.git"), "gitdir: ../shop/.git/modules/other\n").unwrap();
        assert_eq!(home(&dir.join("other")), None, "a submodule");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
