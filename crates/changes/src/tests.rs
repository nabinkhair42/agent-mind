mod for_tasks;
mod odd;
mod sessions;

use super::parse::{DIFF_LINES, LINE_CHARS};
use super::repo::COMMAND_IDS;
use super::*;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{fs, io};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Temp {
    fn folder() -> Temp {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("agentmind-changes-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn repo() -> Temp {
        let t = Temp::folder();
        t.init("");
        t
    }

    fn init(&self, sub: &str) {
        fs::create_dir_all(self.0.join(sub)).unwrap();
        self.git(&["-C", &format!("./{sub}"), "init", "-q", "-b", "main"]);
        // Upkeep after a commit runs in the background, and would change the repository while a test compares it.
        let settings = [
            ("user.name", "Test Person"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
            ("maintenance.auto", "false"),
        ];
        for (key, value) in settings {
            self.git(&["-C", &format!("./{sub}"), "config", key, value]);
        }
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git").current_dir(&self.0).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        line(&out.stdout)
    }

    fn put(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "work"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn list(&self, scope: &Scope) -> Vec<FileChange> {
        changed_files(&self.0, scope).unwrap()
    }

    fn short(&self, scope: &Scope) -> Vec<String> {
        self.list(scope).iter().map(short).collect()
    }

    fn lines(&self, scope: &Scope, path: &str) -> Vec<String> {
        let file = self.list(scope).into_iter().find(|f| f.path == path).unwrap();
        lines(&diff(&self.0, scope, &file).unwrap())
    }
}

fn change(kind: Kind, path: &str, old: Option<&str>) -> FileChange {
    FileChange { path: path.into(), old_path: old.map(String::from), kind, added: 0, removed: 0, binary: false }
}

fn short(f: &FileChange) -> String {
    let old = f.old_path.as_ref().map(|p| format!("{p} -> ")).unwrap_or_default();
    let count = if f.binary { "binary".into() } else { format!("+{} -{}", f.added, f.removed) };
    format!("{:?} {old}{} {count}", f.kind, f.path)
}

fn lines(diff: &Diff) -> Vec<String> {
    let sign = |l: &Line| match (l.kind, l.old.or(l.new)) {
        (_, None) => "note ",
        (LineKind::Same, _) => " ",
        (LineKind::Added, _) => "+",
        (LineKind::Removed, _) => "-",
    };
    diff.hunks.iter().flat_map(|h| &h.lines).map(|l| format!("{}{}", sign(l), l.text)).collect()
}

#[cfg(unix)]
fn same_together(t: &Temp, scope: &Scope) {
    let files = t.list(scope);
    let changed = |diff: &Diff| lines(diff).into_iter().filter(|line| !line.starts_with(' ')).collect::<Vec<_>>();
    let all = diffs(&t.0, scope, &files).unwrap();
    assert_eq!(all.len(), files.len());
    for (file, together) in files.iter().zip(all) {
        let alone = diff(&t.0, scope, file).unwrap();
        let together = together.unwrap();
        assert_eq!((changed(&together), together.cut), (changed(&alone), alone.cut), "{file:?}");
        let notes = |diff: &Diff| {
            diff.hunks.iter().map(|h| h.heading.clone()).filter(|h| !h.starts_with("@@")).collect::<Vec<_>>()
        };
        assert_eq!(notes(&together), notes(&alone), "{file:?}");
    }
}

const NOW: Scope = Scope::Uncommitted;

#[test]
fn uncommitted_joins_staged_unstaged_and_new_files() {
    let t = Temp::repo();
    t.put(".gitignore", "target/\n");
    t.put("both", "one\ntwo\nthree\n");
    t.put("gone", "x\n");
    t.put("old name", "a\nb\nc\nd\ne\nf\n");
    t.commit();
    t.put("both", "ONE\ntwo\nthree\n");
    t.git(&["add", "both"]);
    t.put("both", "ONE\ntwo\nTHREE\n");
    fs::remove_file(t.0.join("gone")).unwrap();
    t.git(&["mv", "old name", "new name"]);
    t.put("new name", "a\nb\nc\nd\ne\nF\n");
    t.put("dir/new", "1\n2");
    t.put("target/ignored", "x");
    assert_eq!(
        t.short(&NOW),
        ["Modified both +2 -2", "Added dir/new +2 -0", "Deleted gone +0 -1", "Renamed old name -> new name +1 -1"]
    );
    assert_eq!(t.lines(&NOW, "both"), ["-one", "+ONE", " two", "-three", "+THREE"]);
    assert_eq!(t.lines(&NOW, "dir/new"), ["+1", "+2", "note \\ No newline at end of file"]);
    assert_eq!(t.lines(&NOW, "gone"), ["-x"]);
    assert_eq!(t.lines(&NOW, "new name"), [" c", " d", " e", "-f", "+F"]);

    let file = t.list(&NOW).into_iter().find(|f| f.path == "new name").unwrap();
    let hunk = &diff(&t.0, &NOW, &file).unwrap().hunks[0];
    assert_eq!(hunk.heading, "@@ -3,4 +3,4 @@", "no text from outside the hunk");
    let numbers: Vec<_> = hunk.lines.iter().map(|l| (l.old, l.new)).collect();
    assert_eq!(numbers, [(Some(3), Some(3)), (Some(4), Some(4)), (Some(5), Some(5)), (Some(6), None), (None, Some(6))]);
}

#[test]
fn no_commits_yet() {
    let t = Temp::repo();
    t.put("staged", "a\n");
    t.git(&["add", "staged"]);
    t.put("new", "b\n");
    t.put("empty", "");
    assert_eq!(t.short(&NOW), ["Added empty +0 -0", "Added new +1 -0", "Added staged +1 -0"]);
    assert_eq!(t.lines(&NOW, "staged"), ["+a"]);
    assert_eq!(t.lines(&NOW, "empty"), [""; 0]);
    assert!(changed_files(&t.0, &Scope::Branch).unwrap_err().to_string().contains("no commits yet"));
}

#[test]
fn plain_errors() {
    let t = Temp::folder();
    let error = |folder: &Path, scope: &Scope| changed_files(folder, scope).unwrap_err().to_string();
    assert_eq!(error(&t.0, &NOW), "This folder is not in a git repository, so there are no changes to show.");
    assert!(error(&t.0.join("missing"), &NOW).ends_with("missing does not exist."));
    t.init("");
    let commit = t.commit();
    assert!(error(&t.0.join(".git"), &NOW).contains("only git's own data"));
    assert_eq!(error(&t.0, &Scope::Commit("deadbeef".into())), "Commit deadbeef is not in this repository.");
    t.git(&["branch", "-m", "topic"]);
    assert!(error(&t.0, &Scope::Branch).starts_with("There is no main or master branch"));
    t.git(&["checkout", "-q", "--orphan", "main"]);
    t.git(&["commit", "-q", "--allow-empty", "-m", "unrelated"]);
    t.git(&["checkout", "-q", "topic"]);
    assert_eq!(error(&t.0, &Scope::Branch), "This branch shares no history with refs/heads/main.");
    assert_eq!(t.short(&Scope::Commit(commit[..8].into())), [""; 0]);
}

#[test]
fn the_compared_branches_have_their_real_names() {
    let t = Temp::repo();
    t.put("a", "1\n");
    let commit = t.commit();
    t.git(&["branch", "-M", "main"]);
    t.git(&["checkout", "-q", "-b", "feature/cents"]);
    let names = || branches(&t.0).unwrap();
    assert_eq!(names(), ("feature/cents".into(), "main".into()));
    t.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert_eq!(names(), ("feature/cents".into(), "origin/main".into()));
    t.git(&["checkout", "-q", "--detach"]);
    assert!(commit.starts_with(&names().0), "{}", names().0);
}

#[test]
fn values_from_another_computer() {
    let t = Temp::repo();
    t.put("dir/secret", "1\n");
    t.commit();
    t.put("dir/secret", "2\n");
    t.put("new/file", "2\n");
    for name in ["--output=x", "-p", "", "HEAD", ":/work", "HEAD..HEAD", "main@{0}", "a\u{202e}bcd"] {
        let error = changed_files(&t.0, &Scope::Commit(name.into())).unwrap_err().to_string();
        assert_eq!(error, format!("\"{}\" is not a commit id.", visible(name)));
        assert!(diff(&t.0, &Scope::Commit(name.into()), &change(Kind::Modified, "dir/secret", None)).is_err());
    }
    for kind in [Kind::Added, Kind::Modified, Kind::Deleted, Kind::Renamed] {
        for path in ["", ".", "..", "../x", "dir/../../x", "/etc/passwd", "a\0b"] {
            for file in [change(kind, path, None), change(kind, "dir/secret", Some(path))] {
                let error = diff(&t.0, &NOW, &file).unwrap_err().to_string();
                assert!(error.ends_with("is not a path inside this repository."), "{error}");
            }
        }
        for path in ["dir", "new", ".git/config", "missing"] {
            assert_eq!(diff(&t.0, &NOW, &change(kind, path, None)).unwrap(), Diff::default(), "{kind:?} {path}");
        }
    }

    let sent = Diff {
        hunks: vec![Hunk {
            heading: "@@\u{1b}".into(),
            lines: vec![Line { kind: LineKind::Added, old: None, new: Some(1), text: "\u{202e}x\ty".into() }],
        }],
        cut: true,
    };
    let json = serde_json::to_string(&sent).unwrap();
    let got: Diff = serde_json::from_str(&json).unwrap();
    assert_eq!(
        (got.hunks[0].heading.as_str(), got.hunks[0].lines[0].text.as_str(), got.cut),
        ("@@␛", "<U+202E>x\ty", true)
    );
    assert_eq!(serde_json::from_str::<Diff>(&serde_json::to_string(&got).unwrap()).unwrap(), got);
    let request = (Scope::Commit("abcd".into()), change(Kind::Renamed, "b", Some("a")));
    let json = serde_json::to_string(&request).unwrap();
    assert_eq!(serde_json::from_str::<(Scope, FileChange)>(&json).unwrap(), request);
}

#[test]
fn root_and_merge_commits() {
    let t = Temp::repo();
    t.put("a", "1\n");
    let root = t.commit();
    t.git(&["checkout", "-q", "-b", "topic"]);
    t.put("b", "1\n");
    t.commit();
    t.git(&["checkout", "-q", "main"]);
    t.put("a", "2\n");
    t.commit();
    t.git(&["merge", "-q", "--no-edit", "topic"]);
    let merge = t.git(&["rev-parse", "HEAD"]);
    t.put("untracked", "x");
    assert_eq!(t.short(&Scope::Commit(root.clone())), ["Added a +1 -0"]);
    assert_eq!(t.lines(&Scope::Commit(root), "a"), ["+1"]);
    assert_eq!(t.short(&Scope::Commit(merge)), ["Added b +1 -0"]);
}

#[test]
fn merge_conflicts() {
    let t = Temp::repo();
    t.put("both", "1\n");
    t.put("deleted", "1\n");
    t.commit();
    t.git(&["checkout", "-q", "-b", "topic"]);
    t.put("both", "topic\n");
    t.put("deleted", "topic\n");
    t.commit();
    t.git(&["checkout", "-q", "main"]);
    t.put("both", "main\n");
    fs::remove_file(t.0.join("deleted")).unwrap();
    t.commit();
    assert!(!Command::new("git").current_dir(&t.0).args(["merge", "-q", "topic"]).output().unwrap().status.success());
    assert_eq!(t.short(&NOW), ["Modified both +4 -0", "Added deleted +1 -0"]);
    assert_eq!(t.lines(&NOW, "deleted"), ["+topic"]);
}

#[test]
fn folders_below_the_root_and_worktrees() {
    let t = Temp::repo();
    t.put("web/src/a.rs", "1\n");
    t.put("src/a.rs", "1\n");
    t.put("top", "1\n");
    t.commit();
    let tree = Temp::folder();
    t.git(&["worktree", "add", "-q", "-b", "side", &tree.0.join("w").to_string_lossy()]);
    for root in [&t.0, &tree.0.join("w")] {
        fs::write(root.join("web/src/a.rs"), "2\n").unwrap();
        fs::write(root.join("web/new"), "2\n").unwrap();
        fs::write(root.join("top"), "2\n").unwrap();
        let web = root.join("web");
        let files = changed_files(&web, &NOW).unwrap();
        assert_eq!(
            files.iter().map(short).collect::<Vec<_>>(),
            ["Modified top +1 -1", "Added web/new +1 -0", "Modified web/src/a.rs +1 -1"]
        );
        for file in &files {
            assert_eq!(lines(&diff(&web, &NOW, file).unwrap()).last().unwrap(), "+2");
        }

        let kept = |edited: &str| -> Vec<String> {
            let kept = session_files(&web, files.clone(), &[edited.to_string()]).unwrap();
            kept.into_iter().map(|f| f.path).collect()
        };
        let absolute = |path: &str| root.join(path).to_string_lossy().trim_start_matches('/').to_string();
        for edited in ["src/a.rs", "./src/a.rs", "web/src/a.rs", "../web/src/a.rs", &absolute("web/src/a.rs")] {
            assert_eq!(kept(edited), ["web/src/a.rs"], "{edited}");
        }
        for edited in ["top", "../top", &absolute("top"), &root.join("top").to_string_lossy()] {
            assert_eq!(kept(edited), ["top"], "{edited}");
        }
        for edited in ["../../../top", "a.rs", "", "src", "elsewhere/top"] {
            assert_eq!(kept(edited), [""; 0], "{edited}");
        }
    }
}

#[test]
fn files_are_what_git_knows_and_what_is_new_and_not_ignored() {
    let t = Temp::repo();
    for path in ["src/cart.rs", "src/ünï code.rs", "gone.rs", "readme.md"] {
        t.put(path, "x");
    }
    t.put(".gitignore", "target\n");
    t.commit();
    fs::remove_file(t.0.join("gone.rs")).unwrap();
    t.put("src/new.rs", "x");
    t.put("target/out", "x");
    let sorted = |folder: &str| {
        let mut files = files(&t.0.join(folder)).unwrap();
        files.sort();
        files
    };
    assert_eq!(sorted(""), [".gitignore", "readme.md", "src/cart.rs", "src/new.rs", "src/ünï code.rs"]);
    assert_eq!(
        sorted("src"),
        ["cart.rs", "new.rs", "ünï code.rs"],
        "relative to the project's folder, and nothing beside it"
    );
    assert!(files(&t.0.join("none")).is_err());

    t.put("nested/a.rs", "x");
    t.init("nested");
    let known = |path: &str| git_files(&t.0, Some(path)).is_ok_and(|files| files == [path]);
    assert!(["src/cart.rs", "src/new.rs", "src/ünï code.rs", ".gitignore"].into_iter().all(known));
    for not in [
        "target/out",
        "gone.rs",
        "src",
        "src/*.rs",
        "SRC/CART.RS",
        ".git/config",
        "nested/a.rs",
        "nested/.git/config",
        "../x",
        "",
    ] {
        assert!(!known(not), "{not}");
    }
    assert!(git_files(&Temp::folder().0, None).is_err(), "without git it does not guess");
}

#[test]
fn files_without_git_are_found_near_first_and_links_are_not_followed() {
    let t = Temp::folder();
    for path in ["b/deep/x.md", "b/y.md", "z.md", ".hidden/secret"] {
        t.put(path, "x");
    }
    let other = Temp::folder();
    other.put("outside", "x");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other.0, t.0.join("link")).unwrap();
    assert_eq!(files(&t.0).unwrap(), ["z.md", "b/y.md", "b/deep/x.md"]);
    assert_eq!(ignored(&t.0, &[]).unwrap(), [".hidden/"]);
    assert_eq!(ignored(&t.0, &[".hidden".into()]).unwrap(), [".hidden/", ".hidden/secret"]);
    #[cfg(unix)]
    assert_eq!(ignored(&t.0, &["link".into()]).unwrap(), [".hidden/"], "a link that leads out");
}

#[test]
fn an_ignored_folder_is_one_row_until_it_is_open() {
    let t = Temp::repo();
    t.put(".gitignore", "target/\n*.log\n");
    t.put("src/cart.rs", "x");
    t.commit();
    for path in ["src/a.log", "src/new.rs", "target/out", "target/deep/x", "target/.git/config"] {
        t.put(path, "x");
    }
    let listed = |open: &[&str]| {
        let open: Vec<String> = open.iter().map(|path| path.to_string()).collect();
        ignored(&t.0, &open).unwrap()
    };
    assert_eq!(listed(&[]), ["src/a.log", "target/"]);
    assert_eq!(listed(&["target"]), ["src/a.log", "target/", "target/deep/", "target/out"]);
    assert_eq!(listed(&["target/deep"]), ["src/a.log", "target/", "target/deep/x"]);
    assert_eq!(listed(&["..", "gone", "target/.git", ".git"]), ["src/a.log", "target/"]);
    assert_eq!(ignored(&t.0.join("target"), &[]).unwrap(), ["deep/", "out"], "the folder itself is ignored");
}

#[test]
fn a_file_that_git_only_stopped_to_track_is_not_deleted() {
    let t = Temp::repo();
    t.put("notes", "one\n");
    t.put("gone", "one\n");
    let first = t.commit();
    t.git(&["rm", "-q", "--cached", "notes"]);
    t.git(&["rm", "-q", "gone"]);
    t.put(".gitignore", "notes\n");
    let second = t.commit();
    let since = Scope::Between { from: first, to: None };
    assert_eq!(t.short(&since), ["Added .gitignore +1 -0", "Deleted gone +0 -1"]);
    assert!(t.short(&Scope::Commit(second)).contains(&"Deleted notes +0 -1".to_string()));
}
