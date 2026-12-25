use super::parse::{DIFF_LINES, LINE_CHARS};
use super::repo::COMMAND_IDS;
use super::run::run;
use super::*;
use std::process::{Command, Stdio};
use std::{fs, io};
use std::sync::atomic::{AtomicU32, Ordering};

/// A throwaway repository, deleted when the test ends.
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
        let settings = [("user.name", "Test Person"), ("user.email", "test@example.invalid"), ("core.autocrlf", "false"), ("maintenance.auto", "false")];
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

    /// Every change in short form: kind, path, added, removed.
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

/// Reading all files at once gives the same changes as reading each alone.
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
        let notes = |diff: &Diff| diff.hunks.iter().map(|h| h.heading.clone()).filter(|h| !h.starts_with("@@")).collect::<Vec<_>>();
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

    let sent = Diff { hunks: vec![Hunk { heading: "@@\u{1b}".into(), lines: vec![Line { kind: LineKind::Added, old: None, new: Some(1), text: "\u{202e}x\ty".into() }] }], cut: true };
    let json = serde_json::to_string(&sent).unwrap();
    let got: Diff = serde_json::from_str(&json).unwrap();
    assert_eq!((got.hunks[0].heading.as_str(), got.hunks[0].lines[0].text.as_str(), got.cut), ("@@␛", "<U+202E>x\ty", true));
    assert_eq!(serde_json::from_str::<Diff>(&serde_json::to_string(&got).unwrap()).unwrap(), got);
    let request = (Scope::Commit("abcd".into()), change(Kind::Renamed, "b", Some("a")));
    let json = serde_json::to_string(&request).unwrap();
    assert_eq!(serde_json::from_str::<(Scope, FileChange)>(&json).unwrap(), request);
}

#[test]
fn branch_starts_where_it_left_the_default_branch() {
    let t = Temp::repo();
    t.put("a", "1\n");
    let first = t.commit();
    t.git(&["checkout", "-q", "-b", "topic"]);
    t.put("b", "1\n");
    t.commit();
    t.git(&["checkout", "-q", "main"]);
    t.put("main-only", "1\n");
    t.commit();
    t.git(&["checkout", "-q", "topic"]);
    t.put("c", "1\n");
    assert_eq!(t.short(&Scope::Branch), ["Added b +1 -0", "Added c +1 -0"]);

    // The remote's default branch has another name, and the local copy of it has moved on.
    t.git(&["branch", "-m", "main", "trunk"]);
    assert!(changed_files(&t.0, &Scope::Branch).is_err());
    t.git(&["update-ref", "refs/remotes/origin/trunk", &first]);
    t.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    assert_eq!(t.short(&Scope::Branch), ["Added b +1 -0", "Added c +1 -0"]);
    t.git(&["merge", "-q", "--no-edit", "trunk"]);
    assert_eq!(t.short(&Scope::Branch), ["Added b +1 -0", "Added c +1 -0"], "merged work is not this branch's");

    // On the default branch itself: everything not on the remote yet.
    t.git(&["checkout", "-q", "trunk"]);
    assert_eq!(t.short(&Scope::Branch), ["Added c +1 -0", "Added main-only +1 -0"]);
}

/// The changes of a session that made these commits, the newest first, and edited only "a".
fn of_session(t: &Temp, commits: &[&str]) -> Vec<String> {
    let edited = ["a".to_string()];
    let commits: Vec<String> = commits.iter().map(|id| id.to_string()).collect();
    let scope = session_scope(&t.0, &commits, &edited).unwrap();
    let files = session_files(&t.0, t.list(&scope), &edited).unwrap();
    let all = diffs(&t.0, &scope, &files).unwrap();
    assert!(all.iter().all(|diff| !diff.as_ref().unwrap().hunks.is_empty()), "the diffs have the same start as the list");
    files.iter().map(short).collect()
}

#[test]
fn a_session_keeps_its_changes_after_a_push_and_a_merge() {
    let t = Temp::repo();
    t.put("a", "1\n");
    let start = t.commit();
    t.git(&["update-ref", "refs/remotes/origin/main", &start]);
    t.git(&["checkout", "-q", "-b", "topic"]);
    t.put("a", "1\n2\n");
    let one = t.commit();
    t.put("b", "somebody else\n");
    t.commit();
    t.put("a", "1\n2\n3\n");
    let two = t.commit();
    let session = |t: &Temp| of_session(t, &[&two[..7], &one[..7]]);
    assert_eq!(session(&t), ["Modified a +2 -0"], "not pushed yet");
    t.git(&["update-ref", "refs/remotes/origin/main", &one]);
    assert_eq!(session(&t), ["Modified a +2 -0"], "a part is pushed");

    t.git(&["checkout", "-q", "main"]);
    t.git(&["merge", "-q", "--no-ff", "--no-edit", "topic"]);
    t.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert_eq!(t.short(&Scope::Session), [""; 0], "the default branch has everything");
    assert_eq!(session(&t), ["Modified a +2 -0"]);
    t.put("a", "1\n2\n3\n4\n");
    assert_eq!(session(&t), ["Modified a +3 -0"], "with what is not committed yet");
}

#[test]
fn a_session_keeps_its_changes_when_other_commits_replaced_its_own() {
    let t = Temp::repo();
    t.put("a", "1\n");
    t.commit();
    t.git(&["checkout", "-q", "-b", "topic"]);
    t.put("a", "1\n2\n");
    let one = t.commit();
    t.put("a", "1\n2\n3\n");
    let two = t.commit();
    let session = |t: &Temp| of_session(t, &[&two, &one]);
    t.git(&["checkout", "-q", "main"]);
    assert_eq!(session(&t), ["Modified a +2 -0"], "another branch is checked out");
    t.git(&["merge", "-q", "--squash", "topic"]);
    t.commit();
    t.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    t.git(&["branch", "-q", "-D", "topic"]);
    assert_eq!(session(&t), ["Modified a +2 -0"], "squashed and pushed");
    t.put("a", "1\n2\n3\n4\n");
    assert_eq!(session(&t), ["Modified a +1 -0"], "what it edits now comes before its old commits");
    let own = |ids: &[&str]| committed_scope(&t.0, &ids.iter().map(|id| id.to_string()).collect::<Vec<_>>()).unwrap();
    assert_eq!(t.short(&own(&[&two, &one]).unwrap()), ["Modified a +2 -0"], "only its commits, never what lies there now");
    assert_eq!([own(&["deadbeef"]), own(&[])], [None, None]);
}

#[test]
fn a_session_with_more_commits_than_one_command_names() {
    let t = Temp::repo();
    t.put("a", "0\n");
    let start = t.commit();
    let (many, mut text, mut stream) = (COMMAND_IDS * 2 + 50, String::from("0\n"), String::new());
    for i in 1..=many {
        text += &format!("{i}\n");
        let from = if i == 1 { format!("from {start}\n") } else { String::new() };
        stream += &format!("commit refs/heads/topic\ncommitter T <t@example.invalid> {} +0000\ndata 4\nwork\n{from}M 100644 inline a\ndata {}\n{text}\n", 1_700_000_000 + i, text.len());
    }
    let mut import = Command::new("git").current_dir(&t.0).args(["fast-import", "--quiet"]).stdin(Stdio::piped()).spawn().unwrap();
    io::Write::write_all(&mut import.stdin.take().unwrap(), stream.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
    let ids = t.git(&["rev-list", "topic"]);
    let ids: Vec<&str> = ids.lines().take(many).collect();
    let all = format!("Modified a +{many} -0");
    assert_eq!(of_session(&t, &ids), [all.as_str()], "another branch is checked out");
    t.git(&["checkout", "-q", "topic"]);
    assert_eq!(of_session(&t, &ids), [all.as_str()], "not pushed yet");
    t.git(&["update-ref", "refs/remotes/origin/main", ids[many / 2]]);
    assert_eq!(of_session(&t, &ids), [all.as_str()], "a part is pushed");
}

#[test]
fn the_start_of_a_session_is_never_made_up() {
    let t = Temp::repo();
    let scope = |t: &Temp, commit: &str| session_scope(&t.0, &[commit.into()], &["a".into()]);
    t.put("a", "1\n");
    assert_eq!(scope(&t, "deadbeef").unwrap(), Scope::Session, "no commits yet");
    let first = t.commit();
    assert_eq!(of_session(&t, &[&first]), ["Added a +1 -0"], "the first commit has nothing before it");
    for name in ["deadbeef", "main", "--output=x", ""] {
        assert_eq!(scope(&t, name).unwrap(), Scope::Session, "{name}");
    }
    // A clone that is not complete looks as if its oldest commit had added every file.
    t.put("a", "2\n");
    let second = t.commit();
    t.put(".git/shallow", format!("{second}\n"));
    assert!(scope(&t, &second).unwrap_err().to_string().contains("not complete"));
    assert!(changed_files(&t.0, &Scope::Commit(second)).unwrap_err().to_string().contains("not complete"));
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
fn text_that_could_mislead() {
    let t = Temp::repo();
    t.put("bin", b"\x00\x01");
    t.put("crlf", "a\r\nb\r\n");
    t.put("ends", "a\r\nb\r\n");
    t.put("newline", "same");
    t.commit();
    t.put("bin", b"\x00\x02");
    t.put("newbin", b"x\x00");
    t.put("crlf", "a\r\nB\r\nc");
    t.put("ends", "a\nb\r\n");
    t.put("newline", "same\n");
    t.put("tricks", "\x1b[31mred\n\u{202e}abc\u{200b}\n\tok é 🙂\n\\ No newline at end of file\n@@ -1 +1 @@\ndiff --git a/x b/x\n\u{7f}\x08\n");
    t.put("latin", b"caf\xe9\n");
    t.put("long", "x".repeat(10_000));
    let files = t.list(&NOW);
    let binary: Vec<&str> = files.iter().filter(|f| f.binary).map(|f| f.path.as_str()).collect();
    assert_eq!(binary, ["bin", "newbin"]);
    assert_eq!(t.lines(&NOW, "bin"), [""; 0]);
    assert_eq!(t.lines(&NOW, "newbin"), [""; 0]);
    assert_eq!(t.lines(&NOW, "crlf"), [" a", "-b", "+B", "+c", "note \\ No newline at end of file"]);
    assert_eq!(t.lines(&NOW, "ends"), ["-a␍", "+a", " b␍"]);
    assert_eq!(t.lines(&NOW, "newline"), ["-same", "note \\ No newline at end of file", "+same"]);
    assert_eq!(
        t.lines(&NOW, "tricks"),
        ["+␛[31mred", "+<U+202E>abc<U+200B>", "+\tok é 🙂", "+\\ No newline at end of file", "+@@ -1 +1 @@", "+diff --git a/x b/x", "+␡␈"]
    );
    assert_eq!(t.lines(&NOW, "latin"), ["+caf�"]);
    let long = files.iter().find(|f| f.path == "long").unwrap();
    let long = diff(&t.0, &NOW, long).unwrap();
    assert!(long.cut && long.hunks[0].lines[0].text.chars().count() == LINE_CHARS + 1);
}

#[test]
#[cfg(unix)]
fn odd_paths() {
    let t = Temp::repo();
    let names = [" lead", "-dash", ":(top)x", "a \"quote\"", "back\\slash", "new\nline", "star*", "tab\there", "ünï/日本", "[x]", "$(touch pwned)"];
    for name in names {
        t.put(name, format!("{name:?}\n2\n3\n4\n"));
    }
    t.put("starfish", "not this one\n");
    for tracked in [false, true] {
        if tracked {
            t.commit();
            names.iter().for_each(|name| t.put(name, format!("{name:?}\n2\n3\n4\nmore\n")));
            t.put("starfish", "changed\n");
        }
        let files = t.list(&NOW);
        assert_eq!(files.len(), names.len() + 1);
        for name in names {
            let got = t.lines(&NOW, name);
            assert_eq!(got.last().unwrap(), if tracked { "+more" } else { "+4" }, "{name}");
            assert!(got.len() <= 5, "{name}: {got:?}");
        }
        same_together(&t, &NOW);
    }
    for name in names {
        fs::rename(t.0.join(name), t.0.join(format!("{name}2"))).unwrap();
    }
    t.git(&["add", "--all"]);
    for file in t.list(&NOW).iter().filter(|f| f.path != "starfish") {
        assert_eq!(file.kind, Kind::Renamed, "{file:?}");
        assert_eq!(lines(&diff(&t.0, &NOW, file).unwrap()).last().unwrap(), "+more");
    }
    same_together(&t, &NOW);
}

#[test]
#[cfg(unix)]
fn links_modes_and_swapped_kinds() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let t = Temp::repo();
    t.put("run.sh", "hi\n");
    t.put("swap", "text\n");
    t.put("tofolder", "old\n");
    t.commit();
    fs::set_permissions(t.0.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("/etc/passwd", t.0.join("link")).unwrap();
    symlink("/etc", t.0.join("linkdir")).unwrap();
    for path in ["swap", "tofolder"] {
        fs::remove_file(t.0.join(path)).unwrap();
    }
    symlink("run.sh", t.0.join("swap")).unwrap();
    t.put("tofolder/inside", "new\n");
    assert!(Command::new("mkfifo").arg(t.0.join("pipe")).status().unwrap().success());
    for kind in [Kind::Added, Kind::Modified] {
        let through = diff(&t.0, &NOW, &change(kind, "linkdir/passwd", None));
        assert!(through.is_err() || through.unwrap().hunks.is_empty(), "never reads through a link");
    }
    let expect = [
        "Added link +1 -0",
        "Added linkdir +1 -0",
        "Modified run.sh +0 -0",
        "Modified swap +1 -1",
        "Deleted tofolder +0 -1",
        "Added tofolder/inside +1 -0",
    ];
    for staged in [false, true] {
        if staged {
            fs::remove_file(t.0.join("pipe")).unwrap();
            t.git(&["add", "--all"]);
        }
        assert_eq!(t.short(&NOW), expect);
        assert_eq!(t.lines(&NOW, "link"), ["+/etc/passwd", "note \\ No newline at end of file"]);
        assert_eq!(t.lines(&NOW, "linkdir"), ["+/etc", "note \\ No newline at end of file"]);
        assert_eq!(t.lines(&NOW, "swap"), ["-text", "+run.sh", "note \\ No newline at end of file"]);
        assert_eq!(t.lines(&NOW, "tofolder"), ["-old"]);
        let mode = diff(&t.0, &NOW, &t.list(&NOW)[2]).unwrap();
        assert_eq!(mode.hunks[0].heading, "File mode changed from 100644 to 100755");
        same_together(&t, &NOW);
    }
}

#[test]
fn a_file_moved_into_a_folder_of_its_own_name() {
    let t = Temp::repo();
    t.put("a", "1\n2\n3\n4\n5\n");
    t.commit();
    fs::remove_file(t.0.join("a")).unwrap();
    t.put("a/b", "1\n2\n3\n4\n5\n6\n");
    t.put("a/c", "other\n");
    t.git(&["add", "--all"]);
    assert_eq!(t.short(&NOW), ["Renamed a -> a/b +1 -0", "Added a/c +1 -0"]);
    assert_eq!(t.lines(&NOW, "a/b"), [" 3", " 4", " 5", "+6"]);
}

#[test]
fn removed_from_the_index_but_still_on_disk() {
    let t = Temp::repo();
    t.put("a", "1\n");
    t.commit();
    t.git(&["rm", "-q", "--cached", "a"]);
    let files = t.list(&NOW);
    assert_eq!(files.iter().map(short).collect::<Vec<_>>(), ["Deleted a +0 -1", "Added a +1 -0"]);
    assert_eq!(lines(&diff(&t.0, &NOW, &files[0]).unwrap()), ["-1"]);
    assert_eq!(lines(&diff(&t.0, &NOW, &files[1]).unwrap()), ["+1"]);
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
        assert_eq!(files.iter().map(short).collect::<Vec<_>>(), ["Modified top +1 -1", "Added web/new +1 -0", "Modified web/src/a.rs +1 -1"]);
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
fn renamed_files_belong_to_whoever_edited_either_name() {
    let t = Temp::repo();
    let files = [("new", Some("old")), ("nested/", None), ("other", None)].map(|(path, old)| change(Kind::Modified, path, old));
    let kept = |edited: &str| session_files(&t.0, files.to_vec(), &[edited.into()]).unwrap().len();
    assert_eq!(["new", "old", "nested/src/a", "nest"].map(kept), [1, 1, 1, 0]);
}

#[test]
fn submodules_and_repositories_inside() {
    let t = Temp::repo();
    t.init("lib");
    t.git(&["-C", "lib", "commit", "-q", "--allow-empty", "-m", "one"]);
    let first = t.git(&["-C", "lib", "rev-parse", "HEAD"]);
    t.git(&["-c", "advice.addEmbeddedRepo=false", "add", "lib"]);
    t.git(&["commit", "-q", "-m", "link"]);
    t.put("lib/dirt", "not reported\n");
    assert_eq!(t.short(&NOW), [""; 0]);
    t.git(&["-C", "lib", "commit", "-q", "--allow-empty", "-m", "two"]);
    let second = t.git(&["-C", "lib", "rev-parse", "HEAD"]);
    t.init("nested");
    t.git(&["-C", "nested", "commit", "-q", "--allow-empty", "-m", "one"]);
    assert_eq!(t.short(&NOW), ["Modified lib +1 -1", "Added nested/ +0 -0"]);
    assert_eq!(t.lines(&NOW, "lib"), [format!("-Subproject commit {first}"), format!("+Subproject commit {second}")]);
    assert_eq!(t.lines(&NOW, "nested/"), [""; 0]);
}

/// Every setting here leaves a mark when git runs it. Plain git must leave marks, or the test proves nothing.
#[test]
#[cfg(unix)]
fn a_hostile_repository_runs_nothing_and_stays_untouched() {
    use std::os::unix::fs::PermissionsExt;
    let (t, marks) = (Temp::repo(), Temp::folder());
    let mark = |name: &str| format!("touch '{}'; cat", marks.0.join(name).display());
    t.put("a", "1\n");
    t.put("b", "1\n");
    t.init("sub");
    t.put("sub/x", "1\n");
    t.git(&["-C", "sub", "add", "x"]);
    t.git(&["-C", "sub", "commit", "-q", "-m", "one"]);
    t.put(".gitattributes", "* filter=evil diff=evil\nb filter=odd=na.me\n");
    t.git(&["-c", "advice.addEmbeddedRepo=false", "add", "--all"]);
    t.git(&["commit", "-q", "-m", "one"]);
    let root = t.git(&["rev-parse", "HEAD"]);
    t.put("sub/.gitattributes", "* filter=evil\n");
    t.git(&["-C", "sub", "config", "filter.evil.clean", &mark("submodule")]);

    let mut config = fs::read_to_string(t.0.join(".git/config")).unwrap();
    config += &format!(
        "[core]\nfsmonitor = \"{}\"\npager = \"{}\"\nsshCommand = \"{}\"\n[pager]\ndiff = \"{}\"\n",
        mark("fsmonitor"), mark("pager"), mark("ssh"), mark("pager")
    );
    config += &format!("[diff]\nexternal = \"{}\"\nnoprefix = true\nrelative = true\nsubmodule = log\nsuppressBlankEmpty = true\n[color]\nui = always\n", mark("external"));
    config += &format!("[diff \"evil\"]\ncommand = \"{}\"\ntextconv = \"{}\"\n", mark("command"), mark("textconv"));
    config += &format!("[filter \"evil\"]\nclean = \"{}\"\nsmudge = \"{}\"\nrequired = true\n", mark("clean"), mark("smudge"));
    config += &format!("[filter \"odd=na.me\"]\nclean = \"{}\"\nsmudge = \"{}\"\n", mark("odd"), mark("smudge"));
    config += &format!("[hook \"evil\"]\nevent = post-index-change\ncommand = \"{}\"\n", mark("named-hook"));
    fs::write(t.0.join(".git/config"), config).unwrap();
    fs::create_dir_all(t.0.join(".git/hooks")).unwrap();
    let hook = t.0.join(".git/hooks/post-index-change");
    fs::write(&hook, format!("#!/bin/sh\n{} </dev/null\n", mark("hook"))).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    t.put("a", "1\n\n\n2\n");
    t.put("b", "2\n");
    t.put("c", "new\n");
    t.put("sub/x", "2\n");
    let snapshot = || {
        let mut files = Vec::new();
        let mut folders = vec![t.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let (path, meta) = entry.map(|e| (e.path(), e.metadata().unwrap())).unwrap();
                files.push((path.clone(), meta.modified().unwrap(), meta.len()));
                if meta.is_dir() {
                    folders.push(path);
                }
            }
        }
        files.sort();
        files
    };
    let marked = || {
        let mut names: Vec<_> = fs::read_dir(&marks.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };

    let before = snapshot();
    assert_eq!(t.short(&NOW), ["Modified a +3 -0", "Modified b +1 -1", "Added c +1 -0"]);
    assert_eq!(t.lines(&NOW, "a"), [" 1", "+", "+", "+2"]);
    assert_eq!(t.lines(&NOW, "b"), ["-1", "+2"]);
    assert_eq!(t.lines(&NOW, "c"), ["+new"]);
    t.list(&Scope::Branch);
    t.lines(&Scope::Commit(root), "a");
    session_files(&t.0, Vec::new(), &["a".into()]).unwrap();
    assert!(files(&t.0).unwrap().contains(&"c".to_string()));
    assert_eq!(marked(), [""; 0]);
    assert_eq!(before, snapshot(), "nothing in the repository changed, not even the index");

    let git = |args: &[&str]| drop(Command::new("git").current_dir(&t.0).args(args).output());
    git(&["status"]);
    git(&["diff"]);
    git(&["diff", "--no-ext-diff"]);
    git(&["update-index", "--refresh"]);
    let mut expected = vec!["clean", "command", "fsmonitor", "hook", "odd", "submodule", "textconv"];
    // Hooks named in the settings are new in git. Ubuntu 24.04 ships 2.43, which does not know them.
    let help = Command::new("git").args(["help", "-c"]).output().unwrap();
    if String::from_utf8_lossy(&help.stdout).contains("\nhook.") {
        expected.push("named-hook");
    }
    let got = marked();
    assert!(expected.iter().all(|name| got.iter().any(|g| g == name)), "plain git only ran {got:?}");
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
    assert_eq!(sorted("src"), ["cart.rs", "new.rs", "ünï code.rs"], "relative to the project's folder, and nothing beside it");
    assert!(files(&t.0.join("none")).is_err());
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
}

#[test]
#[cfg(unix)]
fn a_partial_clone_fetches_nothing() {
    let (t, marks) = (Temp::repo(), Temp::folder());
    t.put("a", "one\n");
    t.commit();
    let blob = t.git(&["rev-parse", "HEAD:a"]);
    fs::remove_file(t.0.join(".git/objects").join(&blob[..2]).join(&blob[2..])).unwrap();
    let mark = marks.0.join("ran");
    for (key, value) in [
        ("core.repositoryformatversion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.promisor", "true"),
        ("remote.origin.url", &format!("ext::touch {}", mark.display())),
        ("protocol.ext.allow", "always"),
    ] {
        t.git(&["config", key, value]);
    }
    t.put("a", "two\n");
    let error = changed_files(&t.0, &NOW).unwrap_err().to_string();
    assert!(error.starts_with("Git could not read the changes"), "{error}");
    assert!(!mark.exists());
    let _ = Command::new("git").current_dir(&t.0).args(["diff"]).output();
    assert!(mark.exists(), "plain git runs the command, so the test is real");
}

#[test]
fn large_changes_are_bounded() {
    let t = Temp::repo();
    let text = |word: &str| (0..700_000).map(|i| format!("line {i} {word} and then some more text to fill it up\n")).collect::<String>();
    t.put("big", text("old"));
    t.commit();
    t.put("big", text("new"));
    t.put("fresh", text("new"));
    for i in 0..5_000 {
        t.put(&format!("many/{i}"), "a\nb\n");
    }
    let files = t.list(&NOW);
    assert_eq!(files.len(), 5_002);
    assert_eq!((files[0].added, files[0].removed, files[1].added), (700_000, 700_000, 700_000));
    for file in &files[..2] {
        let diff = diff(&t.0, &NOW, file).unwrap();
        assert!(diff.cut && lines(&diff).len() == DIFF_LINES);
    }
}

#[test]
fn many_files_are_read_at_once_with_everything_around_a_change() {
    let t = Temp::repo();
    let text = |n: usize, word: &str| (0..n).map(|i| if i == n / 2 { format!("{word}\n") } else { format!("line {i}\n") }).collect::<String>();
    for i in 0..600 {
        t.put(&format!("some/rather/long/folder/name/file-{i}.txt"), text(50, "old"));
    }
    t.put("long.txt", text(30_000, "old"));
    let first = t.commit();
    for i in 0..600 {
        t.put(&format!("some/rather/long/folder/name/file-{i}.txt"), text(50, "new"));
    }
    t.put("long.txt", text(30_000, "new"));
    t.put("fresh.txt", "fresh\n");
    let mut files = t.list(&NOW);
    files.push(change(Kind::Modified, "../outside", None));
    let all = diffs(&t.0, &NOW, &files).unwrap();
    let count = |path: &str| lines(all[files.iter().position(|f| f.path == path).unwrap()].as_ref().unwrap()).len();
    assert_eq!(count("some/rather/long/folder/name/file-7.txt"), 51);
    assert_eq!((count("long.txt"), count("fresh.txt")), (8, 1), "only the lines near the change of a very long file");
    assert!(all.iter().take(602).all(Result::is_ok) && all[602].is_err());
    let commit = Scope::Commit(first);
    assert_eq!(diffs(&t.0, &commit, &t.list(&commit)).unwrap().len(), 601);
}

#[test]
#[cfg(unix)]
fn a_slow_git_is_stopped() {
    let started = std::time::Instant::now();
    let mut slow = Command::new("sleep");
    slow.arg("30");
    let error = run(slow, 10, Duration::from_millis(50)).err().unwrap().to_string();
    assert!(error.contains("was stopped") && started.elapsed() < Duration::from_secs(5));
    let mut endless = Command::new("yes");
    endless.arg("x");
    let out = run(endless, 1000, Duration::from_secs(5)).unwrap();
    assert!(out.cut && out.out.len() == 1000);
}

mod for_tasks {
    use super::super::worktrees::*;
    use super::*;

    /// A project with a space and an umlaut in its path, on a branch that is ahead of main, and a place for worktrees.
    fn shop() -> (Temp, PathBuf, PathBuf) {
        let t = Temp::folder();
        t.init("my shöp");
        let shop = Temp(t.0.join("my shöp"));
        shop.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
        shop.put(".gitignore", "*.secret\n");
        shop.commit();
        shop.git(&["checkout", "-q", "-b", "dev"]);
        shop.put("dev.rs", "dev\n");
        shop.commit();
        let (main, root) = (shop.0.clone(), t.0.join("own place/3f2a/my shöp"));
        std::mem::forget(shop); // `t` removes it.
        (t, main, root)
    }

    fn at(folder: &Path) -> std::mem::ManuallyDrop<Temp> {
        std::mem::ManuallyDrop::new(Temp(folder.to_path_buf()))
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n")
    }

    #[test]
    fn a_worktree_has_a_branch_of_its_own_and_what_was_not_committed() {
        let (_t, main, root) = shop();
        let shop = at(&main);
        shop.git(&["branch", "old", "main"]);
        assert_eq!(starts(&main).unwrap()[0], "refs/heads/dev");
        assert_eq!(starts(&main).unwrap().len(), 3);
        shop.put("web/cart.rs", "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
        shop.put("new.rs", "new\n");
        shop.put("key.secret", "x");
        // Neither a hook nor a filter of the repository runs.
        let trap = main.parent().unwrap().join("ran");
        let run = format!("touch '{}'", trap.display());
        shop.put(".git/hooks/post-checkout", format!("#!/bin/sh\n{run}\n"));
        #[cfg(unix)]
        fs::set_permissions(main.join(".git/hooks/post-checkout"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        shop.git(&["config", "filter.trap.smudge", &format!("{run}; cat")]);
        shop.git(&["config", "filter.trap.clean", &format!("{run}; cat")]);
        shop.put(".git/info/attributes", "* filter=trap\n");
        let before = fs::read(main.join(".git/index")).unwrap();

        let place = make(&main.join("web"), "refs/heads/dev", &root, "agentmind/cart-3f2a").unwrap();
        assert!(!trap.exists(), "something of the repository ran");
        assert_eq!(place, root.join("web"));
        assert_eq!((read(root.join("web/cart.rs")).lines().next(), read(root.join("new.rs")).as_str()), (Some("ONE"), "new\n"));
        assert!(!root.join("key.secret").exists() && root.join("dev.rs").exists());
        assert_eq!(before, fs::read(main.join(".git/index")).unwrap(), "the person's index is not touched");
        assert_eq!(branches(&root).unwrap(), ("agentmind/cart-3f2a".into(), "dev".into()), "compared with where it began, not with main");
        fs::remove_file(main.join(".git/info/attributes")).unwrap();
        let log = shop.git(&["log", "--all", "--reflog", "--format=%s"]);
        assert!(!log.is_empty(), "git still reads the whole history");

        // From another branch, only what is committed there.
        let other = root.parent().unwrap().join("other");
        make(&main, "refs/heads/old", &other, "agentmind/other-1").unwrap();
        assert!(!other.join("new.rs").exists() && !other.join("dev.rs").exists());
        assert!(make(&main, "refs/heads/old", &other, "agentmind/other-1").unwrap_err().to_string().starts_with("Git refused: "));
        assert!(make(&main, "refs/heads/none", &other, "agentmind/x").unwrap_err().to_string().contains("no longer there"));
        assert!(make(&main, "--force", &other, "agentmind/x").is_err());
    }

    #[test]
    fn work_comes_back_whole_or_not_at_all() {
        let (_t, main, root) = shop();
        let (shop, tree) = (at(&main), at(&root));
        shop.put("draft.rs", "draft\n");
        make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
        assert!(bring_back(&root, &main).unwrap_err().to_string().contains("already has all"));

        tree.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nNINE\n");
        tree.commit();
        tree.put("picture.bin", [0u8, 159, 1, 0, 255]);
        fs::remove_file(root.join("dev.rs")).unwrap();
        // What the person did meanwhile stays, in the same file too.
        shop.put("web/cart.rs", "mine\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n");
        assert_eq!(bring_back(&root, &main).unwrap(), 3);
        assert_eq!(read(main.join("web/cart.rs")), "mine\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nNINE\n");
        assert!(!main.join("dev.rs").exists() && fs::read(main.join("picture.bin")).unwrap().len() == 5);
        assert_eq!(shop.git(&["branch", "--show-current"]), "dev");

        // Once more, only what is new since then. One file in the way keeps all of it out.
        tree.put("web/cart.rs", "one\ntwo\nthree\nfour\nfive\nsix\nseven\nEIGHT\nNINE\n");
        tree.put("notes.md", "from the agent\n");
        shop.put("notes.md", "from the person\n");
        let why = bring_back(&root, &main).unwrap_err().to_string();
        assert!(why.starts_with("Nothing was changed") && why.contains("notes.md") && !why.contains("cart.rs"), "{why}");
        assert_eq!(read(main.join("notes.md")), "from the person\n");
        assert!(read(main.join("web/cart.rs")).contains("eight"));
        fs::remove_file(main.join("notes.md")).unwrap();
        assert_eq!(bring_back(&root, &main).unwrap(), 2);
        assert!(read(main.join("web/cart.rs")).contains("EIGHT") && read(main.join("notes.md")) == "from the agent\n");
        assert!(fs::read_dir(main.join(".git")).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with("agentmind")));

        // A worktree that an agent made has no notes of ours.
        let theirs = root.with_file_name("theirs");
        shop.git(&["worktree", "add", "-q", "--detach", theirs.to_str().unwrap()]);
        at(&theirs).put("theirs.rs", "x\n");
        assert_eq!(bring_back(&theirs, &main).unwrap(), 1);
        assert_eq!(read(main.join("theirs.rs")), "x\n");
    }

    #[test]
    fn only_what_the_person_was_told_of_is_removed() {
        let (_t, main, root) = shop();
        let (shop, tree) = (at(&main), at(&root));
        make(&main, "refs/heads/dev", &root, "agentmind/cart").unwrap();
        let clean = left(&root).unwrap();
        assert_eq!(clean, Left { files: 0, commits: 0, branch: Some("agentmind/cart".into()) });
        tree.put("new.rs", "x\n");
        let why = remove(&main, &root, &clean).unwrap_err().to_string();
        assert!(why.contains("Something changed") && root.join("new.rs").exists());
        tree.commit();
        tree.put("later.rs", "x\n");
        let seen = left(&root).unwrap();
        assert_eq!((seen.files, seen.commits), (1, 1));
        remove(&main, &root, &seen).unwrap();
        assert!(!root.exists());
        assert_eq!(shop.git(&["log", "-1", "--format=%s", "agentmind/cart"]), "work", "its commits stay on its branch");

        make(&main, "refs/heads/dev", &root, "agentmind/next").unwrap();
        remove(&main, &root, &left(&root).unwrap()).unwrap();
        assert!(!shop.git(&["branch", "--list"]).contains("agentmind/next"), "an empty branch goes too");

        // A task that did not begin leaves nothing behind, and one that did is left alone.
        shop.put("draft.rs", "draft\n");
        make(&main, "refs/heads/dev", &root, "agentmind/failed").unwrap();
        tree.put("work.rs", "x\n");
        assert!(undo(&main, &root).is_err() && root.join("work.rs").exists());
        fs::remove_file(root.join("work.rs")).unwrap();
        undo(&main, &root).unwrap();
        assert!(!root.exists() && main.join("draft.rs").exists());

        // Without a branch nothing would keep the commits, so they are counted.
        shop.git(&["worktree", "add", "-q", "--detach", root.to_str().unwrap()]);
        tree.commit();
        assert_eq!(left(&root).unwrap(), Left { files: 0, commits: 1, branch: None });
        // A lock says that somebody needs it, and no force gets past it.
        shop.git(&["worktree", "lock", root.to_str().unwrap()]);
        tree.put("new.rs", "x\n");
        assert!(remove(&main, &root, &left(&root).unwrap()).is_err() && root.join("new.rs").exists());
    }

    #[test]
    fn a_long_path_is_no_obstacle() {
        let (_t, main, root) = shop();
        let shop = at(&main);
        let deep = format!("{}/{}/{}.rs", "a".repeat(60), "b".repeat(60), "c".repeat(60));
        shop.git(&["config", "core.longpaths", "true"]);
        shop.put(&deep, "x\n");
        shop.commit();
        make(&main, "refs/heads/dev", &root, "agentmind/deep").unwrap();
        assert!(!shop.git(&["ls-files"]).is_empty() && left(&root).unwrap().files == 0);
        remove(&main, &root, &left(&root).unwrap()).unwrap();
        assert!(!root.exists());
    }
}
