//! A device that gets only some projects (ADR 0055). Ben shares x and y with Ana, and z is private: its made-up word
//! stands in every field, and must never show in what Ana gets or hears. Cy gets everything, as today.

use super::*;
use crate::questions::{Answered, Deed, How};
use agentmind::live::Answer;
use agentmind::store::{Act, Marked, SessionMark, Wish};
use agentmind::suggested::Told;
use agentmind::team::Shared;

const WORD: &str = "quibbleflux";
const NOT_HERE: &str = "nothere1";

/// Answers whatever it is asked, with the name of what was asked, so that only the gate can keep the word away.
#[derive(Clone, Default)]
struct Leaky(Arc<Mutex<Vec<String>>>);

impl Leaky {
    fn saw(&self, what: &str) -> String {
        self.0.lock().unwrap().push(what.into());
        format!("here is {what}")
    }

    fn reached(&self, what: &str) -> bool {
        self.0.lock().unwrap().iter().any(|seen| seen.contains(what))
    }
}

impl Handler for Leaky {
    fn follow_up(&self, session: &str, _: &str, _: &Choice, _: &Peer) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn new_task(&self, _: (&str, Option<&str>), folder: &str, _: &str, _: &Choice, _: &Peer) -> Result<String, String> {
        Ok(self.saw(folder))
    }
    fn go_on(&self, session: &str, _: (&str, Option<&str>), _: &str, _: &Choice, _: &Peer) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn act(&self, deed: &Deed, _: &Peer) -> Result<(), String> {
        Err(self.saw(&format!("{deed:?}")))
    }
    fn begin(&self, session: &str, _: &str, _: &How, _: &Peer) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn commands(&self, _: Option<&str>, at: &str) -> Result<Vec<(String, String)>, String> {
        Ok(vec![(self.saw(at), String::new())])
    }
    fn skill_files(&self, _: Option<&str>, at: &str) -> Result<Vec<String>, String> {
        Ok(vec![self.saw(at)])
    }
    fn happened(&self, session: &str) -> Result<Vec<Value>, String> {
        Ok(vec![self.saw(session).into()])
    }
    fn lead(&self, session: &str, _: &str, _: &Act, _: &Peer) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn suggestions(&self, session: &str, _: &[String]) -> Result<Told, String> {
        let links = vec![("a".into(), format!("session:{session}")), ("b".into(), format!("session:{WORD}1"))];
        Ok(Told { tasks: Vec::new(), links: links.into_iter().inspect(|_| drop(self.saw(session))).collect() })
    }
    fn wish(&self, wish: &Wish, _: &Peer) -> Result<i64, String> {
        Err(self.saw(&wish.session))
    }
    fn mark(&self, mark: SessionMark, _: &Peer) -> Result<i64, String> {
        Err(self.saw(&mark.session))
    }
    fn stop(&self, session: &str, _: &str) -> Result<(), String> {
        Err(self.saw(session))
    }
    fn permit(&self, session: &str, _: &str, _: &Answer) -> Result<(), String> {
        Err(self.saw(session))
    }
    fn branches(&self, session: &str) -> Result<(String, String), String> {
        Ok((self.saw(session), String::new()))
    }
    fn answer(&self, session: &str, _: &str, _: bool, _: &Peer) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn work(&self, id: &str, _: &str) -> Result<Vec<Work>, String> {
        Err(self.saw(id))
    }
    fn session_files(&self, session: &str) -> Result<Vec<String>, String> {
        Ok(vec![self.saw(session)])
    }
    fn find_file(&self, session: &str, _: &str, _: &str) -> Result<Option<String>, String> {
        Ok(Some(self.saw(session)))
    }
    fn files(&self, folder: &str) -> Result<Vec<String>, String> {
        Ok(vec![self.saw(folder)])
    }
    fn trash_file(&self, session: &str, _: &str) -> Result<String, String> {
        Ok(self.saw(session))
    }
    fn live(&self) -> Live {
        let z = format!("{WORD}1");
        let running = |id: &str| LiveSession { session: id.into(), agent: "claude".into(), ..LiveSession::default() };
        let wants = |id: i64, session: &str, leads: Option<String>| Wants {
            id,
            session: session.into(),
            leads,
            ..Wants::default()
        };
        Live {
            sessions: vec![running("xs1"), running(&z)],
            folders: vec!["/work/x".into(), format!("/work/{WORD}")],
            projects: vec!["host/x".into(), format!("host/{WORD}")],
            refuses: vec![z.clone()],
            again: vec![z.clone()],
            unknown: vec![z.clone()],
            starts_alone: vec![z.clone()],
            copies: vec![z.clone()],
            stuck: [(format!("{WORD} is gone."), vec![z.clone()])].into(),
            worktrees: [(z.clone(), Some(format!("{WORD}-branch")))].into(),
            began: [("xs1".into(), Began { by: z.clone(), on: None })].into(),
            whose: [(z.clone(), Some(format!("{WORD}@mail")))].into(),
            coming: Some([(z.clone(), Some(WORD.into()))].into()),
            choices: Some(Choices { at: 1, all: vec![(z.clone(), Pick::Mode(known(Agent::Claude, "plan").unwrap()))] }),
            leads: Some(vec![
                Lead { session: z.clone(), ..Lead::default() },
                Lead { session: "xs1".into(), project: Some(format!("project:host/{WORD}")), ..Lead::default() },
            ]),
            marks: Some((1, vec![SessionMark { session: z.clone(), marked: Marked::Name(Some(WORD.into())), at: 1 }])),
            approvals: vec![wants(1, "xs1", None), wants(2, &z, None), wants(3, "xs1", Some(format!("{WORD} title")))],
            version: "0.9.2".into(),
            ..Live::default()
        }
    }
}

/// Every kind of question, about `session` and what belongs to it.
fn asks(session: &str, folder: &str) -> Vec<Ask> {
    let (s, node, message) = (session.to_string(), format!("session:{session}"), format!("message:{session}:1"));
    let choice = Choice::default;
    let request = || "r1".to_string();
    let deeds = [
        Deed::Delete { sessions: vec![s.clone()] },
        Deed::Lead { session: s.clone(), role: None },
        Deed::AsksFirst { session: s.clone() },
        Deed::GoOn { session: s.clone() },
        Deed::Come { session: s.clone(), account: None, text: "go".into(), choice: choice() },
    ];
    let mut all: Vec<Ask> = deeds.into_iter().map(|deed| Ask::Do { deed }).collect();
    all.extend([
        Ask::ChangedFiles { session: s.clone(), scope: Scope::Uncommitted },
        Ask::Diff { session: s.clone(), scope: Scope::Uncommitted, path: "a.rs".into() },
        Ask::FollowUp { request: request(), session: s.clone(), text: "go".into(), choice: choice() },
        Ask::NewTask {
            request: request(),
            agent: "claude".into(),
            folder: folder.into(),
            text: "go".into(),
            choice: choice(),
            account: None,
        },
        Ask::GoOn {
            request: request(),
            session: s.clone(),
            agent: "claude".into(),
            text: "go".into(),
            choice: choice(),
            account: None,
        },
        Ask::Begin {
            request: request(),
            session: s.clone(),
            text: "go".into(),
            how: How::Fork { agent: "claude".into(), at: None },
        },
        Ask::Moving { session: s.clone(), agent: "claude".into(), account: None },
        Ask::Commands { agent: None, at: s.clone() },
        Ask::Commands { agent: Some("claude".into()), at: folder.into() },
        Ask::SkillFiles { agent: None, at: s.clone() },
        Ask::SkillFiles { agent: Some("claude".into()), at: folder.into() },
        Ask::Skill { agent: None, at: s.clone(), name: "a".into() },
        Ask::Happened { session: s.clone() },
        Ask::SessionModels { session: s.clone() },
        Ask::SessionModes { session: s.clone() },
        Ask::Files { folder: folder.into() },
        Ask::Follow { id: node.clone() },
        Ask::Steps { message: message.clone() },
        Ask::Work { id: node.clone(), from: message.clone() },
        Ask::Output { id: node.clone(), step: "1".into() },
        Ask::Context { session: s.clone() },
        Ask::Background { session: s.clone(), open: Vec::new() },
        Ask::EndBackground { session: s.clone(), task: "1".into() },
        Ask::Branches { session: s.clone() },
        Ask::Around { session: s.clone() },
        Ask::Pictures { message: message.clone() },
        Ask::StepPictures { id: node.clone(), step: "1".into() },
        Ask::SessionFiles { session: s.clone() },
        Ask::Ignored { session: s.clone(), open: Vec::new() },
        Ask::FindFile { session: s.clone(), from: String::new(), path: "a.rs".into() },
        Ask::OpenFile { session: s.clone(), path: "a.rs".into(), known: None },
        Ask::MakeFile { session: s.clone(), path: "b.rs".into(), folder: false },
        Ask::MoveFile { session: s.clone(), from: "a.rs".into(), to: "b.rs".into() },
        Ask::CopyFile { session: s.clone(), from: "a.rs".into(), into: String::new() },
        Ask::TrashFile { session: s.clone(), path: "a.rs".into() },
        Ask::CountFiles { session: s.clone(), path: "src".into() },
        Ask::EditFile { session: s.clone(), path: "a.rs".into() },
        Ask::SaveFile { session: s.clone(), path: "a.rs".into(), text: "x".into(), stamp: (SystemTime::UNIX_EPOCH, 0) },
        Ask::Question { session: s.clone(), text: "what?".into(), aside: false },
        Ask::Choose { session: s.clone(), pick: Pick::Mode(known(Agent::Claude, "plan").unwrap()), on: true, ago: 0 },
        Ask::Lead { session: s.clone(), by: "lead".into(), act: Act::Stop },
        Ask::Wish { wish: Wish { id: "0".repeat(32), session: s.clone(), text: "made up".into(), ..Wish::default() } },
        Ask::Mark { mark: SessionMark { session: s.clone(), marked: Marked::Name(Some("n".into())), at: 1 } },
        Ask::Suggestions { session: s.clone(), open: Vec::new() },
        Ask::Suggested { session: s.clone(), id: "1".into(), start: true },
        Ask::Stop { session: s.clone(), turn: "1".into() },
        Ask::Permit { session: s.clone(), id: "1".into(), yes: true },
        Ask::Answer { session: s.clone(), id: "1".into(), answer: Answer::Deny },
        Ask::Come { session: s.clone(), on: true },
        Ask::LetGo { session: s.clone(), sure: false },
        Ask::Shell(crate::shells::Wanted {
            id: "t1".into(),
            session: s,
            mark: "m1".into(),
            grid: [24, 80, 0, 0],
            has: None,
        }),
    ]);
    all
}

fn said(answer: Res<Res<Value>>) -> String {
    match answer {
        Ok(Ok(value)) => value.to_string(),
        Ok(Err(e)) => format!("told: {e}"),
        Err(e) => format!("not reached: {e}"),
    }
}

async fn everything_of(team: &Team) -> String {
    let sql =
        "SELECT id || ' ' || label || ' ' || body FROM node UNION ALL SELECT src || ' ' || rel || ' ' || dst FROM edge";
    team.db(move |s| {
        Ok(s.conn.prepare(sql)?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
    })
    .await
    .unwrap()
    .join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_project_shows_nowhere_on_a_device_that_gets_others() {
    let net = Net::new();
    let leaky = Leaky::default();
    let ben = net.open("ben", leaky.clone()).await;
    tokio::spawn(ben.clone().run());
    let (ana, cy) = (net.open("ana", ()).await, net.open("cy", ()).await);
    ana.join(&invite(&ben)).await.unwrap();
    cy.join(&invite(&ben)).await.unwrap();
    ben.db(|s| {
        s.conn.execute_batch(&projects_sql())?;
        Ok(())
    })
    .await
    .unwrap();
    let shared = Shared::Projects(["project:host/x", "project:host/y"].map(String::from).into());
    let id = ana.id();
    ben.db(move |s| Ok(s.share_with(&id, &shared)?)).await.unwrap();

    // What is sent.
    ana.sync_with(&ben.id()).await.unwrap();
    cy.sync_with(&ben.id()).await.unwrap();
    let (got, all) = (everything_of(&ana).await, everything_of(&cy).await);
    assert!(got.contains("x title") && got.contains("y text") && got.contains("x commit"), "{got}");
    assert!(!got.contains(WORD), "{got}");
    assert!(all.contains(WORD), "a device that gets everything gets it as today");

    // What is asked: about z it hears what it hears about what does not exist, and the handler is never reached.
    let ben_id = ben.id();
    let live = said(ana.answer_to::<Value>(&ben_id, &Ask::Live { about: Vec::new() }).await);
    assert!(live.contains("xs1") && !live.contains(WORD), "{live}");
    let nothing_yet = async |team: &Team| {
        let live = said(team.answer_to::<Value>(&ben_id, &Ask::Live { about: Vec::new() }).await);
        serde_json::from_str::<Value>(&live).unwrap()[0]["nothing_yet"].as_bool()
    };
    assert_eq!(nothing_yet(&ana).await, Some(false), "a device with projects does not learn that there is a list");
    assert_eq!(nothing_yet(&cy).await, Some(false));
    let (id, one) = (ana.id(), Shared::Projects(["project:host/x".to_string()].into()));
    ben.db(move |s| Ok(s.share_with(&id, &one)?)).await.unwrap();
    assert_eq!(nothing_yet(&ana).await, Some(false));
    let id = ana.id();
    ben.db(move |s| Ok(s.share_with(&id, &Shared::nothing())?)).await.unwrap();
    assert_eq!(nothing_yet(&ana).await, Some(true));
    let (id, back) = (ana.id(), Shared::Projects(["project:host/x", "project:host/y"].map(String::from).into()));
    ben.db(move |s| Ok(s.share_with(&id, &back)?)).await.unwrap();
    for (private, nothing) in
        asks(&format!("{WORD}1"), &format!("/work/{WORD}")).into_iter().zip(asks(NOT_HERE, "/work/none"))
    {
        let kind = serde_json::to_value(&private).unwrap().as_object().map(|o| o.keys().cloned().collect::<String>());
        let private = said(ana.answer_to::<Value>(&ben_id, &private).await);
        let nothing = said(ana.answer_to::<Value>(&ben_id, &nothing).await);
        assert!(!private.contains(WORD), "{kind:?}: {private}");
        assert_eq!(private, nothing, "{kind:?}");
    }
    for click in [2, 3] {
        let private = Ask::Do { deed: Deed::Click { id: click, said: Answered::Yes } };
        let nothing = Ask::Do { deed: Deed::Click { id: 99, said: Answered::Yes } };
        let private = said(ana.answer_to::<Value>(&ben_id, &private).await);
        assert_eq!(private, said(ana.answer_to::<Value>(&ben_id, &nothing).await));
    }
    assert!(!leaky.reached(WORD), "{:?}", leaky.0.lock().unwrap());

    // In x and y it works as today, and what an answer links of z is left out.
    for ask in asks("xs1", "/work/x").into_iter().filter(|ask| !matches!(ask, Ask::Follow { .. } | Ask::Shell(_))) {
        let answer = said(ana.answer_to::<Value>(&ben_id, &ask).await);
        assert!(!answer.contains(WORD), "{answer}");
    }
    let click = Ask::Do { deed: Deed::Click { id: 1, said: Answered::Yes } };
    said(ana.answer_to::<Value>(&ben_id, &click).await);
    for seen in ["xs1", "/work/x", "Click { id: 1"] {
        assert!(leaky.reached(seen), "{seen}: {:?}", leaky.0.lock().unwrap());
    }
    let ys =
        Ask::FollowUp { request: "r2".into(), session: "ys1".into(), text: "go".into(), choice: Choice::default() };
    assert!(said(ana.answer_to::<Value>(&ben_id, &ys).await).contains("here is ys1"));

    // Cy gets everything, as today.
    let z = Ask::Happened { session: format!("{WORD}1") };
    assert!(said(cy.answer_to::<Value>(&ben_id, &z).await).contains(WORD));
}

/// A session, a message, a commit, a file and the folder in each project. z has the word everywhere.
fn projects_sql() -> String {
    let mut sql = String::new();
    for name in ["x", "y", WORD] {
        let session = if name == WORD { format!("{WORD}1") } else { format!("{name}s1") };
        let node = |id: String, kind: &str, label: String, body: String| {
            format!(
                "INSERT INTO node(id, kind, label, body, at) VALUES ('{id}', '{kind}', '{label}', '{body}', '2026-01-01');"
            )
        };
        let edge = |src: &str, rel: &str, dst: &str| {
            format!("INSERT INTO edge(src, rel, dst, at) VALUES ('{src}', '{rel}', '{dst}', '2026-01-01');")
        };
        let (s, p, m, c, f) = (
            format!("session:{session}"),
            format!("project:host/{name}"),
            format!("message:{session}:1"),
            format!("commit:{name}c"),
            format!("file:host/{name}:{name}.rs"),
        );
        sql += &node(p.clone(), "project", format!("host/{name}"), String::new());
        sql += &node(s.clone(), "session", format!("{name} title"), String::new());
        sql += &node(m.clone(), "message", "user".into(), format!("{name} text"));
        sql += &node(c.clone(), "commit", format!("{name} commit"), String::new());
        sql += &node(f.clone(), "file", format!("{name}.rs"), String::new());
        sql += &edge(&s, "in", &p);
        sql += &edge(&m, "said_in", &s);
        sql += &edge(&s, "committed", &c);
        sql += &edge(&s, "edited", &f);
        sql += &format!(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/t/{name}.jsonl', 0, '{session}', '/work/{name}', '{name} title', 0);"
        );
    }
    sql
}
