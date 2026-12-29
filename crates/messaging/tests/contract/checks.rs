//! The checks. A word in a message says to every stand-in what to do.

use crate::lab::{Is, Lab, Not, right};
use agentmind::background::{State, Tasks};
use agentmind::live::{Answer, Did, Said};
use agentmind::models::Choice;
use agentmind::steps::Kind;
use agentmind::turns::Why;
use agentmind_messaging::{
    Agent, SILENCE, behind, end_behind, end_ours, facts, permit, send_now, session_models, session_modes, start_in,
};
use serde_json::json;
use std::fs::{self, File};
use std::sync::Mutex;
use std::sync::atomic::Ordering;

type Check = fn(&mut Lab) -> Is;

pub const CHECKS: [(&str, Check); 18] = [
    ("a task", a_task),
    ("a follow-up", a_follow_up),
    ("send now", send_it_now),
    ("a stop while it answers", |lab| a_stop(lab, "waits")),
    ("a stop while a command runs", |lab| a_stop(lab, "runs")),
    ("a yes", |lab| an_answer(lab, &Answer::Allow, &["allow", "accept", "yes"])),
    ("a no", a_no),
    ("a question", a_question),
    ("its own rules say no", its_own_rules),
    ("an error 400", an_error),
    ("a used-up limit", a_limit),
    ("silence", silence),
    ("its program is killed", killed),
    ("open elsewhere", elsewhere),
    ("another model", another_model),
    ("another mode", another_mode),
    ("AgentMind starts again", restart),
    ("a command in the background", a_command_behind),
];

fn plain() -> Choice {
    Choice::default()
}

fn a_task(lab: &mut Lab) -> Is {
    // So that all others have a session, also when no task can start.
    lab.session = "made-cline".into();
    let begun = start_in(&lab.store, &lab.homes, lab.agent, &lab.shop, None, "Begin", &plain());
    lab.knows(&begun.as_ref().map_or("made-cline".into(), String::clone));
    begun?;
    lab.until("the agent did not get the words", |lab, _| lab.got("Begin").then_some(()))?;
    lab.rests()
}

fn a_follow_up(lab: &mut Lab) -> Is {
    lab.sends("Hello", &plain())?;
    lab.rests()?;
    lab.until("it does not count as sent", |lab, _| (lab.last() == "sent").then_some(()))
}

fn send_it_now(lab: &mut Lab) -> Is {
    lab.sends("waits", &plain())?;
    lab.works()?;
    if !lab.live().is_some_and(|live| live.joins) {
        return Err(Not::Able(facts::waits_for_turn(lab.agent).unwrap_or_default().into()));
    }
    let id = lab.asks("Also this", &plain())?;
    send_now(&lab.store, &lab.session, id)?;
    lab.until("it waits for the turn", |lab, _| (lab.last() == "sent").then_some(()))?;
    right(lab.live().is_some_and(|live| live.busy == Some(true)), "the turn ended")
}

fn a_stop(lab: &mut Lab, word: &str) -> Is {
    lab.sends(word, &plain())?;
    if word == "runs" {
        let page = lab.hears();
        lab.hears_of("nobody sees the command", &page, |did| match did {
            Did::Uses { kind: Kind::Ran, about, .. } if about.contains("npm test") => Some(()),
            _ => None,
        })?;
    }
    lab.asks("Later", &plain())?;
    lab.stops()?;
    lab.until("nobody knows of the stop", |lab, _| (lab.why() == Some(Why::Stopped)).then_some(()))?;
    (0..5).for_each(|_| drop(lab.round()));
    right(!lab.got("Later"), "what waits went out after the stop")
}

fn an_answer(lab: &mut Lab, answer: &Answer, words: &[&str]) -> Is {
    lab.sends(if matches!(answer, Answer::Says(_)) { "form" } else { "ask" }, &plain())?;
    let asked = lab.question()?;
    right(lab.live().is_some_and(|live| live.needs_you.is_some()), "nobody sees that it waits for the person")?;
    permit(&lab.store, &lab.homes, &lab.session, &asked.id, answer)?;
    lab.rests()?;
    let decided = lab.rows("decided").pop().unwrap_or_default().to_string();
    right(words.iter().any(|word| decided.contains(&format!("\"{word}\""))), &format!("it got {decided}"))
}

/// What waits goes on after it: the person did not stop anything.
fn a_no(lab: &mut Lab) -> Is {
    an_answer(lab, &Answer::Deny, &["deny", "cancel", "decline", "no"])?;
    right(lab.why().is_none(), &format!("what waits stays there: {:?}, {}", lab.why(), lab.last()))?;
    lab.sends("After the no", &plain()).map(drop)
}

fn a_question(lab: &mut Lab) -> Is {
    // Cursor and Grok Build name a choice by its id.
    an_answer(lab, &Answer::Says(vec![Said { picks: vec![1], words: String::new() }]), &["safe", "s"])
}

fn its_own_rules(lab: &mut Lab) -> Is {
    lab.sends("Hello", &plain())?;
    lab.rests()?;
    let page = lab.hears();
    lab.sends("blocked", &plain())?;
    lab.hears_of("nobody sees that the command failed", &page, |did| match did {
        Did::Fails { .. } => Some(Ok(())),
        Did::Wants(_) => Some(Err(Not::Right("the person is asked".into()))),
        _ => None,
    })??;
    lab.rests()?;
    right(lab.why().is_none(), &format!("what waits stays there: {:?}, {}", lab.why(), lab.last()))
}

fn an_error(lab: &mut Lab) -> Is {
    lab.asks("fails", &plain())?;
    // Claude Code says it in the conversation itself.
    let why = lab.until("nobody says that it failed", |lab, _| lab.failed().or_else(|| lab.shows("API Error")))?;
    let reasons = ["made up", "made-up", "Made-up", "400", "invalid_argument"];
    right(reasons.iter().any(|word| why.contains(word)), &format!("no reason: {why}"))?;
    right(lab.why() == Some(Why::Error), "what waits goes on after the error")
}

fn a_limit(lab: &mut Lab) -> Is {
    lab.asks("limit", &plain())?;
    lab.asks("Later", &plain())?;
    lab.until("nobody says that the limit is used up", |lab, _| (lab.why() == Some(Why::Credit)).then_some(()))?;
    (0..5).for_each(|_| drop(lab.round()));
    right(!lab.got("Later"), "what waits went out without credit")
}

fn silence(lab: &mut Lab) -> Is {
    lab.sends("Hello", &plain())?;
    lab.rests()?;
    let page = lab.hears();
    let usual = SILENCE.swap(1, Ordering::Relaxed);
    let told = lab.asks("hush", &plain()).and_then(|_| {
        lab.until("nobody says that it is silent", |lab, _| {
            lab.waits_long();
            let word = page.try_iter().any(|did| matches!(did, Did::Word(_)));
            (word || lab.failed().is_some()).then_some(())
        })
    });
    SILENCE.store(usual, Ordering::Relaxed);
    told
}

/// It goes on by itself, or the person is told and what waits stays there.
fn killed(lab: &mut Lab) -> Is {
    lab.asks("crash", &plain())?;
    // VS Code has to be open for anything to go, so there nothing else has to hold it.
    if lab.program != "code" {
        lab.asks("Later", &plain())?;
    }
    lab.until("the agent did not get it", |lab, _| lab.got("crash").then_some(()))?;
    // Its stand-in would only end again.
    lab.until("nobody says so", |lab, live| {
        lab.waits_long();
        (lab.goes_on() || lab.failed().is_some() && live.is_none_or(|live| live.busy != Some(true))).then_some(())
    })?;
    (0..5).for_each(|_| drop(lab.round()));
    let waits = lab.why() == Some(Why::Error) && !lab.got("Later") && lab.failed().is_some();
    right(
        lab.goes_on() || waits || lab.program == "code",
        &format!("what waits went out: {:?}, {:?}", lab.why(), lab.failed()),
    )
}

fn elsewhere(lab: &mut Lab) -> Is {
    let (path, me) = (lab.transcript(), std::process::id());
    let near = |up: usize, name: &str| path.ancestors().nth(up).unwrap().join(name);
    let mut held = None;
    let mut left = Vec::new();
    let mut leaves = |file: std::path::PathBuf, text: String| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        left.push(file);
    };
    let id = lab.session.clone();
    match lab.program {
        "claude" => {
            let row = json!([{ "pid": me, "sessionId": id, "cwd": lab.shop, "kind": "interactive", "status": "idle" }]);
            leaves(lab.root.join("rows"), row.to_string());
        }
        "codex" => {
            let lock = lab.homes.codex.join("thread-writer-locks").join(format!("{id}.lock"));
            let file = File::create(lock).unwrap();
            file.lock().unwrap();
            held = Some(file);
        }
        "copilot" => leaves(near(1, &format!("inuse.{me}.lock")), String::new()),
        "kiro-cli" => leaves(near(4, &format!("session-leases/{id}.lease")), json!({ "pid": me }).to_string()),
        "grok" => {
            leaves(near(4, "active_sessions.json"), json!([{ "session_id": id, "pid": me }]).to_string());
        }
        "agy" => leaves(lab.root.join("listed"), format!("ID STATUS TITLE\n{id} active Begin\n")),
        "cursor-agent" => return Err(Not::Able(facts::keeps(lab.agent, true).unwrap_or_default().into())),
        // Whoever has it open speaks to the same server.
        _ => {}
    }
    let sent = lab.asks("Elsewhere", &plain()).and_then(|_| {
        lab.until("it neither arrives nor says why", |lab, live| {
            let there = fs::read_to_string(lab.root.join("queue")).is_ok_and(|queue| queue.contains("Elsewhere"));
            let why = lab.failed().or_else(|| live?.blocked.map(|why| why.to_string()));
            if there || lab.got("Elsewhere") { Some(Ok(())) } else { why.map(|why| Err(Not::Able(why))) }
        })?
    });
    drop(held);
    for file in left {
        fs::remove_file(file).unwrap();
    }
    if lab.agent == Agent::Claude {
        fs::write(lab.root.join("rows"), "[]").unwrap();
    }
    if lab.agent == Agent::Antigravity {
        fs::write(lab.root.join("listed"), format!("ID STATUS TITLE\n{id} idle Begin\n")).unwrap();
    }
    sent
}

fn another_model(lab: &mut Lab) -> Is {
    let models = session_models(&lab.store, &lab.homes, &lab.session)?;
    let model = models.into_iter().find(|model| model.id.contains("big"));
    let id = model.ok_or(Not::Right("it does not offer its models".into()))?.id;
    let got = lab.sends("With another model", &Choice::new(Some(&id), None))?;
    right(
        got["model"].as_str().is_some_and(|model| model.contains("big")),
        &format!("it answers with {}", got["model"]),
    )
}

fn another_mode(lab: &mut Lab) -> Is {
    let before = lab.sends("Hello", &plain()).map(|got| got["mode"].clone());
    let modes = session_modes(&lab.store, &lab.homes, &lab.session)?;
    let now = modes.now.map(|mode| mode.id);
    let other = modes.all.into_iter().find(|mode| Some(&mode.id) != now.as_ref() && !mode.is_unchecked());
    let id = other.ok_or(Not::Able(modes.note))?.id;
    let before = before?;
    lab.rests()?;
    let got = lab.sends("With another mode", &Choice { mode: Some(id.clone()), ..plain() })?;
    right(got["mode"] != before, &format!("it stays in {before} and not {id}"))
}

/// The turn that ran goes on, or the person is told.
fn restart(lab: &mut Lab) -> Is {
    lab.sends("waits", &plain())?;
    lab.works()?;
    end_ours();
    lab.until("nobody knows of the turn", |lab, live| {
        let on = live.is_some_and(|live| live.busy == Some(true)) || lab.got("Continue");
        (on || lab.failed().is_some()).then_some(())
    })
}

/// What the tab "Background" shows: it stands there with what it printed, and can be ended alone.
fn a_command_behind(lab: &mut Lab) -> Is {
    let known = Mutex::<Tasks>::default();
    let look = |lab: &Lab, open: &[String]| {
        // An own program of Copilot says when it began, and the made-up time of its row is earlier.
        let since = lab.live().map(|_| 0);
        behind(&lab.homes, &known, &lab.session, &lab.transcript(), since, open)
    };
    look(lab, &[])?;
    lab.sends("behind", &plain())?;
    lab.rests()?;
    let task =
        lab.until("nobody sees it", |lab, _| look(lab, &[]).ok()?.into_iter().find(|task| task.state == State::Runs))?;
    right(["Serve", "npm run dev"].contains(&&*task.name), &format!("it is called {}", task.name))?;
    // Copilot in a terminal does not say when it ends, so its card says nothing.
    if lab.program != "copilot" {
        let said = facts::facts(&lab.store, &lab.homes, lab.agent).facts;
        let card = said.into_iter().find(|fact| fact.live.session == lab.session).map(|fact| fact.behind);
        right(card.as_ref() == Some(&vec![task.name.clone()]), &format!("the card says {card:?}"))?;
    }
    if !task.stays.is_empty() {
        return Err(Not::Able(task.stays));
    }
    let open = [task.id.clone()];
    let printed = look(lab, &open)?.into_iter().find(|one| one.id == task.id).and_then(|task| task.output().text);
    right(printed.as_deref().is_some_and(|text| text.contains("It serves")), &format!("it printed {printed:?}"))?;
    end_behind(&lab.homes, &lab.session, &lab.transcript(), &task.id)?;
    let runs = |lab: &Lab| Ok::<_, Not>(look(lab, &[])?.iter().any(|one| one.state == State::Runs));
    right(!runs(lab)?, "it still runs")
}
