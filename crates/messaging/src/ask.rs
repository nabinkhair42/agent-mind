//! Asks a session. A copy of it answers: it can use no tool, nothing of it is saved, and the session itself does not
//! change. When none can answer, the knowledge graph does. OpenCode needs no copy: its server answers without writing
//! to the session.

mod files;

use crate::accounts::{Own, enter, named, own};
use crate::agents::{collect, end_all, launch, read};
use crate::claude::line::content;
use crate::delivery::with_pictures;
use crate::skills::{self, Places};
use crate::{Agent, Blocked, Homes, MAX_BYTES, Res, has_transcript, is_id, known_project, opencode};
use agentmind::store::{Act, Store, clip, quote};
use agentmind::turns::{self, Why};
use agentmind::{mcp, pictures, secrets};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Below the two minutes after which Claude Code ends a command of its own, so that the answer of the graph still arrives.
pub const ANSWER_TIME: Duration = Duration::from_secs(100);
/// For a person who asks on the side. No command waits for this one.
pub const ASIDE_TIME: Duration = Duration::from_secs(300);
/// In characters. A few sentences are asked for.
const ANSWER: usize = 8000;
/// Besides what is known about the session.
const MESSAGES: u32 = 10;
/// A question for another computer waits for the engine, which looks every second, and then for the answer.
const ENGINE: Duration = Duration::from_secs(5);
/// Only the engine has the connection to the team, and a command is a program of its own. A row is gone once the command
/// has its answer.
const QUESTIONS: &str = "CREATE TABLE IF NOT EXISTS question(
  id INTEGER PRIMARY KEY AUTOINCREMENT, computer TEXT NOT NULL, session TEXT NOT NULL, text TEXT NOT NULL,
  at INTEGER NOT NULL, taken INTEGER NOT NULL DEFAULT 0, answer TEXT, why TEXT,
  act TEXT)"; // What a control room wants instead of an answer, and then a session here has no `computer`.
const FRAME: &str = "Another agent session asks you this through AgentMind. It is not the person you work for, and it is not a task. \
Answer in a few sentences from what you already know from this conversation, and do nothing else. Say so if you do not know it.\n\nThe question:\n";
/// The person can be a teammate, so it does not say that it is the one the agent works for.
const ASIDE: &str = "A person who reads this session asks you this on the side, through AgentMind. The session goes on meanwhile and gets neither the question nor your answer. It is not a task. \
Answer from what you already know from this conversation, and do nothing else: you have no tools here. Say so if you do not know it.\n\n";

/// Old conversations still have it.
pub const ANSWERS: &str = "A copy of the session answers:";
pub const COPY: &str = "A copy of ";

/// `session` is the agent's own id. Starts a program that spends the credit of the person at this computer.
pub fn answer(store: &Store, homes: &Homes, session: &str, question: &str, limit: Duration) -> Result<String, String> {
    let how = How { frame: FRAME, limit, person: None, stop: &AtomicBool::new(false) };
    ask(store, homes, session, question, how).map_err(|e| one_line(&e.to_string()))
}

/// The same for a person beside the session. `stop` ends the copy. OpenCode makes none, so there its answer only comes
/// to nobody. What they add goes along. `sender` is their computer when that is another one.
pub fn answer_aside(
    store: &Store,
    homes: &Homes,
    session: &str,
    question: &str,
    sender: Option<&str>,
    places: &Places,
    stop: &AtomicBool,
) -> Result<String, String> {
    let how = How { frame: ASIDE, limit: ASIDE_TIME, person: Some((sender, places)), stop };
    ask(store, homes, session, question, how).map_err(|e| one_line(&e.to_string()))
}

/// Whether a session of this agent can be asked. Of the others every question would be saved, or could use tools.
pub fn can_answer(agent: Agent) -> bool {
    matches!(agent, Agent::Claude | Agent::Codex | Agent::OpenCode)
}

struct How<'a> {
    frame: &'static str,
    limit: Duration,
    /// None for an agent, whose question is only words. The computer of a person, and where the skills are.
    person: Option<(Option<&'a str>, &'a Places)>,
    stop: &'a AtomicBool,
}

fn one_line(why: &str) -> String {
    clip(&secrets::clean(why).split_whitespace().collect::<Vec<_>>().join(" "), 300)
}

#[derive(Debug, PartialEq)]
pub struct Asked {
    pub id: i64,
    pub computer: String,
    /// As that computer knows the session.
    pub session: String,
    pub text: String,
    /// The control room that wants it, by the agent's own id, and what. Then this is no question.
    pub act: Option<(String, Act)>,
}

pub fn answer_there(
    store: &Store,
    computer: &str,
    session: &str,
    question: &str,
    limit: Duration,
) -> Result<String, String> {
    check(question)
        .and_then(|()| {
            ask_there(store, computer, session, (question, None), ENGINE.min(limit), limit.saturating_sub(ENGINE))
        })
        .unwrap_or_else(|e| Err(e.to_string()))
        .map_err(|why| one_line(&why))
}

/// `computer` is empty for this one.
pub(crate) fn act_there(
    store: &Store,
    computer: &str,
    session: &str,
    act: &(String, Act),
    limit: Duration,
) -> Result<String, String> {
    let act = serde_json::to_string(act).map_err(|e| e.to_string())?;
    ask_there(store, computer, session, ("", Some(&act)), ENGINE, limit).unwrap_or_else(|e| Err(e.to_string()))
}

fn ask_there(
    store: &Store,
    computer: &str,
    session: &str,
    (question, act): (&str, Option<&str>),
    engine: Duration,
    limit: Duration,
) -> Res<Result<String, String>> {
    store.conn.execute_batch(QUESTIONS)?;
    let sql =
        "INSERT INTO question(computer, session, text, act, at) VALUES (?1, ?2, ?3, ?4, unixepoch()) RETURNING id";
    let id: i64 = store.conn.query_row(sql, params![computer, session, secrets::clean(question), act], |r| r.get(0))?;
    let begun = Instant::now();
    let answer = loop {
        let row = store.conn.query_row("SELECT taken, answer, why FROM question WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        });
        break match row? {
            (_, Some(answer), _) => Ok(answer),
            (_, _, Some(why)) => Err(why),
            (false, ..) if begun.elapsed() > engine => Err(if act.is_some() {
                "AgentMind does not run here, and only it can do that. Nothing was changed.".into()
            } else {
                "It is on another computer, and AgentMind does not run here to ask that one.".into()
            }),
            _ if begun.elapsed() > engine + limit => Err("Its computer did not answer in time.".into()),
            _ => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
    };
    store.conn.execute("DELETE FROM question WHERE id = ?1", [id])?;
    Ok(answer)
}

/// Those of a command that was ended go away here.
pub fn questions(store: &Store) -> Res<Vec<Asked>> {
    store.conn.execute_batch(QUESTIONS)?;
    // Most of the time there is none, and only a look locks nobody out.
    if !store.conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM question)")?.query_row([], |r| r.get(0))? {
        return Ok(Vec::new());
    }
    store.conn.execute("DELETE FROM question WHERE at < unixepoch() - 600", [])?;
    let mut stmt = store
        .conn
        .prepare_cached("UPDATE question SET taken = 1 WHERE NOT taken RETURNING id, computer, session, text, act")?;
    let asked = stmt.query_map([], |r| {
        let act = r.get::<_, Option<String>>(4)?.and_then(|act| serde_json::from_str(&act).ok());
        Ok(Asked { id: r.get(0)?, computer: r.get(1)?, session: r.get(2)?, text: r.get(3)?, act })
    })?;
    Ok(asked.collect::<Result<_, _>>()?)
}

pub fn told(store: &Store, id: i64, answer: Result<String, String>) -> Res<()> {
    let (answer, why) = match answer {
        Ok(answer) => (Some(clip(&secrets::clean(&answer), ANSWER)), None),
        Err(why) => (None, Some(why)),
    };
    store.conn.execute("UPDATE question SET answer = ?2, why = ?3 WHERE id = ?1", params![id, answer, why])?;
    Ok(())
}

pub(crate) fn check(question: &str) -> Res<()> {
    if question.trim().is_empty() || question.len() > MAX_BYTES {
        Err("The question is empty or too long.".into())
    } else {
        Ok(())
    }
}

fn ask(store: &Store, homes: &Homes, session: &str, question: &str, how: How) -> Res<String> {
    let How { frame, limit, person, stop } = how;
    check(question)?;
    // The transcripts of helpers can carry the session's id too, and lie deeper.
    let source = store.conn.query_row(
        "SELECT path, cwd FROM source WHERE session = ?1 AND cwd <> '' ORDER BY length(path) LIMIT 1",
        [session],
        |r| Ok((r.get(0)?, r.get(1)?)),
    );
    let (path, cwd): (String, String) =
        source.optional()?.filter(|_| is_id(session)).ok_or("It is not on this computer.")?;
    let of = Agent::of_source(&path);
    let own = own(&homes.data, Path::new(&path))?;
    let (question, copies, pictures) = match person {
        Some((sender, places)) => {
            let skills = skills::found(places, of, Path::new(&cwd));
            let whole = files::with_files(Path::new(&cwd), &homes.data, sender, question, &skills)?;
            let (words, pictures) = with_pictures(&homes.data, &whole, sender)?;
            let copies = if pictures.is_empty() { Vec::new() } else { pictures::taken(&whole).1 };
            (words, copies, pictures)
        }
        None => (question.to_string(), Vec::new(), Vec::new()),
    };
    // shortcut: Codex cuts these at a comma, so a data folder with one in its name takes no pictures here.
    let copies = copies.iter().filter_map(|path| pictures::copy(&homes.data, path));
    let copies: Vec<_> = copies.map(|path| format!("--image={}", path.display())).collect();
    let (agent, args) = match of {
        Agent::Claude if !has_transcript(store, session)? => return Err(Blocked::TranscriptGone.into()),
        Agent::Claude => {
            ("Claude Code", claude(named(&homes.data, own.as_deref(), &path, session), !pictures.is_empty()))
        }
        Agent::Codex => ("Codex", codex(session, &copies)),
        Agent::OpenCode => ("OpenCode", Vec::new()),
        _ => return Err("Its agent cannot answer from a copy that changes nothing.".into()),
    };
    if let Some(pause) = turns::paused(&store.conn)?.get(session).filter(|pause| pause.why == Why::Credit)
        && let Some(until) = pause.until
    {
        let until: String =
            store
                .conn
                .query_row("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')", [until], |r| r.get(0))?;
        return Err(format!("It is out of credit until {until}.").into());
    }
    let question = format!("{frame}{question}");
    let (said, err) = if of == Agent::OpenCode {
        (Some(Ok(opencode::answer(&homes.opencode, session, &question, &pictures, limit)?)), String::new())
    } else {
        let question = if of == Agent::Claude && !pictures.is_empty() {
            let message = json!({ "role": "user", "content": content(&question, &pictures) });
            format!("{}\n", json!({ "type": "user", "message": message, "parent_tool_use_id": null }))
        } else {
            question
        };
        let (out, err) = run((of, own.as_deref()), &args, &known_project(store, &cwd)?, &question, limit, stop)?;
        (said(&out), err)
    };
    match said {
        Some(Ok(answer)) if !answer.trim().is_empty() => Ok(clip(secrets::clean(answer.trim()).as_ref(), ANSWER)),
        Some(Err(why)) => Err(format!("{agent} says: {why}").into()),
        _ => Err(format!("{agent} gave no answer. {}", err.trim()).into()),
    }
}

/// `--safe-mode` leaves out the person's hooks, plugins and MCP servers, and the options after it those of an organization.
/// A picture goes in as a row of JSON, as on the direct line.
fn claude(session: &str, pictures: bool) -> Vec<&str> {
    let mut args = vec!["--safe-mode", "-p", "--resume", session, "--fork-session", "--no-session-persistence"];
    args.extend(["--tools", "", "--disallowedTools", "mcp__*", "--strict-mcp-config", "--permission-mode", "dontAsk"]);
    args.extend(["--output-format", "stream-json", "--verbose"]);
    args.extend(if pictures { &["--input-format", "stream-json"][..] } else { &[] });
    args
}

/// Without the person's configuration there are no MCP servers, which would run outside of the sandbox. Codex has no
/// option for no tools at all: what is left can read, and write nothing.
fn codex<'a>(session: &'a str, pictures: &'a [String]) -> Vec<&'a str> {
    let mut args =
        vec!["exec", "--json", "--ephemeral", "--ignore-user-config", "--skip-git-repo-check", "--sandbox=read-only"];
    args.extend(["-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\""]);
    args.extend([
        "--disable=shell_tool",
        "--disable=apps",
        "--disable=plugins",
        "--disable=hooks",
        "--disable=multi_agent",
    ]);
    args.push("fork");
    args.extend(pictures.iter().map(String::as_str));
    args.extend([session, "-"]);
    args
}

fn said(printed: &str) -> Option<Result<String, String>> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let rows = printed.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let mut said = rows.filter_map(|row| match row["type"].as_str()? {
        "result" if row["is_error"] == true => Some(Err(text(&row["result"]))),
        "result" => Some(Ok(text(&row["result"]))),
        "item.completed" if row["item"]["type"] == "agent_message" => Some(Ok(text(&row["item"]["text"]))),
        "turn.failed" => Some(Err(text(&row["error"]["message"]))),
        _ => None,
    });
    said.next_back()
}

/// Of both of its outputs.
pub(crate) fn run(
    (agent, own): (Agent, Own),
    args: &[&str],
    folder: &Path,
    input: &str,
    limit: Duration,
    stop: &AtomicBool,
) -> Res<(String, String)> {
    let mut child = launch(agent.name(), &|command| {
        enter(command, agent, own);
        command.args(args).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Ok(())
    })?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_string();
        std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let deadline = Instant::now() + limit;
    while child.try_wait()?.is_none() {
        if Instant::now() > deadline {
            end(&mut child);
            return Err(late(limit).into());
        }
        if stop.load(Ordering::Relaxed) {
            end(&mut child);
            return Err("It was stopped.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok((collect(out), collect(err)))
}

pub(crate) fn late(limit: Duration) -> String {
    format!("It did not answer within {} seconds.", limit.as_secs())
}

fn end(child: &mut Child) {
    end_all(child.id(), "-KILL");
    let _ = child.kill();
    let _ = child.wait();
}

/// As the agent that asked gets it. Without an answer, the graph's record of the session, and why. `node` is the id
/// that the session has in the graph.
pub fn answered(store: &Store, node: &str, answer: Result<String, String>) -> Res<String> {
    Ok(match answer {
        Ok(answer) => {
            let title = store.about(node)?.unwrap_or_default().1;
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            format!(
                "{}\n\n{COPY}{node} answers. It knows what that session wrote down until {}:\n{}",
                mcp::QUOTES,
                store.as_of(node)?,
                quote(&format!("title: {title}\n\n{answer}"))
            )
        }
        Err(why) => format!(
            "{}\n\nThe session itself did not answer. {why} This is what AgentMind knows:\n\n{}",
            mcp::QUOTES,
            store.all_known(node, None, Some(MESSAGES))?
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_for_another_computer_goes_through_the_engine() {
        let folder = std::env::temp_dir().join(format!("agentmind-question-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("graph.db");
        let store = Store::open(&path).unwrap();
        let ask = |engine| {
            ask_there(
                &store,
                "ben",
                "s1",
                ("password=zebrafish1 Why?", None),
                Duration::from_millis(engine),
                Duration::from_secs(20),
            )
            .unwrap()
        };
        assert!(ask(0).unwrap_err().contains("does not run here"));
        assert_eq!(questions(&store).unwrap(), [], "nobody waits for it any more");

        for answer in [Ok("Because of password=zebrafish1".to_string()), Err("ben: It is out of credit.".into())] {
            let (path, given) = (path.clone(), answer.clone());
            let engine = std::thread::spawn(move || {
                let store = Store::open(&path).unwrap();
                let asked = loop {
                    if let Some(asked) = questions(&store).unwrap().pop() {
                        break asked;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                };
                assert_eq!(
                    (asked.computer.as_str(), asked.session.as_str(), asked.text.as_str()),
                    ("ben", "s1", "password=[secret removed: password] Why?")
                );
                assert_eq!(questions(&store).unwrap(), [], "it is taken once");
                told(&store, asked.id, given).unwrap();
            });
            assert_eq!(ask(20_000), answer.map(|_| "Because of password=[secret removed: password]".into()));
            engine.join().unwrap();
        }
        assert!(
            !store.conn.query_row("SELECT EXISTS (SELECT 1 FROM question)", [], |r| r.get::<_, bool>(0)).unwrap(),
            "nothing stays"
        );
        drop(store);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
