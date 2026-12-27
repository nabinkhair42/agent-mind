use super::mode::Mode;
use super::open::{answered, says};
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

fn prompt(mode: &str, kind: Option<&str>) -> Value {
    json!({ "type": "user", "permissionMode": mode, "sessionKind": kind, "message": { "content": "made up" } })
}

#[test]
fn an_answer_reaches_only_the_question_it_is_for() {
    let data = std::env::temp_dir().join(format!("agentmind-answers-{}", std::process::id()));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    assert!(permit(&data, "s", "q1", &Answer::Allow).is_err(), "nobody is there");
    std::fs::write(signal(&data, "s", "alive"), "joins 2").unwrap();
    let file = signal(&data, "s", "answer");
    let (one, two) = (file.clone(), file.clone());
    std::thread::spawn(move || answered(&one, "q", None)); // The beginning of the name of another one.
    let waits = std::thread::spawn(move || answered(&two, "q1", None));
    assert!(permit(&data, "s", "q1", &Answer::AllowSession).is_err(), "an old mod did not offer that");
    permit(&data, "s", "q1", &Answer::Deny).unwrap();
    assert_eq!(waits.join().unwrap(), "deny");
    assert!(permit(&data, "s", "q2", &Answer::Allow).is_err() && !file.exists(), "a late answer stays for nobody");
    let two = file.clone();
    let asked = json!({ "name": "Write", "suggestions": [{ "type": "setMode", "mode": "acceptEdits" }] });
    let waits = std::thread::spawn(move || answered(&two, "q3", Some(&asked)));
    permit(&data, "s", "q3", &Answer::AllowSession).unwrap();
    assert!(waits.join().unwrap().contains(r#""destination":"session""#));

    // Only an old mod in the background is stopped as a whole.
    note_job("s", Some(7));
    assert_eq!(job_turn(&data, "s"), None);
    std::fs::write(signal(&data, "s", "alive"), "joins").unwrap();
    assert_eq!(job_turn(&data, "s").as_deref(), Some("job-7"));
    note_job("s", None);
    assert_eq!(job_turn(&data, "s"), None);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn it_goes_on_in_the_last_mode_and_never_without_any_check() {
    let mode = |modes: &[Mode]| super::mode(modes, false).to_string();
    assert_eq!(mode(&[]), "default");
    assert_eq!(mode(&read(&[prompt("auto", None), prompt("acceptEdits", None)])), "acceptEdits");
    // Chosen after the last prompt. What a person writes about modes is not one.
    let chosen = json!({ "type": "permission-mode", "permissionMode": "plan" });
    let said = json!({ "type": "assistant", "message": { "content": r#"{"permissionMode":"auto"}"# } });
    let mut helper = prompt("auto", None);
    helper["isSidechain"] = json!(true);
    assert_eq!(mode(&read(&[prompt("auto", None), chosen, said, helper])), "plan");
    for other in ["bypassPermissions", "somethingNew"] {
        assert_eq!(mode(&read(&[prompt("auto", None), prompt(other, None)])), "default");
    }
    assert_eq!(super::mode(&read(&[prompt(BYPASS, None)]), true), BYPASS, "only after a yes of the person");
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
fn a_stop_that_nobody_takes_is_gone() {
    let data = std::env::temp_dir().join(format!("agentmind-claude-stop-{}", std::process::id()));
    std::fs::create_dir_all(data.join("claude")).unwrap();
    let file = signal(&data, "s", "stop");
    assert!(stop(&data, "s", "t").is_err() && !file.exists(), "there is no add-on");
    std::fs::write(signal(&data, "s", "alive"), "").unwrap();
    assert!(stop(&data, "s", "t").is_err() && !file.exists());
    let taken = file.clone();
    let child = std::thread::spawn(move || while std::fs::remove_file(&taken).is_err() {});
    stop(&data, "s", "t").unwrap();
    child.join().unwrap();
    std::fs::remove_dir_all(&data).unwrap();
}

#[test]
fn a_background_session_is_not_woken_with_more_rights() {
    let home = std::env::temp_dir().join(format!("agentmind-jobs-{}", std::process::id()));
    std::fs::create_dir_all(home.join("jobs/short")).unwrap();
    let (transcript, row) = (home.join("projects/w/id.jsonl"), json!({ "id": "short" }));
    let wakes = |flags: Value, rows: &[Value]| {
        std::fs::write(home.join("jobs/short/state.json"), json!({ "respawnFlags": flags }).to_string()).unwrap();
        let modes = read(rows);
        keeps(&job(&transcript, &row).and_then(|job| super::flags(&job)).unwrap(), &modes, mode(&modes, false))
    };
    let (bg, saved) = (Some("bg"), |mode: &str| json!(["--permission-mode", mode]));
    assert!(wakes(saved("acceptEdits"), &[prompt("acceptEdits", bg)]));
    assert!(wakes(saved("default"), &[prompt("auto", bg)]), "it gets fewer");
    assert!(
        !wakes(saved("auto"), &[prompt("default", bg)])
            && !wakes(saved("bypassPermissions"), &[prompt("bypassPermissions", bg)])
    );
    assert!(!wakes(json!(["--dangerously-skip-permissions"]), &[prompt("default", bg)]));
    // Without a saved mode it gets that of new sessions, which is what it had only if it began this way.
    assert!(wakes(json!([]), &[prompt("auto", bg), prompt("auto", bg)]));
    assert!(!wakes(json!([]), &[prompt("default", None), prompt("default", bg)]));
    assert!(!wakes(json!([]), &[prompt("auto", bg), prompt("default", bg)]) && !wakes(json!([]), &[]));
    for text in ["{", "{}"] {
        std::fs::write(home.join("jobs/short/state.json"), text).unwrap();
        assert!(job(&transcript, &row).and_then(|job| flags(&job)).is_none(), "what cannot be read says nothing");
    }
    std::fs::remove_file(home.join("jobs/short/state.json")).unwrap();
    assert!(job(&transcript, &row).and_then(|job| flags(&job)).is_none());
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
