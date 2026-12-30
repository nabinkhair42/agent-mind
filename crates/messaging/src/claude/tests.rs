use super::mode::Mode;
use super::open::{answered, hand, says};
use super::settings::{quoted, reads, settings};
use super::*;
use crate::signal;
use agentmind::live::Answer;
use serde_json::json;

fn read(rows: &[Value]) -> Vec<Mode> {
    let file = std::env::temp_dir().join(format!(
        "agentmind-modes-{}-{:?}.jsonl",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&file, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    let modes = modes(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    modes
}

fn prompt(mode: &str) -> Value {
    json!({ "type": "user", "permissionMode": mode, "message": { "content": "made up" } })
}

#[test]
fn an_answer_reaches_only_the_question_it_is_for() {
    let data = std::env::temp_dir().join(format!("agentmind-answers-{}", std::process::id()));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    assert!(open::permit(&data, "s", "q1", &Answer::Allow).is_err(), "nobody is there");
    std::fs::write(signal(&data, "s", "alive"), "joins 2").unwrap();
    let file = signal(&data, "s", "answer");
    let (one, two) = (file.clone(), file.clone());
    std::thread::spawn(move || answered(&one, "q", None)); // The beginning of the name of another one.
    let waits = std::thread::spawn(move || answered(&two, "q1", None));
    assert!(open::permit(&data, "s", "q1", &Answer::AllowSession).is_err(), "an old mod did not offer that");
    open::permit(&data, "s", "q1", &Answer::Deny).unwrap();
    assert_eq!(waits.join().unwrap(), "deny");
    assert!(
        open::permit(&data, "s", "q2", &Answer::Allow).is_err() && !file.exists(),
        "a late answer stays for nobody"
    );
    let two = file.clone();
    let asked = json!({ "name": "Write", "suggestions": [{ "type": "setMode", "mode": "acceptEdits" }] });
    let waits = std::thread::spawn(move || answered(&two, "q3", Some(&asked)));
    open::permit(&data, "s", "q3", &Answer::AllowSession).unwrap();
    assert!(waits.join().unwrap().contains(r#""destination":"session""#));

    note_job("s", Some((7, None)));
    assert_eq!(job_turn("s").as_deref(), Some("job-7"));
    note_job("s", None);
    assert_eq!(job_turn("s"), None);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn it_goes_on_in_the_last_mode_and_never_without_any_check() {
    let mode = |modes: &[Mode]| super::mode(modes, false).to_string();
    assert_eq!(mode(&[]), "default");
    assert_eq!(mode(&read(&[prompt("auto"), prompt("acceptEdits")])), "acceptEdits");
    let chosen = json!({ "type": "permission-mode", "permissionMode": "plan" });
    let said = json!({ "type": "assistant", "message": { "content": r#"{"permissionMode":"auto"}"# } });
    let mut helper = prompt("auto");
    helper["isSidechain"] = json!(true);
    assert_eq!(mode(&read(&[prompt("auto"), chosen, said, helper])), "plan");
    // The apps repeat an old mode behind each prompt.
    let old = json!({ "type": "permission-mode", "permissionMode": "default" });
    let mut in_app = prompt("auto");
    in_app["entrypoint"] = json!("claude-vscode");
    let rows = [in_app.clone(), old.clone(), in_app, old];
    assert_eq!([mode(&read(&rows[..2])), mode(&read(&rows))], ["auto", "auto"]);
    for other in ["bypassPermissions", "somethingNew"] {
        assert_eq!(mode(&read(&[prompt("auto"), prompt(other)])), "default");
    }
    assert_eq!(super::mode(&read(&[prompt(BYPASS)]), true), BYPASS, "only after a yes of the person");
}

#[test]
fn a_session_may_read_the_files_of_who_started_it() {
    assert_eq!(
        [reads("/home/me/.agentmind/pictures"), reads(r"C:\Users\me\pictures")],
        ["Read(//home/me/.agentmind/pictures/**)", "Read(//c/Users/me/pictures/**)"]
    );
    let rules = |sender| {
        serde_json::from_str::<Value>(&settings(Path::new("/data"), sender)).unwrap()["permissions"]["allow"].take()
    };
    assert_eq!(rules(None), json!(["Read(//data/pictures/**)", "Read(//data/files/**)"]));
    let ana = "00112233445566778899aabbccddeeff";
    assert_eq!(
        rules(Some(&format!("{ana}0011"))),
        json!([format!("Read(//data/pictures/from-{ana}/**)"), format!("Read(//data/files/from-{ana}/**)")])
    );
}

#[test]
fn an_agent_can_run_the_command_wherever_it_is() {
    let quoted = |path: &str| quoted(path.into());
    assert_eq!(
        [quoted("/opt/agentmind"), quoted("C:/Müller/agentmind.exe")],
        ["/opt/agentmind", "C:/Müller/agentmind.exe"]
    );
    assert_eq!([quoted("/My Apps/$x/agentmind"), quoted("/it's/agentmind")], ["'/My Apps/$x/agentmind'", "agentmind"]);
}

#[test]
fn the_mod_hears_at_once_when_the_queue_changes() {
    let file = std::env::temp_dir().join(format!("agentmind-says-{}.waiting", std::process::id()));
    let (mut out, mut turn) = (Vec::new(), 0);
    let written = |seconds| {
        let file = std::fs::File::create(&file).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
    };
    says(&file, &mut out, |_| {
        turn += 1;
        match turn {
            3 => written(1),
            5 => written(2),
            7 => std::fs::write(file.with_extension("stop"), "turn-1").unwrap(),
            8 => std::fs::write(file.with_extension("stop"), "turn-1\nlook").unwrap(),
            12 => std::fs::remove_file(&file).unwrap(),
            _ => {}
        }
        (turn < 51).then_some((turn == 1).then_some("live"))
    })
    .unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "beat\nlive\nlook\nlook\nstop turn-1\nagain\nbeat\n");
    assert!(!file.with_extension("stop").exists());
}

#[test]
fn the_engine_hears_every_sign_and_not_only_the_first() {
    let data = std::env::temp_dir().join(format!("agentmind-wakes-{}", std::process::id()));
    let mut seen = vec![crate::signs(&data)];
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(20));
        wake(&data, "s");
        let now = crate::signs(&data);
        assert!(!seen.contains(&now), "{seen:?}");
        seen.push(now);
    }
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_stop_that_nobody_takes_is_gone() {
    let data = std::env::temp_dir().join(format!("agentmind-claude-stop-{}", std::process::id()));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    let file = signal(&data, "s", "stop");
    assert!(hand(&data, "s", "stop", "t").is_err() && !file.exists(), "there is no add-on");
    std::fs::write(signal(&data, "s", "alive"), "").unwrap();
    assert!(hand(&data, "s", "stop", "t").is_err() && !file.exists());
    let taken = file.clone();
    let child = std::thread::spawn(move || while std::fs::remove_file(&taken).is_err() {});
    hand(&data, "s", "stop", "t").unwrap();
    child.join().unwrap();
    std::fs::remove_dir_all(&data).unwrap();
}

#[test]
fn a_session_of_the_background_keeps_the_options_that_forbid_it_things() {
    let home = std::env::temp_dir().join(format!("agentmind-jobs-{}", std::process::id()));
    std::fs::create_dir_all(home.join("jobs/short")).unwrap();
    let (transcript, data) = (home.join("projects/w/id.jsonl"), home.join("data"));
    let row = json!({ "id": "short", "kind": "background" });
    let kept = |state: &str, model: Option<&str>| {
        std::fs::write(home.join("jobs/short/state.json"), state).unwrap();
        carried(&data, &transcript, &row, &Choice::new(model, None)).map_err(|e| e.to_string())
    };
    let flags = |flags: Value| json!({ "respawnFlags": flags }).to_string();
    let ours = data.join("claude-mod");
    let all = json!([
        "--model",
        "haiku",
        "--permission-mode=plan",
        "--dangerously-skip-permissions",
        "--plugin-dir",
        ours,
        "--settings",
        "{agentmind@inline}",
        "--disallowedTools",
        "Bash"
    ]);
    assert_eq!(kept(&flags(all.clone()), None).unwrap(), ["--model=haiku", "--disallowedTools", "Bash"]);
    assert_eq!(kept(&flags(all), Some("opus")).unwrap(), ["--disallowedTools", "Bash"]);
    let refused = Err(Blocked::OtherRights.to_string());
    for state in ["{", "{}", &flags(json!(["--settings", "theirs.json"])), &flags(json!(["--model"]))] {
        assert_eq!(kept(state, None), refused, "{state}");
    }
    std::fs::remove_file(home.join("jobs/short/state.json")).unwrap();
    assert!(carried(&data, &transcript, &row, &Choice::default()).is_err());
    let open = json!({ "kind": "interactive" });
    assert!(carried(&data, &transcript, &open, &Choice::default()).unwrap().is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn only_a_refusal_keeps_finished_sessions_from_going_on() {
    assert_eq!(allowed(Err(Blocked::BackgroundOff.into())), Err(Blocked::BackgroundOff));
    assert_eq!(
        [Err("no answer".into()), Err(Error::NoCommand("claude".into())), Ok(Vec::new())].map(allowed),
        [Ok(true); 3]
    );
}

#[test]
fn an_added_account_that_does_not_answer_counts_as_it_was() {
    let own = Some(PathBuf::from("/made/up/claude-2"));
    let none = || Err("nothing".into());
    let after = |rows: Res<Vec<Value>>| remembered(&own, rows).unwrap();
    assert!(after(none()).is_empty());
    let rows = vec![json!({ "sessionId": "remembered", "pid": 1 })];
    assert_eq!(after(Ok(rows.clone())), rows);
    assert_eq!(after(none()), rows);
    assert_eq!(listed_by("remembered"), Some(own.clone()));
    assert!(after(Ok(Vec::new())).is_empty() && after(none()).is_empty());
    assert_eq!(listed_by("remembered"), None);
    assert!(remembered(&None, none()).is_err(), "without the usual one nobody knows what is open");
}

#[test]
fn only_commands_count_as_going_on_behind_a_session() {
    let tasks = [
        serde_json::json!({ "id": "a", "type": "shell", "status": "running", "description": " Run all tests\nand more", "command": "cargo test" }),
        serde_json::json!({ "task_id": "b", "task_type": "local_bash", "description": "" , "command": "npm run dev -- --token=zebrafish1" }),
        serde_json::json!({ "id": "c", "type": "subagent", "status": "running", "description": "Look around" }),
        serde_json::json!({ "id": "d", "type": "monitor", "status": "running" }),
    ];
    let behind = super::commands_behind(&tasks);
    assert_eq!([&*behind[0], &*behind[2]], ["Run all tests", "A command"]);
    assert!(
        behind.len() == 3 && behind[1].starts_with("npm run dev") && !behind[1].contains("zebrafish1"),
        "{behind:?}"
    );
}
