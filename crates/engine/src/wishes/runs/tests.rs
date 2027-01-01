use super::*;
use agentmind::store::put_node;
use agentmind::turns::{self, Why};
use agentmind_sync::LiveSession;
use std::cell::Cell;
use std::path::PathBuf;

/// A device with one session of a stand-in, `a`, whose agent writes down when a turn ends.
struct Lab {
    dir: PathBuf,
    store: Store,
    agents: Agents,
    clock: Cell<i64>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lab {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("agentmind-runs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("graph.db")).unwrap();
        messaging::queued(&store, "a").unwrap(); // Makes the queue.
        Self { dir, store, agents: Agents::default(), clock: Cell::new(now()) }
    }

    fn sql(&self, sql: &str) {
        self.store.conn.execute_batch(sql).unwrap();
    }

    fn put(&self, id: &str, kind: &str, label: &str, body: &str, at: &str) {
        let tx = self.store.conn.unchecked_transaction().unwrap();
        put_node(&tx, id, kind, label, body, at).unwrap();
        tx.commit().unwrap();
    }

    fn with_session(self) -> Self {
        self.put("session:a", "session", "Cart", "", "");
        self.sql(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('a.jsonl', 0, 'a', '', '', 0)",
        );
        self
    }

    fn is(&self, busy: bool, needs_you: Option<&str>) {
        let open = LiveSession {
            agent: "claude".into(),
            session: "a".into(),
            busy: Some(busy),
            needs_you: needs_you.map(String::from),
            can_send: true,
            ..LiveSession::default()
        };
        self.agents.set_open("session:a", open);
    }

    fn time(&self, at: i64) -> String {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')";
        self.store.conn.query_row(sql, [at], |r| r.get(0)).unwrap()
    }

    fn tick(&self) -> String {
        self.clock.set(self.clock.get() + 1);
        self.time(self.clock.get())
    }

    fn asked(&self) {
        let (id, at) = (format!("message:{}", self.clock.get()), self.tick());
        self.put(&id, "message", "user", "words", &at);
        self.sql(&format!("INSERT INTO edge(src, rel, dst, at) VALUES ('{id}', 'said_in', 'session:a', '{at}')"));
    }

    /// One turn from its first word to its end, while somebody looks.
    fn turn(&self, runs: &mut Runs) {
        self.begins(runs);
        self.ends(runs);
    }

    fn begins(&self, runs: &mut Runs) {
        self.sql("UPDATE follow_up SET status = 'sent' WHERE status = 'waiting'; UPDATE turn SET paused = NULL");
        self.asked();
        self.is(true, None);
        runs.look(&self.folders(), &self.store, &self.agents).unwrap();
    }

    fn ends(&self, runs: &mut Runs) {
        self.sql(&format!("INSERT INTO turn_time VALUES ('session:a', '{}', 1, 1)", self.tick()));
        self.is(false, None);
        runs.look(&self.folders(), &self.store, &self.agents).unwrap();
    }

    fn folders(&self) -> Folders {
        Folders { data: self.dir.clone(), claude: self.dir.join("claude"), ..Folders::default() }
    }

    fn wish(&self, text: &str) -> String {
        self.store.add_wish("a", text, "").unwrap()
    }

    /// Those that went.
    fn queue(&self) -> Vec<String> {
        let mut stmt =
            self.store.conn.prepare("SELECT text FROM follow_up WHERE wish = 1 AND status = 'waiting'").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn left(&self) -> usize {
        self.store.wishes().unwrap().len()
    }
}

#[test]
fn the_wishes_go_one_after_the_other_and_each_once() {
    let (lab, mut runs) = (Lab::new("order").with_session(), Runs::default());
    lab.wish("Dark icons");
    lab.wish("Light icons");
    lab.turn(&mut runs);
    assert_eq!((lab.queue(), lab.left()), (vec!["Dark icons".to_string()], 1));
    for _ in 0..3 {
        runs.look(&lab.folders(), &lab.store, &lab.agents).unwrap();
    }
    assert_eq!(lab.queue().len(), 1, "that end of a turn is used up");
    lab.begins(&mut runs);
    assert!(lab.queue().is_empty(), "not while it works");
    lab.ends(&mut runs);
    assert_eq!((lab.queue(), lab.left()), (vec!["Light icons".to_string()], 0));
    // A crash right after the step that saves: the row of the queue and the empty list are there together.
    let again = Store::open(&lab.dir.join("graph.db")).unwrap();
    assert_eq!((messaging::queued(&again, "a").unwrap().len(), again.wishes().unwrap().len()), (2, 0));
}

#[test]
fn a_wish_names_the_file_of_its_skill() {
    let (lab, mut runs) = (Lab::new("skill").with_session(), Runs::default());
    let skill = lab.dir.join("claude").join("skills").join("tidy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: tidy\n---\nSort it.\n").unwrap();
    lab.wish("Use /tidy here");
    lab.turn(&mut runs);
    let went = lab.queue().remove(0);
    assert!(went.starts_with("Use /tidy here\n\n") && went.ends_with("SKILL.md"), "{went}");
}

#[test]
fn only_the_end_of_a_turn_begins_one() {
    let (lab, mut runs) = (Lab::new("rests").with_session(), Runs::default());
    lab.turn(&mut runs);
    lab.wish("Dark icons");
    let look = |runs: &mut Runs| {
        runs.look(&lab.folders(), &lab.store, &lab.agents).unwrap();
        lab.queue().len()
    };
    // The clock of the lab is ahead, so the last turn ended after "now".
    lab.clock.set(now() - 60);
    lab.sql("DELETE FROM turn_time; DELETE FROM edge");
    lab.asked();
    lab.sql(&format!("INSERT INTO turn_time VALUES ('session:a', '{}', 1, 1)", lab.tick()));
    assert_eq!([look(&mut runs), look(&mut runs)], [0, 0], "it rests, and gets a wish");
    assert_eq!(look(&mut Runs::default()), 0, "AgentMind begins");
    // The person takes the pause out, which is no end of a turn either.
    lab.store.pause_wishes(&["a"], true).unwrap();
    lab.clock.set(now());
    lab.turn(&mut runs);
    lab.store.pause_wishes(&["a"], false).unwrap();
    assert_eq!(look(&mut runs), 0);
    lab.turn(&mut runs);
    assert_eq!(lab.queue().len(), 1);
}

#[test]
fn a_wish_waits_while_something_else_is_open() {
    let stops = |why| move |lab: &Lab| turns::stops(&lab.store.conn, "a", why).unwrap();
    let agents_wish = |lab: &Lab| lab.sql("UPDATE wishes SET writer = 'Cart' WHERE NOT paused");
    let helper = |lab: &Lab| {
        lab.put("subagent:a/b", "subagent", "Explore", "1", &lab.time(now()));
        lab.sql("INSERT INTO edge(src, rel, dst) VALUES ('subagent:a/b', 'part_of', 'session:a')");
    };
    let archived = |lab: &Lab| {
        lab.store
            .set_meta(agentmind::store::MARKS, r#"{"here":[{"session":"a","marked":{"Archived":5},"at":1}]}"#)
            .unwrap();
    };
    type Change<'a> = (&'a str, Box<dyn Fn(&Lab) + 'a>);
    let cases: Vec<Change> = vec![
        ("stop", Box::new(stops(Why::Stopped))),
        ("error", Box::new(stops(Why::Error))),
        ("credit", Box::new(stops(Why::Credit))),
        ("follow-up", Box::new(|lab| assert!(messaging::enqueue(&lab.store, "a", "first").is_ok()))),
        (
            "failed",
            Box::new(|lab| {
                messaging::enqueue(&lab.store, "a", "first").unwrap();
                lab.sql("UPDATE follow_up SET status = 'failed: made up'");
            }),
        ),
        ("helper", Box::new(helper)),
        ("paused", Box::new(|lab| lab.store.pause_wishes(&["a"], true).unwrap())),
        ("of an agent", Box::new(agents_wish)),
        ("archived", Box::new(archived)),
    ];
    for (name, change) in cases {
        let (lab, mut runs) = (Lab::new(&name.replace(' ', "-")).with_session(), Runs::default());
        lab.wish("Dark icons");
        lab.begins(&mut runs);
        change(&lab);
        lab.ends(&mut runs);
        assert_eq!((lab.queue().len(), lab.left()), (0, 1), "{name}");
    }
    // It asks something in the middle of its turn, and goes on.
    let (lab, mut runs) = (Lab::new("question").with_session(), Runs::default());
    let id = lab.wish("Dark icons");
    lab.begins(&mut runs);
    lab.is(false, Some("permission"));
    runs.look(&lab.folders(), &lab.store, &lab.agents).unwrap();
    assert!(lab.queue().is_empty());
    // The person edits it at that moment.
    held(&lab.agents.held_wishes).insert(id);
    lab.ends(&mut runs);
    assert!(lab.queue().is_empty());
    held(&lab.agents.held_wishes).clear();
    runs.look(&lab.folders(), &lab.store, &lab.agents).unwrap();
    assert_eq!(lab.queue(), ["Dark icons"]);
}

#[test]
fn a_wish_of_an_agent_holds_up_no_other_and_goes_once_it_is_allowed() {
    let (lab, mut runs) = (Lab::new("allowed").with_session(), Runs::default());
    lab.store.wish_of_agent("Of the agent", "a").unwrap();
    let id = lab.store.wishes().unwrap()[0].id.clone();
    lab.wish("Of the person");
    lab.turn(&mut runs);
    assert_eq!(lab.queue(), ["Of the person"]);
    lab.turn(&mut runs);
    assert!(lab.queue().is_empty() && lab.left() == 1);
    lab.store.allow_wish(&id).unwrap();
    runs.look(&lab.folders(), &lab.store, &lab.agents).unwrap();
    assert!(lab.queue().is_empty(), "a yes is no end of a turn");
    lab.turn(&mut runs);
    assert_eq!(lab.queue(), ["Of the agent"]);
}

#[test]
fn of_two_own_devices_only_the_one_with_the_session_sends() {
    let (here, there) = (Lab::new("here").with_session(), Lab::new("there"));
    there.put("session:@1/a", "session", "Cart", "", "");
    let (mut runs, mut others) = (Runs::default(), Runs::default());
    let meet = || {
        for (from, to) in [(&here, &there), (&there, &here)] {
            from.store.all_wishes().unwrap().iter().for_each(|wish| to.store.merge_wish(wish).unwrap());
        }
    };
    there.wish("Dark icons");
    let second = there.wish("Light icons");
    meet();
    here.begins(&mut runs);
    others.look(&there.folders(), &there.store, &there.agents).unwrap();
    here.ends(&mut runs);
    others.look(&there.folders(), &there.store, &there.agents).unwrap();
    assert_eq!((here.queue(), there.queue()), (vec!["Dark icons".to_string()], Vec::new()));
    meet();
    assert_eq!((here.left(), there.left()), (1, 1));
    // "Start now" on the other device: also there this one sends.
    there.store.want_wish(&second, true).unwrap();
    others.look(&there.folders(), &there.store, &there.agents).unwrap();
    meet();
    runs.look(&here.folders(), &here.store, &here.agents).unwrap();
    meet();
    assert_eq!((messaging::queued(&here.store, "a").unwrap().len(), there.queue().len()), (2, 0));
    assert_eq!((here.left(), there.left()), (0, 0));
}
