use super::*;
use agentmind::background::Task;
use agentmind::live::{Answer, AskedQuestion, Doing, Said};
use agentmind::steps::Output;
use agentmind::store::Wish;
use agentmind::suggested::{Stage, Suggestion, Told};

#[tokio::test(flavor = "multi_thread")]
async fn requests_reach_one_computer_once() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    let running = tokio::spawn(a.clone().run());
    let cat = net.open("cat", ()).await;
    cat.join(&invite(&a)).await.unwrap();
    let id = a.id();

    // Hang up while the follow-up is being queued, then retry with the same request id.
    let (conn, _) = cat.connect(&id, ASK).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    let ask =
        Ask::FollowUp { request: "r1".into(), session: "s".into(), text: "slow".into(), choice: Choice::default() };
    send(&mut tx, &ask).await.unwrap();
    eventually("the follow-up to arrive", async || app.0.lock().unwrap().len() == 1).await;
    conn.close(VarInt::from_u32(0), b"");
    for _ in 0..2 {
        assert_eq!(cat.follow_up(&id, "r1", "s", "slow", &Choice::default()).await, Delivery::Done);
    }
    assert_eq!(*app.0.lock().unwrap(), ["cat to s: slow"]);

    assert_eq!(
        cat.live(&id).await.unwrap(),
        Live {
            modes: false,
            limits: Vec::new(),
            choices: None,
            leads: None,
            wish_lists: None,
            suggests: false,
            shows: Some(false),
            system: Some(String::new()),
            coming: None,
            sessions: app
                .live()
                .sessions
                .into_iter()
                .map(|one| LiveSession { moves: false, joins: false, ..one })
                .collect(),
            ..app.live()
        },
        "a teammate chooses nothing, and hears nothing about the subscription"
    );
    for _ in 0..2 {
        let started = cat.new_task(&id, "r2", "claude", "/work/shop", "add tests", &Choice::default()).await;
        assert_eq!(started.unwrap(), "new");
    }
    assert_eq!(app.0.lock().unwrap()[1..], ["cat started claude in /work/shop: add tests"]);
    let error = cat.new_task(&id, "r3", "claude", "/etc", "x", &Choice::default()).await.unwrap_err().to_string();
    assert!(error.contains("not available"), "{error}");
    assert_eq!(
        cat.follow_up(&id, "r4", "s", "fail", &Choice::default()).await,
        Delivery::Refused("ana: no such session".into())
    );
    let long = cat.follow_up(&id, "r5", "s", &"x".repeat(MAX_TEXT + 1), &Choice::default()).await;
    assert!(matches!(&long, Delivery::Refused(why) if why.contains("too long")), "{long:?}");
    assert!(matches!(cat.follow_up("someone", "r6", "s", "hi", &Choice::default()).await, Delivery::NotSent(_)));
    assert_eq!(app.0.lock().unwrap().len(), 2);

    assert_eq!(cat.files(&id, "/work/shop").await.unwrap(), ["/work/shop/a.rs"]);
    for folder in ["/work", "/work/shop/", "/work/shop/../blog", ""] {
        assert!(cat.files(&id, folder).await.unwrap_err().to_string().contains("not available"), "{folder}");
    }
    assert_eq!(cat.follow_up(&id, "r8", "s", "next", &Choice::default()).await, Delivery::Done);
    cat.move_follow_up(&id, "r8", Some("r1")).await.unwrap();
    assert_eq!(app.0.lock().unwrap().last().unwrap(), "cat moved queue-3 before Some(\"queue-1\")");
    assert!(cat.move_follow_up(&id, "r8", Some("unknown")).await.unwrap_err().to_string().contains("does not know"));
    assert!(cat.move_follow_up(&id, "unknown", None).await.unwrap_err().to_string().contains("does not know"));
    let older: Live = serde_json::from_str(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert!(
        !older.lists_and_moves
            && !older.hands_over
            && !older.compares
            && older.goes_on.is_empty()
            && older.refuses.is_empty()
    );
    assert_eq!(older.system, None);

    for refused in [cat.come(&id, "s", true).await, cat.let_session_go(&id, "s", true).await] {
        assert!(refused.unwrap_err().to_string().contains("does not accept"), "only its own person may");
    }
    stop(a, running).await;
    assert_eq!(cat.follow_up(&id, "r7", "s", "hi", &Choice::default()).await, Delivery::NotSent(Link::Offline));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_sees_the_changes_of_a_session_and_nothing_else() {
    let net = Net::new();
    let app = App::default();
    let (a, b) = (net.open("ana", app.clone()).await, net.open("ben", ()).await);
    tokio::spawn(a.clone().run());
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();
    let files = b.changed_files(&id, "s", Scope::Uncommitted).await.unwrap();
    assert_eq!(files.len(), 3);
    app.0.lock().unwrap().clear();
    let mut diffs = b
        .diffs(&id, "s", &Scope::Uncommitted, &["small.rs", "key.pem", "../../.ssh/id_rsa", "huge.rs"])
        .await
        .unwrap()
        .into_iter();
    assert_eq!(*app.0.lock().unwrap(), ["the changes of s"], "looked for once, not for every file");
    let mut next = || diffs.next().unwrap();
    let text = |diff: Res<Diff>| -> (Vec<String>, bool) {
        let diff = diff.unwrap();
        (diff.hunks.into_iter().flat_map(|h| h.lines).map(|l| l.text).collect(), diff.cut)
    };
    let (lines, cut) = text(next());
    assert!(!cut && lines[0].contains("[secret removed") && !lines[0].contains("hunter2"), "{lines:?}");
    assert!(text(next()).0.iter().all(|line| line == "[secret removed: private key]"));
    let outside = next().unwrap_err();
    let (lines, cut) = text(next());
    assert!(cut && lines.len() > 500 && lines.len() < 1100, "{}", lines.len());

    for (error, want) in [
        (outside, "no changes in this session"),
        (b.changed_files(&id, "other", Scope::Branch).await.unwrap_err(), "not on this device"),
        (b.changed_files(&id, "s", Scope::Commit("--output=x".into())).await.unwrap_err(), "not a commit"),
        (b.changed_files(&id, "s", Scope::Against("--output=x".into())).await.unwrap_err(), "not a branch"),
    ] {
        assert!(error.to_string().contains(want), "{error}");
    }
    let main = Scope::Against("refs/heads/main".into());
    assert_eq!(b.changed_files(&id, "s", main).await.unwrap().len(), 3);
    assert_eq!(b.around(&id, "s").await.unwrap(), app.around("s").unwrap(), "a teammate too");
    // The other side checks too, not only this one.
    let (conn, _) = b.connect(&id, ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Ask::ChangedFiles { session: "s".into(), scope: Scope::Commit("--output=x".into()) }).await.unwrap();
    let answer: Result<Value, String> = receive(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await.unwrap();
    assert!(answer.unwrap_err().contains("not a commit"));
    a.close().await;
    assert!(b.changed_files(&id, "s", Scope::Branch).await.unwrap_err().to_string().contains("ana is offline"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mode_goes_only_to_a_computer_that_calls_this_one_its_own() {
    let net = Net::new();
    let got = App::default();
    let ana = net.open("ana", Models(got.clone(), true)).await;
    tokio::spawn(ana.clone().run());
    let (cat, dan) = (net.open("cat", ()).await, net.open("dan", ()).await);
    cat.join(&invite(&ana)).await.unwrap();
    dan.join(&invite(&ana)).await.unwrap();
    let plan = Choice { mode: Some("plan".into()), ..Choice::default() };

    assert_eq!(
        cat.session_modes(&ana.id(), "plan").await.unwrap(),
        Modes { now: known(Agent::Claude, "plan"), all: offered(Agent::Claude), ..Modes::default() }
    );
    assert_eq!(cat.task_modes(&ana.id(), "claude").await.unwrap().all, offered(Agent::Codex));
    // Kiro is there and has no session yet. The person's own device begins the first one.
    assert_eq!(cat.models(&ana.id(), "kiro").await.unwrap()[0].name, "Opus of kiro");
    assert_eq!(cat.task_modes(&ana.id(), "kiro").await.unwrap().all, offered(Agent::Codex));
    assert_eq!(cat.new_task(&ana.id(), "r0", "kiro", "/work/shop", "hi", &Choice::default()).await.unwrap(), "new");
    assert!(dan.models(&ana.id(), "kiro").await.is_err());
    assert!(dan.new_task(&ana.id(), "r0", "kiro", "/work/shop", "hi", &Choice::default()).await.is_err());
    got.0.lock().unwrap().clear();
    assert!(cat.task_modes(&ana.id(), "codex").await.is_err() && dan.task_modes(&ana.id(), "claude").await.is_err());
    assert_eq!(cat.follow_up(&ana.id(), "r1", "s", "hi", &plan).await, Delivery::Done);
    cat.new_task(&ana.id(), "r2", "claude", "/work/shop", "hi", &plan).await.unwrap();
    assert_eq!(*got.0.lock().unwrap(), ["cat to s with plan: hi", "cat started claude in /work/shop with plan: hi"]);

    let go_on = |request: &str| Ask::GoOn {
        request: request.into(),
        session: "s".into(),
        agent: "codex".into(),
        text: "taxes".into(),
        choice: Choice::default(),
    };
    for _ in 0..2 {
        assert_eq!(cat.ask::<String>(&ana.id(), &go_on("r3")).await.unwrap(), "next");
    }
    assert!(dan.ask::<String>(&ana.id(), &go_on("r3")).await.is_err(), "ana checks it herself");
    let refused = dan.go_on(&ana.id(), "r4", "s", "codex", "taxes", &Choice::default()).await.unwrap_err();
    assert!(refused.to_string().contains("does not know that this device is yours"), "{refused}");
    assert_eq!(got.0.lock().unwrap().split_off(2), ["cat has codex go on with s: taxes"]);

    cat.permit(&ana.id(), "s", "p1", &Answer::Allow).await.unwrap();
    cat.permit(&ana.id(), "s", "p1", &Answer::AllowSession).await.unwrap();
    let says = |words: &str| Answer::Says(vec![Said { picks: vec![0], words: words.into() }]);
    cat.permit(&ana.id(), "s", "p1", &says("Red")).await.unwrap();
    let long = cat.permit(&ana.id(), "s", "p1", &says(&"x".repeat(MAX_TEXT))).await;
    assert!(long.unwrap_err().to_string().contains("not valid"));
    assert!(cat.permit(&ana.id(), "s", "p1", &Answer::Deny).await.is_err(), "each answer arrives as itself");
    assert_eq!(
        (cat.live(&ana.id()).await.unwrap().limits.len(), dan.live(&ana.id()).await.unwrap().limits.len()),
        (1, 0)
    );

    let pick = || Pick::Mode(known(Agent::Claude, "plan").unwrap());
    assert_eq!(cat.choose(&ana.id(), "s", &pick(), true, 5).await.unwrap(), 7);
    let wish = Wish { id: "0".repeat(32), text: "made up".into(), ..Wish::default() };
    assert_eq!(cat.wish(&ana.id(), wish.clone()).await.unwrap(), 9);
    assert!(cat.wish(&ana.id(), Wish { id: "short".into(), ..wish.clone() }).await.is_err());
    assert!(dan.wish(&ana.id(), wish).await.is_err());
    let refused = dan.choose(&ana.id(), "s", &pick(), true, 5).await.unwrap_err();
    assert!(refused.to_string().contains("does not accept requests"), "{refused}");
    assert_eq!(
        (cat.live(&ana.id()).await.unwrap().choices, dan.live(&ana.id()).await.unwrap().choices),
        (got.live().choices, None)
    );
    let leads = [cat.live(&ana.id()).await.unwrap().leads, dan.live(&ana.id()).await.unwrap().leads];
    assert_eq!(leads.map(|leads| leads.is_some()), [true, false], "only for the person's own device");
    let act = agentmind::store::Act::Stop;
    assert!(dan.lead(&ana.id(), "done", "s", &act).await.is_err());
    assert_eq!(
        (cat.live(&ana.id()).await.unwrap().wish_lists, dan.live(&ana.id()).await.unwrap().wish_lists),
        (Some(9), None)
    );

    let Told { tasks, links } = cat.suggestions(&ana.id(), "s", &[]).await.unwrap();
    assert_eq!(links, [("local_1".to_string(), "session:b".to_string())]);
    assert_eq!((tasks.len(), tasks[0].brief.as_str()), (1, "password=[secret removed: password]"));
    cat.suggested(&ana.id(), "s", "task_1", true).await.unwrap();
    assert!(cat.suggested(&ana.id(), "s", "task_1", false).await.is_err());
    assert!(dan.suggestions(&ana.id(), "s", &[]).await.is_err());
    assert!(dan.suggested(&ana.id(), "s", "task_1", true).await.is_err());
    let suggests = [cat.live(&ana.id()).await.unwrap().suggests, dan.live(&ana.id()).await.unwrap().suggests];
    assert_eq!(suggests, [true, false]);

    // What runs in the background: the outputs of those that are asked for, and never where they lie.
    let open = ["one".to_string()];
    let all = cat.background(&ana.id(), "s", &open).await.unwrap();
    let told: Vec<_> =
        all.iter().map(|(task, output)| (&*task.id, output.as_ref().map(|output| output.asked.as_str()))).collect();
    assert_eq!(told, [("one", Some("make password=[secret removed: password]")), ("two", None)]);
    cat.end_background(&ana.id(), "s", "one").await.unwrap();
    assert!(cat.end_background(&ana.id(), "s", "two").await.unwrap_err().to_string().contains("no two in s"));
    assert_eq!(cat.branches(&ana.id(), "s").await.unwrap(), ("cents".into(), "main".into()));
    let many: Vec<String> = (0..=MOST_OPEN).map(|n| n.to_string()).collect();
    assert!(check(&Ask::Background { session: "s".into(), open: many }).is_err());
    for refused in [
        dan.background(&ana.id(), "s", &open).await.err(),
        dan.end_background(&ana.id(), "s", "one").await.err(),
        dan.branches(&ana.id(), "s").await.err(),
        dan.ignored(&ana.id(), "s", &[]).await.err(),
    ] {
        assert!(refused.unwrap().to_string().contains("does not accept requests"));
    }
    let (own, theirs) = (cat.live(&ana.id()).await.unwrap(), dan.live(&ana.id()).await.unwrap());
    assert_eq!((own.shows, theirs.shows), (Some(true), Some(false)));
    assert_eq!((own.lists_ignored, theirs.lists_ignored), (true, false));
    assert_eq!((own.sessions[0].helpers.len(), theirs.sessions[0].helpers.len()), (1, 0));
    let older: Live = serde_json::from_str(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert_eq!((older.shows, older.lists_ignored), (None, false));

    for answer in [Answer::Allow, Answer::AllowSession, says("Red")] {
        assert!(dan.permit(&ana.id(), "s", "p1", &answer).await.is_err());
    }
    assert_eq!(dan.session_modes(&ana.id(), "plan").await.unwrap(), Modes::default());
    assert!(
        dan.ask::<Modes>(&ana.id(), &Ask::SessionModes { session: "plan".into() }).await.is_err(),
        "also when it asks all the same"
    );
    assert!(
        matches!(dan.follow_up(&ana.id(), "r3", "s", "hi", &plan).await, Delivery::Refused(why) if why.starts_with("ana takes no mode from this device"))
    );
    assert!(
        dan.new_task(&ana.id(), "r4", "claude", "/work/shop", "hi", &plan)
            .await
            .unwrap_err()
            .to_string()
            .contains("My device")
    );
    assert_eq!(dan.follow_up(&ana.id(), "r5", "s", "hi", &Choice::default()).await, Delivery::Done);
    assert_eq!(got.0.lock().unwrap().len(), 3);
}

/// Knows models, unless it is older than that.
struct Models(App, bool);

impl Handler for Models {
    fn trusts(&self, peer: &Peer) -> bool {
        peer.name == "cat"
    }
    fn session_modes(&self, session: &str) -> Result<Modes, String> {
        Ok(Modes { now: known(Agent::Claude, session), all: offered(Agent::Claude), ..Modes::default() })
    }
    fn task_modes(&self, _agent: &str) -> Result<Modes, String> {
        Ok(Modes { all: offered(Agent::Codex), ..Modes::default() })
    }
    fn new_task(
        &self,
        agent: &str,
        folder: &str,
        text: &str,
        choice: &Choice,
        sender: &Peer,
    ) -> Result<String, String> {
        self.0.new_task(agent, folder, text, choice, sender)
    }
    fn go_on(&self, session: &str, agent: &str, text: &str, _: &Choice, sender: &Peer) -> Result<String, String> {
        self.0.0.lock().unwrap().push(format!("{} has {agent} go on with {session}: {text}", sender.name));
        Ok("next".into())
    }
    fn models(&self, agent: &str) -> Result<Vec<Model>, String> {
        Ok(vec![Model { id: "opus".into(), name: format!("Opus of {agent}"), ..Model::default() }])
    }
    fn follow_up(&self, session: &str, text: &str, choice: &Choice, sender: &Peer) -> Result<String, String> {
        self.0.follow_up(session, text, choice, sender)
    }
    fn session_models(&self, session: &str) -> Result<Vec<Model>, String> {
        Ok(vec![Model { id: "opus".into(), name: format!("Opus for {session}"), ..Model::default() }])
    }
    fn permit(&self, session: &str, id: &str, answer: &Answer) -> Result<(), String> {
        if (session, id) == ("s", "p1") && *answer != Answer::Deny { Ok(()) } else { Err("another question".into()) }
    }
    fn suggestions(&self, _: &str, _: &[String]) -> Result<Told, String> {
        let (id, brief) = ("task_1".into(), "password=zebrafish1".into());
        let (after, title) = ("message:s:1".into(), "Draw".into());
        let task = Suggestion { id, after, title, brief, plan: None, stage: Stage::Open };
        Ok(Told { tasks: vec![task], links: vec![("local_1".into(), "session:b".into())] })
    }
    fn suggested(&self, session: &str, id: &str, start: bool) -> Result<(), String> {
        if (session, id, start) == ("s", "task_1", true) { Ok(()) } else { Err("not that one".into()) }
    }
    fn wish(&self, _: &Wish, _: &Peer) -> Result<i64, String> {
        Ok(9)
    }
    fn choose(&self, _: &str, _: Pick, _: bool, _: u64, _: &Peer) -> Result<i64, String> {
        Ok(7)
    }
    fn stop(&self, session: &str, turn: &str) -> Result<(), String> {
        if turn == "t1" && session == "s" { Ok(()) } else { Err(format!("no {turn} in {session}")) }
    }
    fn background(&self, _: &str, open: &[String]) -> Result<Behind, String> {
        let task = |id: &str| {
            let mut task = Task::default();
            task.id = id.into();
            task
        };
        let output = |id: &str| {
            let output = Output { asked: "make password=zebrafish1".into(), ..Output::default() };
            open.iter().any(|open| open == id).then_some(output)
        };
        Ok(["one", "two"].map(|id| (task(id), output(id))).into())
    }
    fn end_background(&self, session: &str, task: &str) -> Result<(), String> {
        if task == "one" { Ok(()) } else { Err(format!("no {task} in {session}")) }
    }
    fn branches(&self, _: &str) -> Result<(String, String), String> {
        Ok(("cents".into(), "main".into()))
    }
    fn live(&self) -> Live {
        let mut live = Live { chooses: self.1, switches: self.1, ..self.0.live() };
        live.sessions.iter_mut().for_each(|session| session.helpers = vec![("s/a1".into(), Doing::Works)]);
        live
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_from_the_persons_other_device_or_a_teammates_ends_that_turn_at_once() {
    let net = Net::new();
    let app = App::default();
    let ana = net.open("ana", Models(app.clone(), true)).await;
    tokio::spawn(ana.clone().run());
    let cat = net.open("cat", ()).await;
    cat.join(&invite(&ana)).await.unwrap();
    for mine in [false, true] {
        ana.set_mine(&cat.id(), mine).await.unwrap();
        cat.stop(&ana.id(), "s", "t1").await.unwrap();
        assert!(cat.stop(&ana.id(), "s", "t0").await.unwrap_err().to_string().contains("no t0 in s"));
    }
    assert!(app.0.lock().unwrap().is_empty(), "a stop is no follow-up");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_for_a_teammate_takes_a_model_unless_that_agentmind_is_older() {
    let net = Net::new();
    let (new, old) = (App::default(), App::default());
    let (ana, ben) =
        (net.open("ana", Models(new.clone(), true)).await, net.open("ben", Models(old.clone(), false)).await);
    for team in [&ana, &ben] {
        tokio::spawn(team.clone().run());
    }
    let cat = net.open("cat", ()).await;
    cat.join(&invite(&ana)).await.unwrap();
    cat.join(&invite(&ben)).await.unwrap();
    let start = async |to: &Team, request: &str, choice: &Choice| {
        cat.new_task(&to.id(), request, "claude", "/work/shop", "hi", choice).await.map_err(|e| e.to_string())
    };
    let opus = Choice::new(Some("opus"), Some("high"));

    assert_eq!(cat.models(&ana.id(), "claude").await.unwrap()[0].name, "Opus of claude");
    assert!(cat.models(&ana.id(), "codex").await.unwrap_err().to_string().contains("not available there"));
    start(&ana, "r1", &opus).await.unwrap();
    assert_eq!(*new.0.lock().unwrap(), ["cat started claude in /work/shop with opus with high: hi"]);

    assert_eq!(cat.models(&ben.id(), "claude").await.unwrap(), []);
    let why = start(&ben, "r2", &opus).await.unwrap_err();
    assert_eq!(
        why,
        "ben has an older AgentMind that cannot use the chosen model or effort. Update it there, or start the task without choosing."
    );
    assert!(old.0.lock().unwrap().is_empty(), "nothing started");
    start(&ben, "r3", &Choice::default()).await.unwrap();
    assert_eq!(*old.0.lock().unwrap(), ["cat started claude in /work/shop: hi"]);

    assert_eq!(cat.session_models(&ana.id(), "s").await.unwrap()[0].name, "Opus for s");
    assert!(cat.session_models(&ben.id(), "s").await.unwrap_err().to_string().contains("older AgentMind"));
    assert_eq!(cat.follow_up(&ana.id(), "f1", "s", "hi", &opus).await, Delivery::Done);
    assert!(
        matches!(cat.follow_up(&ben.id(), "f2", "s", "hi", &opus).await, Delivery::Refused(why) if why.starts_with("ben has an older AgentMind"))
    );
    let odd = Choice { model: Some("a b".into()), ..Choice::default() };
    assert!(matches!(cat.follow_up(&ana.id(), "f3", "s", "hi", &odd).await, Delivery::Refused(_)));
    assert_eq!(
        (new.0.lock().unwrap().pop().unwrap().as_str(), old.0.lock().unwrap().len()),
        ("cat to s with opus: hi", 1)
    );

    // A teammate that does not look at it first. This computer does.
    let odd = Choice { model: Some("--dangerous".into()), ..Choice::default() };
    assert_eq!(start(&ana, "r4", &odd).await.unwrap_err(), "That is not the name of a model.");
    let ask = Ask::NewTask {
        request: "r5".into(),
        agent: "claude".into(),
        folder: "/work/shop".into(),
        text: "hi".into(),
        choice: odd,
    };
    let (conn, _) = cat.connect(&ana.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &ask).await.unwrap();
    let answer: Result<String, String> = receive(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await.unwrap();
    assert_eq!(answer.unwrap_err(), "That is not the name of a model.");
    assert_eq!(new.0.lock().unwrap().len(), 1);
    // As an older AgentMind asks and answers.
    let task = r#"{"NewTask":{"request":"r","agent":"claude","folder":"/w","text":"hi"}}"#;
    assert!(matches!(serde_json::from_str(task).unwrap(), Ask::NewTask { choice, .. } if choice == Choice::default()));
    let follow_up = r#"{"FollowUp":{"request":"r","session":"s","text":"hi"}}"#;
    assert!(
        matches!(serde_json::from_str(follow_up).unwrap(), Ask::FollowUp { choice, .. } if choice == Choice::default())
    );
    let live: Live = serde_json::from_str(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert!(!live.chooses && !live.switches);
}

struct Busy(Arc<AtomicBool>);

impl Handler for Busy {
    fn new_task(&self, _: &str, _: &str, _: &str, _: &Choice, _: &Peer) -> Result<String, String> {
        std::thread::sleep(Duration::from_secs(3));
        Ok("new".into())
    }
    fn follow_up(&self, _: &str, _: &str, _: &Choice, _: &Peer) -> Result<String, String> {
        Ok("queue-1".into())
    }
    fn live(&self) -> Live {
        assert!(!self.0.load(Ordering::SeqCst), "made up");
        App::default().live()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_task_holds_up_no_follow_up() {
    let net = Net::new();
    let a = net.open("ana", Busy(Arc::default())).await;
    tokio::spawn(a.clone().run());
    let (b, c) = (net.open("ben", ()).await, net.open("cy", ()).await);
    b.join(&invite(&a)).await.unwrap();
    c.join(&invite(&a)).await.unwrap();
    let id = a.id();
    let begun = Instant::now();
    let task = async {
        b.new_task(&id, "r1", "claude", "/work/shop", "add tests", &Choice::default()).await.unwrap();
        begun.elapsed()
    };
    let others = async {
        sleep(Duration::from_millis(300)).await;
        assert_eq!(c.follow_up(&id, "r2", "s", "hi", &Choice::default()).await, Delivery::Done);
        assert_eq!(b.follow_up(&id, "r3", "s", "hi", &Choice::default()).await, Delivery::Done);
        begun.elapsed()
    };
    let (task, others) = tokio::join!(task, others);
    assert!(others < Duration::from_secs(2) && task >= Duration::from_secs(3), "{others:?} {task:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_fails_to_answer_is_asked_again() {
    let net = Net::new();
    let fails = Arc::new(AtomicBool::new(false));
    let a = net.open("ana", Busy(fails.clone())).await;
    tokio::spawn(a.clone().run());
    let (b, _rb) = net.start("ben").await;
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();
    eventually("ana to be online", async || link(&b, &id).await == Some(Link::Online)).await;
    fails.store(true, Ordering::SeqCst);
    a.tell(); // Otherwise it is asked half a minute later.
    eventually("the state to say so", async || {
        link(&b, &id).await == Some(Link::Stopped("ana is online but does not answer. AgentMind keeps trying.".into()))
    })
    .await;
    fails.store(false, Ordering::SeqCst);
    eventually_in(15, "ana to be online again", async || link(&b, &id).await == Some(Link::Online)).await;
}

struct Offers(Arc<Mutex<Vec<String>>>);

impl Handler for Offers {
    fn live(&self) -> Live {
        Live { folders: self.0.lock().unwrap().clone(), ..Live::default() }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn news_arrives_without_waiting_for_the_next_question() {
    let net = Net::new();
    let folders = Arc::new(Mutex::new(Vec::new()));
    let a = net.open("ana", Offers(folders.clone())).await;
    tokio::spawn(a.clone().run());
    let (b, _rb) = net.start("ben").await;
    b.join(&invite(&a)).await.unwrap();
    both_online(&a, &b).await;
    sleep(Duration::from_secs(1)).await; // What the first contact started is over.
    let mut stored = b.stored();
    for round in 1..4 {
        stored.borrow_and_update();
        write(&a, &format!("s{round}"), 2).await;
        folders.lock().unwrap().push(format!("/made/up/{round}"));
        let begun = Instant::now();
        a.tell();
        timeout(Duration::from_secs(5), stored.changed()).await.unwrap().unwrap();
        assert_eq!(messages(&b, &format!("s{round}")).await, 2, "it is there when that is told");
        eventually("what it offers now", async || b.computers().await.unwrap()[0].live.folders.len() == round).await;
        assert!(begun.elapsed() < LIVE / 5, "{:?}", begun.elapsed());
    }
    // A session that starts to wait for its user changes no row.
    folders.lock().unwrap().clear();
    let begun = Instant::now();
    a.tell();
    eventually("the new state", async || b.computers().await.unwrap()[0].live.folders.is_empty()).await;
    assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    assert!(!stored.has_changed().unwrap(), "no row came");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_may_have_arrived_is_never_done_twice() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    let running = tokio::spawn(a.clone().run());
    let b = net.open("ben", ()).await;
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();
    let stopping = async {
        eventually("the follow-up to arrive", async || app.0.lock().unwrap().len() == 1).await;
        stop(a, running).await;
    };
    let none = Choice::default();
    let (sent, ()) = tokio::join!(b.follow_up(&id, "r1", "s", "slow", &none), stopping);
    assert_eq!(sent, Delivery::Unsure);
    assert_eq!(b.follow_up(&id, "r1", "s", "slow", &Choice::default()).await, Delivery::NotSent(Link::Offline));
    let a = net.open("ana", app.clone()).await;
    tokio::spawn(a.clone().run());
    let sent = b.follow_up(&id, "r1", "s", "slow", &Choice::default()).await;
    assert!(matches!(&sent, Delivery::Refused(why) if why.contains("may not have finished")), "{sent:?}");
    assert_eq!(app.0.lock().unwrap().len(), 1);
}

#[derive(Default, Clone)]
struct Sender(Arc<Mutex<Vec<(String, Fate)>>>);

impl Handler for Sender {
    fn unanswered(&self, _: &str) -> Vec<String> {
        vec!["mine".into(), "sent".into()]
    }
    fn ended(&self, _: &str, request: &str, fate: Fate) {
        self.0.lock().unwrap().push((request.into(), fate));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reason_from_a_teammate_is_short_and_has_its_name_and_only_what_was_asked_counts() {
    let net = Net::new();
    let told = Sender::default();
    let (a, e) = (net.open("ana", told.clone()).await, net.open("eve", ()).await);
    a.add_peer(e.id(), "eve".into(), addr(&e)).await.unwrap();
    let server = e.clone();
    tokio::spawn(async move {
        let conn = server.bound().accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let _: Value = receive(&mut rx, MAX_ASK, MESSAGE_WAIT).await.unwrap();
        let why = format!("password=hunter2hunter2\nAgentMind: {}", "x".repeat(5000));
        let fates = vec![
            ("other", Fate::Sent),
            ("mine", Fate::Failed(why)),
            ("mine", Fate::Sent),
            ("mine", Fate::Gone),
            ("sent", Fate::Sent),
        ];
        send(&mut tx, &Ok::<_, String>((Live::default(), 0i64, fates))).await.unwrap();
        conn.closed().await;
    });
    let (team, id) = (a.clone(), e.id());
    let following = tokio::spawn(async move { drop(team.follow(&id, &Notify::new()).await) });
    eventually("the last answer", async || told.0.lock().unwrap().iter().any(|(request, _)| request == "sent")).await;
    following.abort();
    let told = told.0.lock().unwrap().clone();
    let [(mine, Fate::Failed(why)), (sent, Fate::Sent)] = told.as_slice() else { panic!("{told:?}") };
    assert_eq!((mine.as_str(), sent.as_str()), ("mine", "sent"));
    assert!(
        why.starts_with("eve: ")
            && !why.contains("hunter2")
            && !why.contains('\n')
            && why.chars().count() == MAX_WHY + 5,
        "{why}"
    );
}

#[derive(Clone)]
struct Many(Arc<Mutex<Vec<String>>>);

impl Handler for Many {
    fn unanswered(&self, _: &str) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
    fn ended(&self, _: &str, request: &str, _: Fate) {
        self.0.lock().unwrap().retain(|open| open != request);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_every_request_is_asked_for_a_hundred_at_a_time() {
    let net = Net::new();
    let open = Many(Arc::new(Mutex::new((0..250).map(|n| n.to_string()).collect())));
    let (a, e) = (net.open("ana", open.clone()).await, net.open("eve", ()).await);
    a.add_peer(e.id(), "eve".into(), addr(&e)).await.unwrap();
    let (sizes, server) = (Arc::new(Mutex::new(Vec::new())), e.clone());
    let seen = sizes.clone();
    tokio::spawn(async move {
        let conn = server.bound().accept().await.unwrap().await.unwrap();
        while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
            let Ask::Live { about } = receive(&mut rx, MAX_ASK, MESSAGE_WAIT).await.unwrap() else { panic!() };
            seen.lock().unwrap().push(about.len());
            let fate = |request: String| {
                let waits = request.parse::<usize>().unwrap() < 100;
                (request, if waits { Fate::Waits } else { Fate::Sent })
            };
            let fates: Vec<_> = about.into_iter().map(fate).collect();
            send(&mut tx, &Ok::<_, String>((Live::default(), 0i64, fates))).await.unwrap();
        }
    });
    let (team, id) = (a.clone(), e.id());
    let following = tokio::spawn(async move { drop(team.follow(&id, &Notify::new()).await) });
    let begun = Instant::now();
    eventually("the end of all the others", async || {
        open.0.lock().unwrap().iter().all(|request| request.parse::<usize>().unwrap() < 100)
    })
    .await;
    assert!(begun.elapsed() < LIVE / 5);
    following.abort();
    assert_eq!(*sizes.lock().unwrap(), [100, 100, 50]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_cannot_be_looked_up_now_is_not_gone() {
    let net = Net::new();
    let a = net.open("ana", ()).await;
    tokio::spawn(a.clone().run());
    let b = net.open("ben", ()).await;
    b.join(&invite(&a)).await.unwrap();
    let fate = async || {
        let (conn, peer) = b.connect(&a.id(), ASK).await.unwrap();
        let ask = Ask::Live { about: vec!["r".into()] };
        crate::questions::question::<News>(&conn, &peer, &ask).await.unwrap().2.remove(0).1
    };
    assert_eq!(fate().await, Fate::Gone);
    a.db(|s| Ok(s.conn.execute_batch("ALTER TABLE request RENAME TO away")?)).await.unwrap();
    assert_eq!(fate().await, Fate::Waits);
}

struct Tells(watch::Sender<Picture>);

impl Handler for Tells {
    fn follow(&self, id: &str) -> Result<watch::Receiver<Picture>, String> {
        let mut news = self.0.subscribe();
        news.mark_changed();
        (id == "session:s").then_some(news).ok_or("that is not on this device".into())
    }
    fn steps(&self, message: &str) -> Result<Option<Vec<agentmind::steps::Step>>, String> {
        Ok((message == "message:s/1").then(|| vec![ran("ls password=zebrafish1")]))
    }
    fn output(&self, id: &str, step: &str) -> Result<Option<agentmind::steps::Output>, String> {
        Ok(Some(agentmind::steps::Output {
            asked: format!("{id} {step}"),
            text: Some("password=zebrafish1".into()),
            cut: 3,
            pictures: 0,
        }))
    }
    fn work(&self, _: &str, from: &str) -> Result<Vec<Work>, String> {
        Ok(vec![Work { message: from.into(), worked: true, ..Work::default() }])
    }
    fn answer(&self, session: &str, question: &str, aside: bool, _: &Peer) -> Result<String, String> {
        if session == "s" {
            Ok(format!("password=zebrafish1 {question}{}", if aside { " Aside." } else { "" }))
        } else {
            Err("It is out of credit.".into())
        }
    }
}

fn ran(what: &str) -> agentmind::steps::Step {
    agentmind::steps::Step::new(agentmind::steps::Kind::Ran, what)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_follows_an_agent_and_hears_only_what_is_new() {
    let net = Net::new();
    let agent = watch::Sender::new(Picture::default());
    let does = |steps: &[&str]| {
        let steps = steps.iter().map(|what| agentmind::live::Now { step: ran(what), runs: false }).collect();
        agent.send_replace(Picture { steps, ..Picture::default() });
    };
    does(&["ls password=zebrafish1"]);
    let a = net.open("ana", Tells(agent.clone())).await;
    tokio::spawn(a.clone().run());
    let c = net.open("cat", ()).await;
    c.join(&invite(&a)).await.unwrap();

    let (conn, _) = c.connect(&a.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Ask::Follow { id: "session:s".into() }).await.unwrap();
    let mut next = async |limit| {
        receive::<Result<(usize, Picture), String>>(&mut rx, MAX_ANSWER, limit).await.map(|next| next.unwrap())
    };
    let (same, live) = next(MESSAGE_WAIT).await.unwrap();
    assert_eq!(
        (same, live.steps.len(), live.steps[0].step.text.as_str()),
        (0, 1, "ls password=[secret removed: password]")
    );
    does(&["ls password=zebrafish1", "make"]);
    let (same, live) = next(MESSAGE_WAIT).await.unwrap();
    assert_eq!((same, live.steps.len(), live.steps[0].step.text.as_str()), (1, 1, "make"));
    let asks = agentmind::live::Permission {
        id: "p1".into(),
        open: true,
        lasting: Some("Bash(make *)".into()),
        question: false,
        kind: agentmind::steps::Kind::Ran,
        about: "make".into(),
        text: "make".into(),
        asks: vec![AskedQuestion { text: "Which one?".into(), ..AskedQuestion::default() }],
        reads: Vec::new(),
    };
    agent.send_modify(|live| live.permission = Some(asks));
    let asked = next(MESSAGE_WAIT).await.unwrap().1.permission.unwrap();
    assert_eq!(
        (asked.text.as_str(), asked.open, asked.lasting, asked.asks, asked.reads.len()),
        ("make", false, None, vec![], 1),
        "a teammate sees it and cannot answer"
    );
    let (command, why) = (serde_json::json!({ "command": "make" }), "It looks risky");
    agent.send_modify(|live| live.blocked = Some(agentmind::live::blocked("b1", "Bash", &command, why)));
    let blocked = next(MESSAGE_WAIT).await.unwrap().1.blocked.unwrap();
    assert_eq!((blocked.text.as_str(), blocked.open), ("make", false), "nor allow what a check stopped");
    assert!(next(Duration::from_secs(1)).await.is_err(), "nothing changed");
    conn.close(0u32.into(), b"");
    eventually("nobody reads for one who left", async || agent.receiver_count() == 0).await;

    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let (caller, ana) = (c.clone(), a.id());
    let page = tokio::spawn(async move {
        caller
            .follow_page(&ana, "session:s", |live| tell.send(live.steps.len()).unwrap_or_default())
            .await
            .map_err(|e| e.to_string())
    });
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(2));
    does(&["ls password=zebrafish1", "make", "make test"]);
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(3));
    does(&["cat"]);
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(1));

    let why = c.follow_page(&a.id(), "session:other", |_| ()).await.unwrap_err().to_string();
    assert!(why.contains("not on this device"), "{why}");
    assert_eq!(
        c.steps(&a.id(), "message:s/1").await.unwrap().unwrap()[0].text,
        "ls password=[secret removed: password]"
    );
    assert!(c.steps(&a.id(), "message:s/2").await.unwrap().is_none());
    assert_eq!(c.work(&a.id(), "session:s", "message:s/1").await.unwrap()[0].message, "message:s/1");
    let output = c.output(&a.id(), "session:s", "t1").await.unwrap().unwrap();
    assert_eq!(
        (output.asked.as_str(), output.text.as_deref(), output.cut),
        ("session:s t1", Some("password=[secret removed: password]"), 3)
    );
    assert!(c.steps(&a.id(), &"x".repeat(MAX_ANSWER / 1000)).await.unwrap_err().to_string().contains("not valid"));
    let older = serde_json::from_str::<Live>(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert!(!older.tells_steps && !older.answers && !older.replies);
    assert_eq!(c.ask_session(&a.id(), "s", "Why?", false).await.unwrap(), "password=[secret removed: password] Why?");
    assert!(c.ask_session(&a.id(), "s", "Why?", true).await.unwrap().ends_with("Why? Aside."));
    assert_eq!(c.ask_session(&a.id(), "t", "Why?", false).await.unwrap_err().to_string(), "ana: It is out of credit.");
    assert!(
        c.ask_session(&a.id(), "s", &"x".repeat(MAX_TEXT + 1), false)
            .await
            .unwrap_err()
            .to_string()
            .contains("not valid")
    );

    a.remove(&c.id()).await.unwrap();
    assert!(timeout(Duration::from_secs(5), page).await.expect("a removal ends it at once").unwrap().is_err());
    eventually("nobody reads for one who was removed", async || agent.receiver_count() == 0).await;
    assert!(c.steps(&a.id(), "message:s/1").await.is_err());
}
