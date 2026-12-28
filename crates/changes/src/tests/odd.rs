//! Repositories that are strange, large, slow or hostile.

use super::*;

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
        [
            "+␛[31mred",
            "+<U+202E>abc<U+200B>",
            "+\tok é 🙂",
            "+\\ No newline at end of file",
            "+@@ -1 +1 @@",
            "+diff --git a/x b/x",
            "+␡␈"
        ]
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
    let names = [
        " lead",
        "-dash",
        ":(top)x",
        "a \"quote\"",
        "back\\slash",
        "new\nline",
        "star*",
        "tab\there",
        "ünï/日本",
        "[x]",
        "$(touch pwned)",
    ];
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
        mark("fsmonitor"),
        mark("pager"),
        mark("ssh"),
        mark("pager")
    );
    config += &format!(
        "[diff]\nexternal = \"{}\"\nnoprefix = true\nrelative = true\nsubmodule = log\nsuppressBlankEmpty = true\n[color]\nui = always\n",
        mark("external")
    );
    config += &format!("[diff \"evil\"]\ncommand = \"{}\"\ntextconv = \"{}\"\n", mark("command"), mark("textconv"));
    config += &format!(
        "[filter \"evil\"]\nclean = \"{}\"\nsmudge = \"{}\"\nrequired = true\n",
        mark("clean"),
        mark("smudge")
    );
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
        let mut names: Vec<_> =
            fs::read_dir(&marks.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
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
    let text = |word: &str| {
        (0..700_000).map(|i| format!("line {i} {word} and then some more text to fill it up\n")).collect::<String>()
    };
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
    let text = |n: usize, word: &str| {
        (0..n).map(|i| if i == n / 2 { format!("{word}\n") } else { format!("line {i}\n") }).collect::<String>()
    };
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
    let error = super::super::run::run(slow, 10, Duration::from_millis(50)).err().unwrap().to_string();
    assert!(error.contains("was stopped") && started.elapsed() < Duration::from_secs(5));
    let mut endless = Command::new("yes");
    endless.arg("x");
    let out = super::super::run::run(endless, 1000, Duration::from_secs(5)).unwrap();
    assert!(out.cut && out.out.len() == 1000);
}
