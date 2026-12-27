//! The changes of one session, and of one branch.

use super::*;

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
    assert!(
        all.iter().all(|diff| !diff.as_ref().unwrap().hunks.is_empty()),
        "the diffs have the same start as the list"
    );
    let (once, same) = super::of_session(&t.0, &commits, &edited).unwrap();
    assert!(same == files && matches!(once, Scope::Between { .. }), "one look finds the same");
    assert_eq!(diffs(&t.0, &once, &same).unwrap(), all);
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
    assert_eq!(
        t.short(&own(&[&two, &one]).unwrap()),
        ["Modified a +2 -0"],
        "only its commits, never what lies there now"
    );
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
        stream += &format!(
            "commit refs/heads/topic\ncommitter T <t@example.invalid> {} +0000\ndata 4\nwork\n{from}M 100644 inline a\ndata {}\n{text}\n",
            1_700_000_000 + i,
            text.len()
        );
    }
    let mut import =
        Command::new("git").current_dir(&t.0).args(["fast-import", "--quiet"]).stdin(Stdio::piped()).spawn().unwrap();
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
fn renamed_files_belong_to_whoever_edited_either_name() {
    let t = Temp::repo();
    let files =
        [("new", Some("old")), ("nested/", None), ("other", None)].map(|(path, old)| change(Kind::Modified, path, old));
    let kept = |edited: &str| session_files(&t.0, files.to_vec(), &[edited.into()]).unwrap().len();
    assert_eq!(["new", "old", "nested/src/a", "nest"].map(kept), [1, 1, 1, 0]);
}
