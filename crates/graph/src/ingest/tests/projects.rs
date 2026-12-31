use super::*;

#[test]
fn quiet_commits_are_found_and_those_of_others_are_not() {
    let (dir, mut store) = setup("commits");
    let repo = dir.join("repo");
    run_git(&repo, &["init", "-q"]);
    let path = dir.join(format!("{A}.jsonl"));
    write(&path, &[bash(&now(&store), "c1", &repo, "cargo test && git commit -qam \"Add the \\\"big\\\" coupon\"")]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Add the \"big\" coupon"]);
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Work of another agent"]);
    append(&path, format!("{}\n", result(&now(&store), "c1", "abc Work of another agent")).as_bytes());
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    let commits = |store: &Store| column(store, "SELECT label FROM node WHERE kind = 'commit'");
    assert_eq!(commits(&store).len(), 1, "{:?}", commits(&store));
    assert!(commits(&store)[0].ends_with(" Add the \"big\" coupon"));

    let elsewhere =
        bash(&now(&store), "c2", &dir, &format!("cd {}; git commit -qm 'Fix the login page'", repo.display()));
    append(&path, format!("{elsewhere}\n").as_bytes());
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Fix the login page"]);
    append(&path, format!("{}\n", result(&now(&store), "c2", "")).as_bytes());
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(commits(&store).len(), 2, "{:?}", commits(&store));
    assert!(ingester.asked.answers.keys().all(|(_, args)| args[0] != "log"), "a log is kept once, in `logs`");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_command_without_a_time_hides_no_commits() {
    let (dir, mut store) = setup("no-time");
    let repo = dir.join("repo");
    run_git(&repo, &["init", "-q"]);
    let ago = |seconds: i64| -> String {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)";
        store.conn.query_row(sql, [format!("-{seconds} seconds")], |r| r.get(0)).unwrap()
    };
    let (committed, asked) = (ago(60), ago(120));
    let commit =
        ["-c", "user.name=t", "-c", "user.email=t", "commit", "-q", "--allow-empty", "-m", "Add the first coupon"];
    let made = Command::new("git").current_dir(&repo).env("GIT_COMMITTER_DATE", committed).args(commit).status();
    assert!(made.unwrap().success());
    let (path, at) = (dir.join(format!("{A}.jsonl")), now(&store));
    let call = bash("", "c1", &repo, "git commit -qm 'Another thing'");
    write(&path, &[call, result(&at, "c1", "")]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    let call = bash(&asked, "c2", &repo, "git commit -qm 'Add the first coupon'");
    append(&path, format!("{call}\n{}\n", result(&at, "c2", "")).as_bytes());
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'").len(), 1);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_in_quotes_can_have_a_space() {
    let named = |command| folders(command).collect::<Vec<_>>();
    assert_eq!(
        named(r#"cd "/work/my shop" && git -C 'my blog' commit; cd shop/ && cd "$HOME"/x"#),
        ["/work/my shop", "my blog", "shop/", "$HOME"]
    );
    assert_eq!(
        named(r#"{"cmd":"cd \"/work/my shop\" && git commit","workdir":"C:\\my work\\shop"}"#),
        ["/work/my shop", r"C:\\my work\\shop"]
    );
    assert_eq!(named(r#"echo "a cd" && cd /work/shop && git commit -m "Add it""#), ["/work/shop"]);
    assert_eq!(named(r#"workdir: 'shop', cd C:\work\shop; cd "/work"#), ["shop", r"C:\work\shop", "/work"]);

    let (dir, mut store) = setup("space");
    let (shop, path) = (dir.join("my shop"), dir.join(format!("{A}.jsonl")));
    run_git(&shop, &["init", "-q"]);
    let at = now(&store);
    write(
        &path,
        &[bash(&at, "c1", &dir, "cd \"my shop\" && git commit -qm 'Add the first coupon'"), result(&at, "c1", "")],
    );
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
    Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'").len(), 1);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_of_git_bash_is_the_one_that_windows_means() {
    let known = |path| from_git_bash(path).map(|path| tidy(&path));
    assert_eq!(known("/C/Users/me/shop"), Some("c:/Users/me/shop".into()));
    assert_eq!(["/cart/shop", "c/shop", "/", "/é/shop", "../c/shop"].map(known), [None, None, None, None, None]);
    let joined = if cfg!(windows) { "c:/work/shop" } else { "/c/work/shop" };
    assert_eq!(join("c:/work", "/c/work/shop"), joined);
}

#[test]
fn a_folder_can_become_a_repository_and_get_a_remote_while_it_is_read() {
    let (dir, mut store) = setup("becomes");
    let (shop, path) = (dir.join("shop"), dir.join(format!("{A}.jsonl")));
    std::fs::create_dir_all(&shop).unwrap();
    write(&path, &[bash(&now(&store), "c1", &shop, "git init -q && git commit -qm 'Add the first coupon'")]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &path).unwrap();
    let labels = |store: &Store, kind: &str| column(store, &format!("SELECT label FROM node WHERE kind = '{kind}'"));
    let goes_on = |store: &mut Store, ingester: &mut Ingester| {
        append(&path, format!("{}\n", result(&now(store), "c1", "")).as_bytes());
        append(
            &path,
            format!("{}\n", json!({"type":"user","timestamp":now(store),"cwd":&shop,"message":{"content":"Go on"}}))
                .as_bytes(),
        );
        ingester.file(store, Agent::Claude, &path).unwrap();
    };
    run_git(&shop, &["init", "-q"]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "commit").len(), 1);
    run_git(&shop, &["remote", "add", "origin", "https://github.com/me/shop.git"]);
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "project"), ["local/shop"], "git is not asked each time");
    ingester.projects.values_mut().for_each(|(_, asked)| *asked = asked.checked_sub(ASK_AGAIN).unwrap());
    ingester.asked.answers.values_mut().for_each(|(at, _)| *at -= ASK_AGAIN.as_secs() as i64 + 1);
    // A known project goes on under its name until git answers, which here it does in this read.
    ingester.asked.at_once = true;
    goes_on(&mut store, &mut ingester);
    assert_eq!(labels(&store, "project"), ["github.com/me/shop"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_commit_is_not_lost_when_git_does_not_answer() {
    let (dir, mut store) = setup("stuck");
    let (at, repo, path) = (now(&store), dir.join("shop"), dir.join(format!("{A}.jsonl")));
    run_git(&repo, &["init", "-q"]);
    write(&path, &[bash(&at, "c1", &repo, "git commit -m x"), result(&at, "c1", "[main 1a2b3c4] Add coupons")]);
    let mut ingester = Ingester::new();
    ingester.stuck.insert(tidy(&repo.to_string_lossy()), Instant::now());
    assert!(matches!(ingester.file(&mut store, Agent::Claude, &path), Err(Error::GitSilent)));
    assert!(!store.recent("", 24).unwrap().contains("1a2b3c4"));
    ingester.stuck.clear();
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap(), "it is read again");
    assert!(store.recent("", 24).unwrap().contains("1a2b3c4 Add coupons"));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_comes_in_while_git_does_not_answer_and_nobody_waits_for_it() {
    let (dir, mut store) = setup("silent");
    let (repo, path) = (dir.join("shop"), dir.join(format!("{A}.jsonl")));
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["remote", "add", "origin", "https://github.com/me/shop.git"]);
    let mut first = user(&now(&store), "Add coupons");
    first["cwd"] = json!(&repo);
    write(&path, &[first]);
    let mut ingester = Ingester::new();
    // A stand-in for a git that never answers: the question went out, and no answer comes.
    let remote = ["remote", "get-url", "origin"].map(String::from).to_vec();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(3)).unwrap();
    ingester.asked.open.insert((tidy(&repo.to_string_lossy()), remote), long_ago);
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap(), "it does not wait for git");
    let labels = |store: &Store| column(store, "SELECT label FROM node WHERE kind IN ('project', 'file') ORDER BY id");
    assert_eq!(labels(&store), ["local/shop"]);

    let mut edited = edit(&now(&store), &repo.join("cart.rs").to_string_lossy());
    edited["cwd"] = json!(&repo);
    append(&path, format!("{edited}\n").as_bytes());
    let other = Store::open(&dir.join("t.db")).unwrap();
    // As if it went out just now: the reader waits for it a moment, with no transaction open.
    ingester.asked.open.values_mut().for_each(|asked| *asked = Instant::now());
    let (read, writes) = std::thread::scope(|scope| {
        let read = scope.spawn(|| ingester.file(&mut store, Agent::Claude, &path).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        let begun = Instant::now();
        other.conn.execute("INSERT INTO meta VALUES ('made-up', '1')", []).unwrap();
        let writes = begun.elapsed();
        (read.join().unwrap(), writes)
    });
    assert!(!read && writes < Duration::from_secs(1), "another writes at once, and the edit waits: {writes:?}");
    assert_eq!(labels(&store), ["local/shop"], "no file under a project that is not its own");

    ingester.asked.open.clear(); // Git answers from now on.
    assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
    assert_eq!(labels(&store), ["cart.rs", "github.com/me/shop"], "it moved, and the folder's own project is gone");
    drop((store, other));
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_program_that_does_not_answer_is_stopped() {
    let begun = Instant::now();
    let cut = output(Command::new("sleep").arg("20"), Duration::from_millis(100)).unwrap_err();
    assert!(cut.kind() == std::io::ErrorKind::TimedOut && begun.elapsed() < Duration::from_secs(15));
    assert_eq!(output(Command::new("echo").arg("hi"), Duration::from_secs(5)).unwrap().stdout, b"hi\n");
}

#[test]
fn tasks_without_a_project_stand_under_one() {
    let (dir, mut store) = setup("alone");
    let home = dir.join("AgentMind");
    let at = now(&store);
    let edit = |cwd: &Path, file: &str| {
        let part = json!({"type":"tool_use","id":"e","name":"Edit","input":{"file_path":cwd.join(file)}});
        json!({"type":"assistant","timestamp":&at,"cwd":cwd,"message":{"content":[part]}})
    };
    let folders = ["2026-01-31-1", "2026-01-31-2", "2026-01-31-3", "shop", "notes"];
    let files: Vec<_> =
        (1..).zip(folders).map(|(n, name)| (home.join(name), dir.join(format!("{n}{}.jsonl", &A[1..])))).collect();
    for (folder, file) in &files {
        std::fs::create_dir_all(folder).unwrap();
        write(file, &[edit(folder, "index.html")]);
    }
    // The agent of the second made a repository there, and `shop` is one of the person.
    run_git(&files[1].0, &["init", "-q"]);
    run_git(&files[3].0, &["init", "-q"]);
    let read = |store: &mut Store| {
        for (_, file) in &files {
            Ingester::new().file(store, Agent::Claude, file).unwrap(); // As after a restart.
        }
    };
    read(&mut store);
    let filed = |store: &Store| {
        column(
            store,
            "SELECT substr(e.src, 9, 1) || ' ' || p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' ORDER BY 1",
        )
    };
    let none = |n: u8| format!("{n} {}", crate::alone::PROJECT);
    assert_eq!(filed(&store), [none(1), none(2), none(3), "4 local/shop".into(), "5 local/notes".into()]);
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'project'").len(), 3);
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'file' AND label = 'index.html'").len(), 5);
    run_git(&files[1].0, &["remote", "add", "origin", "https://github.com/me/game.git"]);
    append(&files[1].1, format!("{}\n", edit(&files[1].0, "more.html")).as_bytes());
    read(&mut store);
    assert_eq!(filed(&store)[..3], [none(1), "2 github.com/me/game".into(), none(3)]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sessions_move_with_the_name_of_their_project_and_with_nothing_else() {
    let (dir, mut store) = setup("renamed");
    let (shop, other) = (dir.join("shop"), dir.join("other"));
    std::fs::create_dir_all(shop.join("api")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let said =
        |cwd: &Path, text: &str| json!({"type":"user","timestamp":now(&store),"cwd":cwd,"message":{"content":text}});
    let file = |name: &str, n: u8| dir.join(name).join(format!("{n}{}.jsonl", &A[1..]));
    write(&file("shop", 1), &[said(&shop, "one")]);
    write(&file("shop", 2), &[said(&shop.join("api"), "two")]);
    write(&file("shop", 3), &[said(&shop, "three")]);
    write(&file("other", 3), &[said(&other, "three")]);
    let more = said(&shop, "more");
    let read =
        |store: &mut Store, ingester: &mut Ingester, path: &Path| ingester.file(store, Agent::Claude, path).unwrap();
    for path in [file("shop", 1), file("shop", 2), file("shop", 3), file("other", 3)] {
        read(&mut store, &mut Ingester::new(), &path);
    }
    append(&file("shop", 3), format!("{more}\n").as_bytes());
    read(&mut store, &mut Ingester::new(), &file("shop", 3));
    let filed = |store: &Store| {
        column(
            store,
            "SELECT substr(e.src, 9, 1) || ' ' || p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' ORDER BY 1",
        )
    };
    assert_eq!(filed(&store), ["1 local/shop", "2 local/api", "3 local/other", "3 local/shop"]);
    // What an older AgentMind left behind: the first stands under both names.
    let origin = |folder: &Path, url: &str| run_git(folder, &["remote", "add", "origin", url]);
    run_git(&shop, &["init", "-q"]);
    origin(&shop, "https://github.com/me/shop.git");
    let at = now(&store);
    let tx = store.conn.transaction().unwrap();
    put_node(&tx, "project:github.com/me/shop", "project", "github.com/me/shop", "", &at).unwrap();
    put_edge(&tx, &format!("session:1{}", &A[1..]), "in", "project:github.com/me/shop", &at).unwrap();
    tx.commit().unwrap();
    let before = store.changes(0).unwrap().cursor;

    // Stopped in the middle, nothing has changed.
    let tx = store.conn.transaction().unwrap();
    let mut ingester = Ingester::new();
    ingester.asked.at_once = true;
    ingester.project(&tx, &shop.to_string_lossy()).unwrap();
    drop(tx);
    assert_eq!(filed(&store).len(), 5);
    Ingester::new().move_quiet(&mut store).unwrap();
    assert_eq!(
        filed(&store),
        ["1 github.com/me/shop", "2 github.com/me/shop", "3 github.com/me/shop", "3 local/other"]
    );
    assert_eq!(
        column(&store, "SELECT label FROM node WHERE kind = 'project' ORDER BY label"),
        ["github.com/me/shop", "local/other"]
    );
    let sent = store.changes(before).unwrap().rows;
    assert_eq!(
        sent.iter()
            .filter(|(id, _, links)| id.starts_with("session:")
                && links.iter().any(|[rel, to, _]| rel == "in" && to == "project:github.com/me/shop"))
            .count(),
        3
    );
    assert!(sent.iter().any(|(id, text, _)| id.starts_with("project:local/") && text.is_none()));

    // Another name later. A second checkout keeps the old one, and so does the session that worked in both.
    run_git(&other, &["init", "-q"]);
    origin(&other, "https://github.com/me/shop.git");
    Ingester::new().move_quiet(&mut store).unwrap();
    run_git(&shop, &["remote", "set-url", "origin", "https://github.com/we/shop.git"]);
    append(&file("shop", 1), format!("{more}\n").as_bytes());
    read(&mut store, &mut Ingester::new(), &file("shop", 1));
    assert_eq!(filed(&store), ["1 github.com/we/shop", "2 github.com/we/shop", "3 github.com/me/shop"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn files_have_one_id_on_every_system() {
    assert_eq!(tidy("C:\\Me\\.\\app\\"), "c:/Me/app");
    assert_eq!(join("c:/Me/app", "src\\cart.rs"), "c:/Me/app/src/cart.rs");
    assert_eq!(join("/n/app", "../app-two/./a//b.rs"), "/n/app-two/a/b.rs");

    let (dir, mut store) = setup("ids");
    for folder in ["one/app", "two/app", "two/app-two"] {
        run_git(&dir.join(folder), &["init", "-q"]);
    }
    run_git(&dir.join("one/app"), &["remote", "add", "origin", "git@github.com:me/app.git"]);
    let mut ingester = Ingester::new();
    ingester.asked.at_once = true;
    let tx = store.conn.transaction().unwrap();
    let mut id = |cwd: &str, file: &str| {
        let src = Source { cwd: dir.join(cwd).to_string_lossy().into(), ..Source::default() };
        let mut pass = Pass { session: "s".into(), ..Pass::new(src, None) };
        ingester.edited(&tx, &mut pass, &dir.join(file).to_string_lossy(), "").unwrap();
        tx.query_row("SELECT id FROM node ORDER BY rowid DESC LIMIT 1", [], |r| r.get::<_, String>(0)).unwrap()
    };
    assert_eq!(id("one/app/src", "one/app/src/a.rs"), "file:github.com/me/app:src/a.rs");
    assert_eq!(id("one/app", "one/app/.claude/worktrees/w/src/b.rs"), "file:github.com/me/app:src/b.rs");
    let (local, other) = (id("two/app", "two/app/c.rs"), id("two/app", "two/app-two/d.rs"));
    assert!(
        local.starts_with("file:local/") && local.ends_with(":c.rs") && other.ends_with(":d.rs"),
        "{local} {other}"
    );
    assert_ne!(local.split(':').nth(1), other.split(':').nth(1));
    assert_eq!(ingester.project(&tx, "").unwrap().label, "local/unknown", "an empty folder is not our own repository");
    drop(tx);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_that_moved_goes_on_from_its_new_folder() {
    let (dir, mut store) = setup("relocated");
    let at = now(&store);
    let said = |folder: &str| {
        let mut row = user(&at, "Go on");
        row["cwd"] = json!(folder);
        row
    };
    let moved = |folder: &str| json!({"type":"relocated","relocatedCwd":folder,"sessionId":A});
    let (first, second) = (dir.join(format!("-none-scratch/{A}.jsonl")), dir.join(format!("-none-shop/{A}.jsonl")));
    let places = |store: &Store| column(store, "SELECT cwd FROM source");
    let projects = |store: &Store| {
        column(
            store,
            "SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' UNION SELECT label FROM node WHERE kind = 'project'",
        )
    };
    write(&first, &[said("/none/scratch")]);
    Ingester::new().file(&mut store, Agent::Claude, &first).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/scratch".into()], vec!["local/scratch".into()]));
    // Claude Code moves the transcript along. The rows from before keep their folder.
    std::fs::remove_file(&first).unwrap();
    let rows = [said("/none/scratch"), moved("/none/other"), moved("/none/shop"), said("/none/shop/src")];
    write(&second, &rows);
    Ingester::new().file(&mut store, Agent::Claude, &second).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/shop".into()], vec!["local/shop".into()]));

    // A graph from before this still has the first folder.
    let old = format!(
        "UPDATE source SET cwd = '/none/scratch'; DELETE FROM meta WHERE key = 'relocated';
         INSERT INTO source(path, offset, session, cwd, title, custom_title, size) VALUES ('/p/-none-shop/{A}/subagents/agent-a1.jsonl', 0, 'agent-a1', '/none/shop', '', 0, 5), ('/p/-none-shop/other.jsonl', 0, 'other', '/none/shop', '', 0, 5);"
    );
    store.conn.execute_batch(&old).unwrap();
    drop(store);
    let mut store = Store::open(&dir.join("t.db")).unwrap();
    assert_eq!(
        column(&store, "SELECT session FROM source WHERE size = -1"),
        [A],
        "only the one that moved is read again"
    );
    store.conn.execute("DELETE FROM source WHERE size = 5", []).unwrap();
    Ingester::new().file(&mut store, Agent::Claude, &second).unwrap();
    assert_eq!((places(&store), projects(&store)), (vec!["/none/shop".into()], vec!["local/shop".into()]));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_repository_behind_a_link_is_one_project_with_its_worktrees() {
    let (dir, mut store) = setup("behind a link");
    let (shop, link) = (dir.join("shop"), dir.join("link"));
    run_git(&shop, &["init", "-q", "-b", "main"]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "first"]);
    run_git(&shop, &["worktree", "add", "-q", "-b", "cart", "../cart"]);
    std::os::unix::fs::symlink(&shop, &link).unwrap();
    // As version 0.8.7 kept a session that came through the link.
    let old = format!(
        "INSERT INTO meta VALUES ('folder:{0}', 'local/old'); INSERT INTO node(id, kind, label, body, at) VALUES ('project:local/old', 'project', 'local/link', '', ''), ('session:quiet', 'session', 'Quiet', '', ''); INSERT INTO edge(src, rel, dst, at) VALUES ('session:quiet', 'in', 'project:local/old', '')",
        link.display()
    );
    store.conn.execute_batch(&old).unwrap();
    let at = now(&store);
    for (n, folder) in [(1, &link), (2, &dir.join("cart")), (3, &shop)] {
        let path = dir.join(format!("{n}{}.jsonl", &A[1..]));
        let mut row = user(&at, "Go on");
        row["cwd"] = json!(folder);
        write(&path, &[row]);
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
    }
    let found = "SELECT count(*), count(DISTINCT dst) FROM edge WHERE rel = 'in'";
    let found: (i64, i64) = store.conn.query_row(found, [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'project'"), ["local/shop"]);
    assert_eq!(found, (4, 1));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_in_a_worktree_belongs_to_the_repository() {
    let (dir, mut store) = setup("in worktrees");
    let dir = if cfg!(unix) { dir.canonicalize().unwrap() } else { dir };
    let (shop, own, inner) = (dir.join("shop"), dir.join("far/shop"), dir.join("shop/.claude/worktrees/cart"));
    run_git(&shop, &["init", "-q", "-b", "main"]);
    run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let at = now(&store);
    let said = |folder: &Path| {
        let mut row = user(&at, "Go on");
        row["cwd"] = json!(folder);
        row
    };
    let (moves, starts) = (dir.join(format!("{A}.jsonl")), dir.join("33333333-3333-3333-3333-333333333333.jsonl"));
    write(&moves, &[said(&shop)]);
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &moves).unwrap();
    run_git(&shop, &["worktree", "add", "-q", "-b", "cart", ".claude/worktrees/cart"]);
    run_git(&shop, &["worktree", "add", "-q", "-b", "own", "../far/shop"]);
    write(&moves, &[said(&shop), said(&inner.join("src"))]);
    write(&starts, &[said(&own)]);
    let places = |store: &Store| -> Vec<(String, String)> {
        let mut stmt = store.conn.prepare("SELECT cwd, worktree FROM source ORDER BY session").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let text = |path: &Path| tidy(&path.to_string_lossy());
    let count = |store: &Store, sql: &str| store.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    for path in [&moves, &starts] {
        ingester.file(&mut store, Agent::Claude, path).unwrap();
    }
    let found = places(&store);
    assert_eq!(
        (tidy(&found[0].0), tidy(&found[0].1)),
        (text(&shop), text(&inner)),
        "it moved, and is resumed where it began"
    );
    assert_eq!((tidy(&found[1].0), found[1].1.as_str()), (text(&own), ""));

    // A graph from before this looks at the end of the transcript once more.
    store.conn.execute("UPDATE source SET worktree = '', used = NULL", []).unwrap();
    ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &moves).unwrap();
    assert_eq!(tidy(&places(&store)[0].1), text(&inner));

    run_git(&shop, &["worktree", "remove", "../far/shop"]);
    for mut ingester in [ingester, Ingester::new()] {
        write(&starts, &[said(&own), said(&own), said(&own)]);
        store.conn.execute("DELETE FROM source WHERE cwd LIKE '%far%'", []).unwrap();
        ingester.file(&mut store, Agent::Claude, &starts).unwrap();
        assert_eq!(count(&store, "SELECT count(DISTINCT dst) FROM edge WHERE rel = 'in'"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM node WHERE kind = 'project' AND label = 'local/shop'"), 1);
    }
    let main = |folder: &Path| {
        main_of_removed(&store.conn, folder.to_str().unwrap())
            .unwrap()
            .map(|main| Path::new(&main).canonicalize().unwrap())
    };
    assert_eq!([main(&own.join("src")), main(&dir)], [Some(shop.canonicalize().unwrap()), None]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn remotes_match_across_computers() {
    let hosts = parse_ssh_hosts("Host work other\n  User git\n  HostName github.com\nHost *\n  Port 22\n");
    for url in [
        "git@github.com:Me/App.git",
        "https://user:p@ss@github.com/me/app/",
        "ssh://git@github.com:22/me/app.git",
        "ssh://git@ssh.github.com:443/me/app.git",
        "git@github.com-work:me/app.git",
        "work:me/app",
    ] {
        assert_eq!(normalize_remote(url, &hosts).as_deref(), Some("github.com/me/app"), "{url}");
    }
    for url in ["/srv/app.git", "../app", "file:///srv/app.git", "C:\\repos\\app"] {
        assert_eq!(normalize_remote(url, &hosts), None, "{url}");
    }
}
