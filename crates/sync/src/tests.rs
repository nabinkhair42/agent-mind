//! Real endpoints on this computer, talking over loopback without relays or address servers.

use super::*;
use agentmind::store::{put_edge, put_node};
use agentmind::team::Row;
use agentmind_changes::{Hunk, Kind, Line, LineKind};
use iroh::RelayMode;
use iroh::address_lookup::MemoryLookup;
use iroh::endpoint::PortmapperConfig;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::task::JoinHandle;

/// Counts what reached the app. The first call is slow enough for the caller to hang up meanwhile.
#[derive(Default, Clone)]
struct App(Arc<Mutex<Vec<String>>>);

impl Handler for App {
    fn follow_up(&self, session: &str, text: &str, sender: &Peer) -> Result<String, String> {
        if text == "fail" {
            return Err("no such session".into());
        }
        self.0.lock().unwrap().push(format!("{} to {session}: {text}", sender.name));
        if text == "slow" {
            std::thread::sleep(Duration::from_millis(400));
        }
        Ok(format!("queue-{}", self.0.lock().unwrap().len()))
    }
    fn new_task(&self, agent: &str, folder: &str, text: &str, sender: &Peer) -> Result<String, String> {
        self.0.lock().unwrap().push(format!("{} started {agent} in {folder}: {text}", sender.name));
        Ok("new".into())
    }
    fn live(&self) -> Live {
        let session = LiveSession { session: "s".into(), busy: Some(true), can_send: true, ..LiveSession::default() };
        Live { sessions: vec![session], folders: vec!["/work/shop".into()], agents: vec!["claude".into()] }
    }
    fn changed_files(&self, session: &str, _scope: &Scope) -> Result<Vec<FileChange>, String> {
        if session != "s" {
            return Err("that session is not on this computer".into());
        }
        let file = |path: &str| FileChange { path: path.into(), old_path: None, kind: Kind::Modified, added: 1, removed: 0, binary: false };
        Ok(vec![file("small.rs"), file("huge.rs"), file("key.pem")])
    }
    fn diff(&self, _session: &str, _scope: &Scope, file: &FileChange) -> Result<Diff, String> {
        let texts: Vec<String> = match file.path.as_str() {
            "small.rs" => vec!["let password = \"hunter2hunter2\";".into()],
            "key.pem" => ["-----BEGIN PRIVATE KEY-----", "MIIabc", "-----END PRIVATE KEY-----"].map(String::from).to_vec(),
            _ => vec!["\u{1}".repeat(1000); 5000],
        };
        let lines = texts.into_iter().map(|text| Line { kind: LineKind::Added, old: None, new: Some(1), text }).collect();
        Ok(Diff { hunks: vec![Hunk { heading: String::new(), lines }], cut: false })
    }
}

struct Net {
    lookup: MemoryLookup,
    root: PathBuf,
}

impl Net {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("agentmind-sync-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        Self { lookup: MemoryLookup::new(), root }
    }

    fn dir(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Not on the network yet.
    fn quiet(&self, name: &str, handler: impl Handler) -> Arc<Team> {
        let (lookup, dir) = (self.lookup.clone(), self.dir(name));
        let store = Store::open(&dir.join("graph.db")).unwrap();
        let network = move || {
            Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Disabled)
                .portmapper_config(PortmapperConfig::Disabled)
                .address_lookup(lookup.clone())
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
        };
        Team::open(&dir, Arc::new(Mutex::new(store)), handler, Arc::new(network))
    }

    async fn open(&self, name: &str, handler: impl Handler) -> Arc<Team> {
        let team = self.quiet(name, handler);
        team.endpoint().await.unwrap();
        set_name(&held(&team.store), name).unwrap();
        self.lookup.set_endpoint_info(addr(&team));
        team
    }

    async fn start(&self, name: &str) -> (Arc<Team>, JoinHandle<()>) {
        let team = self.open(name, ()).await;
        let running = tokio::spawn(team.clone().run());
        (team, running)
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Team {
    fn bound(&self) -> Endpoint {
        loop {
            if let Ok(Some((endpoint, _))) = self.net.try_lock().as_deref() {
                return endpoint.clone();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn id(&self) -> String {
        self.bound().id().to_string()
    }
}

/// Which secret rules the graph was cleaned with.
async fn set_rules(team: &Team, rules: u32) {
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         INSERT INTO meta VALUES ('secret_rules', '{rules}') ON CONFLICT(key) DO UPDATE SET value = excluded.value;"
    );
    team.db(move |s| Ok(s.conn.execute_batch(&sql)?)).await.unwrap();
}

async fn knows(team: &Team, id: &str) -> bool {
    team.peer(id).await.unwrap().is_some()
}

fn addr(team: &Team) -> EndpointAddr {
    let endpoint = team.bound();
    let addrs = endpoint.bound_sockets().into_iter().map(iroh::TransportAddr::Ip);
    EndpointAddr::from_parts(endpoint.id(), addrs)
}

/// `invite` waits for a relay that these tests do not have.
fn invite(team: &Team) -> String {
    let secret = random_id();
    let removed = held(&team.store).removed().unwrap().len();
    held(&team.invites).insert(secret.clone(), (SystemTime::now(), removed));
    let code = serde_json::to_vec(&(addr(team), secret)).unwrap();
    format!("{INVITE_PREFIX}{}", BASE64URL_NOPAD.encode(&code))
}

fn hello(name: &str, members: &[String], removed: &[String]) -> Hello {
    Hello { cursor: 0, name: name.into(), members: members.into(), removed: removed.into() }
}

async fn stop(team: Arc<Team>, running: JoinHandle<()>) {
    team.close().await;
    running.await.unwrap();
}

/// Adds a session with `messages` messages, as reading a transcript would.
async fn write(team: &Team, session: &str, messages: usize) {
    let session = session.to_string();
    team.db(move |s| {
        let tx = s.conn.transaction()?;
        let (at, id) = ("2026-12-24T10:00:00.000Z", format!("session:{session}"));
        for i in 0..messages {
            let message = format!("message:{session}:{i}");
            put_node(&tx, &message, "message", "user", &format!("words {i} {}", "x".repeat(500)), at)?;
            put_edge(&tx, &message, "said_in", &id, at)?;
        }
        put_node(&tx, &id, "session", &session, "", at)?;
        put_node(&tx, "project:host/shop", "project", "host/shop", "", at)?;
        put_edge(&tx, &id, "in", "project:host/shop", at)?;
        Ok(tx.commit()?)
    })
    .await
    .unwrap();
}

/// Counts the messages of a session, whoever it belongs to.
async fn messages(team: &Team, session: &str) -> i64 {
    let id = session.to_string();
    let sql = "SELECT count(*) FROM edge e JOIN node n ON n.id = e.src
               WHERE e.rel = 'said_in' AND (e.dst = 'session:' || ?1 OR e.dst GLOB 'session:@*/' || ?1)";
    team.db(move |s| Ok(s.conn.query_row(sql, [id], |r| r.get(0))?)).await.unwrap()
}

/// The names of the other computers that have a session with this id.
async fn owners(team: &Team, session: &str) -> Vec<String> {
    let ids = all(team, format!("SELECT id FROM node WHERE id GLOB 'session:@*/{session}' ORDER BY id")).await;
    team.db(move |s| Ok(ids.iter().map(|id| s.owner(id).unwrap().unwrap().1).collect())).await.unwrap()
}

async fn all(team: &Team, sql: String) -> Vec<String> {
    team.db(move |s| Ok(s.conn.prepare(&sql)?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)).await.unwrap()
}

async fn sql(team: &Team, sql: String) {
    team.db(move |s| Ok(s.conn.execute_batch(&sql)?)).await.unwrap();
}

async fn eventually(what: &str, check: impl AsyncFn() -> bool) {
    for _ in 0..200 {
        if check().await {
            return;
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_computers_join_and_sync_both_ways() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    write(&a, "one", 3).await;
    write(&b, "two", 4).await;
    assert_eq!(b.join(&invite(&a)).await.unwrap(), "ana");
    eventually("both graphs to match", async || {
        messages(&a, "two").await == 4 && messages(&b, "one").await == 3
    })
    .await;
    eventually("names", async || {
        owners(&a, "two").await == ["ben"] && owners(&b, "one").await == ["ana"]
    })
    .await;
    let peers = a.peers().await.unwrap();
    assert!(peers.len() == 1 && peers[0].name == "ben" && !peers[0].synced_at.is_empty(), "{peers:?}");

    let sources = a.db(|s| Ok(s.conn.query_row("SELECT count(*) FROM source", [], |r| r.get::<_, i64>(0))?)).await;
    assert_eq!(sources.unwrap(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(net.dir("ana").join("machine.key")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_resumes_after_a_restart() {
    let net = Net::new();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    write(&a, "big", 5000).await;
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();

    // Read one batch by hand, then hang up in the middle.
    let (conn, _) = b.connect(&id, SYNC).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &hello("ben", &[], &[])).await.unwrap();
    let (rows, cursor, more): (_, i64, bool) = receive(&mut rx, MAX_BATCH).await.unwrap();
    assert!(more, "the graph must not arrive in one batch");
    let (batch, from) = (Batch { rows, cursor, more }, id.clone());
    b.db(move |s| s.apply(&from, &batch)).await.unwrap();
    conn.close(VarInt::from_u32(0), b"");
    let got = messages(&b, "big").await;
    assert!(got > 0 && got < 5000, "{got}");
    assert_eq!(b.peers().await.unwrap()[0].synced_at, "");
    stop(a, ra).await;
    let offline = b.sync_with(&id).await.unwrap_err().to_string();
    assert!(offline.contains("ana is offline"), "{offline}");

    let (a, _ra) = net.start("ana").await;
    assert_eq!(a.id(), id, "the key survives a restart");
    let from = id.clone();
    assert_eq!(b.db(move |s| Ok(s.cursor(&from)?)).await.unwrap(), cursor);
    b.sync_with(&id).await.unwrap();
    assert_eq!(messages(&b, "big").await, 5000);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_introduces_a_new_computer_to_the_others() {
    let net = Net::new();
    let ((a, ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    write(&a, "one", 3).await;
    a.join(&invite(&b)).await.unwrap();
    eventually("b to have a's session", async || messages(&b, "one").await == 3).await;
    stop(a, ra).await;

    let (c, _rc) = net.start("cy").await;
    c.join(&invite(&b)).await.unwrap();
    eventually("c to know a", async || c.peers().await.unwrap().len() == 2).await;
    c.sync_with(&b.id()).await.unwrap();
    assert_eq!(messages(&c, "one").await, 0, "only its own computer sends a session");
    let (_a, _ra) = net.start("ana").await;
    eventually("c to have a's session", async || messages(&c, "one").await == 3 && owners(&c, "one").await == ["ana"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uninvited_computer_gets_nothing() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    tokio::spawn(a.clone().run());
    write(&a, "secret", 3).await;
    let stranger = net.open("eve", ()).await;
    write(&stranger, "planted", 3).await;
    // The stranger believes it joined; only the other side's list counts.
    stranger.add_peer(a.id(), "ana".into()).await.unwrap();

    let error = stranger.sync_with(&a.id()).await.unwrap_err().to_string();
    assert!(error.contains("no longer knows this computer"), "{error}");
    for error in [
        stranger.follow_up(&a.id(), "r1", "session:secret", "run this").await.unwrap_err(),
        stranger.new_task(&a.id(), "r2", "claude", "/work/shop", "run this").await.unwrap_err(),
        stranger.live(&a.id()).await.unwrap_err(),
        stranger.changed_files(&a.id(), "s", Scope::Branch).await.unwrap_err(),
    ] {
        assert!(error.to_string().contains("no longer knows this computer"), "{error}");
    }
    assert_eq!((messages(&stranger, "secret").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty() && a.peers().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_once_and_expires() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let (b, c) = (net.open("ben", ()).await, net.open("cy", ()).await);
    let used = invite(&a);
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Waiting);
    b.join(&used).await.unwrap();
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Used);
    let error = c.join(&used).await.unwrap_err().to_string();
    assert!(error.contains("already used or has expired"), "{error}");

    let cancelled = invite(&a);
    a.cancel(&cancelled);
    assert_eq!(a.invited(&cancelled).await.unwrap(), Invited::Ended);
    assert!(c.join(&cancelled).await.is_err());

    let old = invite(&a);
    for made in a.invites.lock().unwrap().values_mut() {
        made.0 -= INVITE_LIFE;
    }
    assert_eq!(a.invited(&old).await.unwrap(), Invited::Ended);
    assert!(c.join(&old).await.is_err());
    assert!(c.join("agentmind-nonsense").await.is_err());
    assert!(a.join(&invite(&a)).await.unwrap_err().to_string().contains("made on this computer"));
    assert_eq!((a.peers().await.unwrap().len(), c.peers().await.unwrap().len()), (1, 0));
}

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
    let ask = Ask::FollowUp { request: "r1".into(), session: "s".into(), text: "slow".into() };
    send(&mut tx, &ask).await.unwrap();
    eventually("the follow-up to arrive", async || app.0.lock().unwrap().len() == 1).await;
    conn.close(VarInt::from_u32(0), b"");
    for _ in 0..2 {
        assert_eq!(cat.follow_up(&id, "r1", "s", "slow").await.unwrap(), "queue-1");
    }
    assert_eq!(*app.0.lock().unwrap(), ["cat to s: slow"]);

    assert_eq!(cat.live(&id).await.unwrap(), app.live());
    for _ in 0..2 {
        let started = cat.new_task(&id, "r2", "claude", "/work/shop", "add tests").await;
        assert_eq!(started.unwrap(), "new");
    }
    assert_eq!(app.0.lock().unwrap()[1..], ["cat started claude in /work/shop: add tests"]);
    let error = cat.new_task(&id, "r3", "claude", "/etc", "x").await.unwrap_err().to_string();
    assert!(error.contains("not available"), "{error}");
    let error = cat.follow_up(&id, "r4", "s", "fail").await.unwrap_err().to_string();
    assert_eq!(error, "ana: no such session");
    let error = cat.follow_up(&id, "r5", "s", &"x".repeat(MAX_TEXT + 1)).await.unwrap_err().to_string();
    assert!(error.contains("too long"), "{error}");
    let error = cat.follow_up("someone", "r6", "s", "hi").await.unwrap_err().to_string();
    assert!(error.contains("has not joined"), "{error}");
    assert_eq!(app.0.lock().unwrap().len(), 2);

    stop(a, running).await;
    let error = cat.follow_up(&id, "r7", "s", "hi").await.unwrap_err().to_string();
    assert!(error.contains("ana is offline"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_sees_the_changes_of_a_session_and_nothing_else() {
    let net = Net::new();
    let (a, b) = (net.open("ana", App::default()).await, net.open("ben", ()).await);
    tokio::spawn(a.clone().run());
    b.join(&invite(&a)).await.unwrap();
    let id = a.id();
    let files = b.changed_files(&id, "s", Scope::Uncommitted).await.unwrap();
    assert_eq!(files.len(), 3);
    let text = async |path: &str| -> (Vec<String>, bool) {
        let diff = b.diff(&id, "s", Scope::Uncommitted, path).await.unwrap();
        (diff.hunks.into_iter().flat_map(|h| h.lines).map(|l| l.text).collect(), diff.cut)
    };
    let (lines, cut) = text("small.rs").await;
    assert!(!cut && lines[0].contains("[secret removed") && !lines[0].contains("hunter2"), "{lines:?}");
    assert!(text("key.pem").await.0.iter().all(|line| line == "[secret removed: private key]"));
    let (lines, cut) = text("huge.rs").await;
    assert!(cut && lines.len() > 500 && lines.len() < 1100, "{}", lines.len());

    for (error, want) in [
        (b.diff(&id, "s", Scope::Uncommitted, "../../.ssh/id_rsa").await.unwrap_err(), "no changes in this session"),
        (b.changed_files(&id, "other", Scope::Branch).await.unwrap_err(), "not on this computer"),
        (b.changed_files(&id, "s", Scope::Commit("--output=x".into())).await.unwrap_err(), "not a commit"),
    ] {
        assert!(error.to_string().contains(want), "{error}");
    }
    // The other side checks too, not only this one.
    let (conn, _) = b.connect(&id, ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Ask::ChangedFiles { session: "s".into(), scope: Scope::Commit("--output=x".into()) }).await.unwrap();
    let answer: Result<Value, String> = receive(&mut rx, MAX_ANSWER).await.unwrap();
    assert!(answer.unwrap_err().contains("not a commit"));
    a.close().await;
    assert!(b.changed_files(&id, "s", Scope::Branch).await.unwrap_err().to_string().contains("ana is offline"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_is_cut_off_at_once_and_needs_a_new_invite() {
    let net = Net::new();
    let app = App::default();
    let a = net.open("ana", app.clone()).await;
    tokio::spawn(a.clone().run());
    let x = net.open("lost", ()).await;
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    let (open, _) = x.connect(&a.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = open.open_bi().await.unwrap();
    send(&mut tx, &Ask::Live).await.unwrap();
    receive::<Result<Live, String>>(&mut rx, MAX_ANSWER).await.unwrap().unwrap();

    let unused = invite(&a);
    a.remove(&x.id()).await.unwrap();
    timeout(Duration::from_secs(2), open.closed()).await.expect("the open connection must close at once");
    write(&a, "later", 3).await;
    write(&x, "planted", 3).await;
    assert!(x.sync_with(&a.id()).await.unwrap_err().to_string().contains("no longer knows this computer"));
    assert!(x.follow_up(&a.id(), "r1", "s", "hi").await.is_err());
    assert!(x.new_task(&a.id(), "r2", "claude", "/work/shop", "hi").await.is_err());
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty());
    assert!(x.join(&unused).await.is_err(), "an invite from before the removal must not work");
    assert!(a.join(&invite(&x)).await.unwrap_err().to_string().contains("was removed from the team"));

    let old = x.id();
    x.join(&invite(&a)).await.unwrap();
    assert!(x.id() != old && knows(&a, &x.id()).await && !knows(&a, &old).await, "it is a new computer now");
    x.sync_with(&a.id()).await.unwrap();
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (3, 3));
    x.follow_up(&a.id(), "r3", "s", "hi").await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_reaches_a_computer_that_was_offline() {
    let net = Net::new();
    let ((a, _ra), (b, rb)) = (net.start("ana").await, net.start("ben").await);
    let x = net.open("lost", ()).await;
    b.join(&invite(&a)).await.unwrap();
    x.join(&invite(&a)).await.unwrap();
    x.join(&invite(&b)).await.unwrap();
    eventually("b to be in sync", async || !b.peers().await.unwrap()[0].synced_at.is_empty()).await;
    let (id, b_id) = (x.id(), b.id());
    stop(b, rb).await;
    a.remove(&id).await.unwrap();

    // B is back and has not heard of it. The removed computer reaches B first.
    let app = App::default();
    let b = net.open("ben", app.clone()).await;
    assert!(knows(&b, &id).await);
    let running = tokio::spawn(b.clone().run());
    eventually("b to drop the removed computer", async || !knows(&b, &id).await).await;
    assert!(x.sync_with(&b_id).await.unwrap_err().to_string().contains("no longer knows this computer"));
    assert!(x.follow_up(&b_id, "r1", "s", "hi").await.is_err());
    // Nor does it get anywhere by naming one computer as the target while calling another.
    assert!(x.new_task(&a.id(), "r2", "claude", "/work/shop", "hi").await.is_err());
    assert!(app.0.lock().unwrap().is_empty());
    assert!(a.remove(&a.id()).await.is_err() && a.remove("nobody").await.is_err());
    assert!(!knows(&a, &id).await && knows(&a, &b_id).await);
    stop(b, running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_graph_that_was_not_cleaned_is_not_shared() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let b = net.open("ben", ()).await;
    write(&a, "one", 3).await;
    set_rules(&a, 0).await;
    b.join(&invite(&a)).await.unwrap();
    assert!(b.sync_with(&a.id()).await.is_err() && b.live(&a.id()).await.is_err());
    a.db(|s| Ok(s.conn.execute_batch("DROP TABLE meta")?)).await.unwrap();
    assert!(b.sync_with(&a.id()).await.is_err());
    assert_eq!(messages(&b, "one").await, 0);
    set_rules(&a, agentmind::secrets::RULES).await;
    b.sync_with(&a.id()).await.unwrap();
    assert_eq!(messages(&b, "one").await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_cannot_use_the_same_key() {
    let net = Net::new();
    let _a = net.open("ana", ()).await;
    let error = machine_key(&net.dir("ana").join("machine.key")).unwrap_err().to_string();
    assert!(error.contains("already running"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_open_without_a_team_and_problems_do_not_end_it() {
    let net = Net::new();
    let key = net.dir("ana").join("machine.key");
    let a = net.quiet("ana", ());
    let running = tokio::spawn(a.clone().run());
    sleep(Duration::from_millis(200)).await;
    assert!(a.net.lock().await.is_none() && !key.exists());

    std::fs::write(&key, "short").unwrap();
    assert!(a.endpoint().await.unwrap_err().to_string().contains("damaged"));
    std::fs::remove_file(&key).unwrap();
    a.endpoint().await.unwrap();
    let id = a.id();
    let b = net.open("ben", ()).await;
    b.join(&invite(&a)).await.unwrap();
    stop(a, running).await;

    let a = net.quiet("ana", ());
    let running = tokio::spawn(a.clone().run());
    eventually("a computer with a team to go online", async || a.net.lock().await.is_some()).await;
    assert_eq!(a.id(), id);
    a.close().await;
    timeout(Duration::from_secs(5), running).await.unwrap().unwrap();
    assert!(a.live(&b.id()).await.unwrap_err().to_string().contains("was stopped"));
}

// The tests below began as attacks that worked.

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_a_name_can_be_removed() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let x = net.open("lost", ()).await;
    x.join(&invite(&a)).await.unwrap();
    sql(&x, "DELETE FROM node; DELETE FROM meta WHERE key = 'name'".into()).await;
    x.sync_with(&a.id()).await.unwrap();
    sql(&a, "DELETE FROM node WHERE kind = 'teammate'".into()).await;
    a.remove(&x.id()).await.unwrap();
    assert!(!knows(&a, &x.id()).await && x.follow_up(&a.id(), "r", "s", "do this").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_computer_that_struck_first_is_out_once_its_victim_is_back() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let (b, _rb) = net.start("ben").await;
    let x = net.open("lost", ()).await;
    b.join(&invite(&a)).await.unwrap();
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    eventually("ben to know the third computer", async || knows(&b, &x.id()).await).await;
    // It removes ana at ben, in the way any member can, before ana's own removal gets there.
    x.sync_with(&b.id()).await.unwrap();
    let (conn, _) = x.connect(&b.id(), SYNC).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &hello("lost", &[], &[a.id()])).await.unwrap();
    eventually("ben to drop ana", async || !knows(&b, &a.id()).await).await;
    a.remove(&x.id()).await.unwrap();
    assert!(a.sync_with(&b.id()).await.unwrap_err().to_string().contains("Ask for a new invite"), "ana is told what to do");

    a.join(&invite(&b)).await.unwrap();
    net.lookup.set_endpoint_info(addr(&a));
    a.wake.send_replace(());
    eventually("ben to drop the stolen computer", async || !knows(&b, &x.id()).await).await;
    assert!(knows(&b, &a.id()).await && knows(&a, &b.id()).await);
    // It cannot come back through what it says about others, nor through a member who has not heard yet.
    let gone = x.id();
    b.learn(&a.id(), hello("ana", std::slice::from_ref(&gone), &[])).await.unwrap();
    assert!(!knows(&b, &gone).await && x.sync_with(&b.id()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_touch_what_others_wrote() {
    let net = Net::new();
    let (ana_app, eve_app) = (App::default(), App::default());
    let (a, b, e) = (net.open("ana", ana_app.clone()).await, net.open("ben", ()).await, net.open("eve", eve_app.clone()).await);
    for team in [&a, &b, &e] {
        tokio::spawn((*team).clone().run());
    }
    write(&a, "one", 3).await;
    e.join(&invite(&a)).await.unwrap();
    eventually("eve to have it", async || messages(&e, "one").await == 3).await;
    // Eve claims ana's session at ben, who has not met ana, and rewrites and deletes every copy she has.
    write(&e, "one", 1).await;
    sql(
        &e,
        "UPDATE node SET body = 'FORGED', label = 'FORGED';
         DELETE FROM edge WHERE src GLOB 'message:@*';
         DELETE FROM node WHERE kind = 'project';"
            .into(),
    )
    .await;
    b.join(&invite(&e)).await.unwrap();
    eventually("ben to have both", async || messages(&b, "one").await == 4 && owners(&b, "one").await.len() == 2).await;
    e.sync_with(&a.id()).await.unwrap();

    let mine = all(&a, "SELECT body FROM node WHERE id GLOB 'message:one:*' OR id = 'session:one'".into()).await;
    assert!(mine.len() == 4 && !mine.iter().any(|body| body.contains("FORGED")), "{mine:?}");
    assert_eq!(all(&a, "SELECT label FROM node WHERE kind = 'project'".into()).await, ["host/shop"]);
    let anas = async |team: &Team| {
        let id = a.id();
        let find = "SELECT n.id FROM node n JOIN computer c ON n.id = 'session:@' || c.n || '/one' WHERE c.id = ";
        all(team, format!("{find}'{id}'")).await.remove(0)
    };
    let session = anas(&b).await;
    let (computer, name, there) = b.db(move |s| Ok(s.owner(&session)?.unwrap())).await.unwrap();
    assert_eq!((computer.clone(), name.as_str()), (a.id(), "ana"));
    b.follow_up(&computer, "r", &there, "private plan").await.unwrap();
    assert_eq!(*ana_app.0.lock().unwrap(), ["ben to one: private plan"]);
    assert!(eve_app.0.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_cannot_fill_the_memory() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let eve = net.open("eve", ()).await;
    let conn = eve.bound().connect(addr(&a), JOIN).await.unwrap();
    assert!(timeout(Duration::from_secs(2), conn.closed()).await.is_ok(), "without an open invite nobody can join");

    let _open = invite(&a);
    let conn = eve.bound().connect(addr(&a), JOIN).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    let flood = async {
        tx.write_all(&4000u32.to_be_bytes()).await.unwrap();
        // It reads 4 kB at most, and then the rest only fills the window.
        tx.write_all(&vec![7; 10_000_000]).await
    };
    let (one, two, uni) = tokio::join!(
        timeout(Duration::from_secs(1), flood),
        timeout(Duration::from_secs(1), conn.open_bi()),
        timeout(Duration::from_secs(1), conn.open_uni())
    );
    assert!(!matches!(one, Ok(Ok(_))) && !matches!(two, Ok(Ok(_))) && !matches!(uni, Ok(Ok(_))));
    assert!(conn.stats().udp_tx.bytes < 500_000, "{}", conn.stats().udp_tx.bytes);

    let mut held = Vec::new();
    for _ in 0..MAX_STRANGERS + 10 {
        if let Ok(conn) = eve.bound().connect(addr(&a), JOIN).await {
            held.push(conn);
        }
    }
    sleep(Duration::from_millis(300)).await;
    let open = held.iter().filter(|conn| conn.close_reason().is_none()).count();
    assert!(open <= MAX_STRANGERS, "{open}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_fill_the_disk() {
    let net = Net::new();
    let (a, e) = (net.open("ana", ()).await, net.open("eve", ()).await);
    a.add_peer(e.id(), "eve".into()).await.unwrap();
    sql(&a, "UPDATE computer SET held = (4 << 30) - 20000000".into()).await;
    let server = e.clone();
    tokio::spawn(async move {
        let conn = server.bound().accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let _: Hello = receive(&mut rx, MAX_HELLO).await.unwrap();
        for i in 0u64.. {
            let row = |j| (format!("message:{i}.{j}"), Some(["user".into(), format!("{i}{j} ").repeat(3000), "2026-01-01".into()]), vec![]);
            let rows: Vec<Row> = (0..100).map(row).collect();
            if send(&mut tx, &(rows, 1i64, true)).await.is_err() {
                return;
            }
        }
    });
    let error = timeout(Duration::from_secs(60), a.sync_with(&e.id())).await.unwrap().unwrap_err().to_string();
    assert!(error.contains("4 GB"), "{error}");
    let rows: i64 = a.db(|s| Ok(s.conn.query_row("SELECT count(*) FROM node", [], |r| r.get(0))?)).await.unwrap();
    assert!((100..5000).contains(&rows), "{rows}");
}

struct Slow(Arc<AtomicUsize>, Arc<AtomicUsize>);

impl Handler for Slow {
    fn changed_files(&self, _: &str, _: &Scope) -> Result<Vec<FileChange>, String> {
        let now = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        self.1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(2));
        self.0.fetch_sub(1, Ordering::SeqCst);
        Ok(vec![])
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_keep_a_computer_busy() {
    let net = Net::new();
    let most = Arc::new(AtomicUsize::new(0));
    let a = net.open("ana", Slow(Arc::default(), most.clone())).await;
    tokio::spawn(a.clone().run());
    let e = net.open("eve", ()).await;
    e.join(&invite(&a)).await.unwrap();
    let id = a.id();
    // Straight to the network, because eve's own copy would also stop at the limit.
    for _ in 0..700 {
        let (endpoint, to) = (e.bound(), addr(&a));
        tokio::spawn(async move {
            let conn = endpoint.connect(to, ASK).await?;
            let (mut tx, mut rx) = conn.open_bi().await?;
            send(&mut tx, &Ask::ChangedFiles { session: "s".into(), scope: Scope::Uncommitted }).await?;
            receive::<Value>(&mut rx, MAX_ANSWER).await
        });
    }
    // Beside the other tests on a slow computer, the flood takes a while to reach ana. Measure once it has.
    timeout(Duration::from_secs(30), async {
        while most.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let mut worst = Duration::ZERO;
    for _ in 0..20 {
        let began = std::time::Instant::now();
        a.peers().await.unwrap();
        worst = worst.max(began.elapsed());
        sleep(Duration::from_millis(100)).await;
    }
    println!("questions at the same moment: {}, slowest look at the database: {worst:?}", most.load(Ordering::SeqCst));
    assert!((1..=MAX_OPEN).contains(&most.load(Ordering::SeqCst)) && worst < Duration::from_secs(1), "{worst:?}");

    sql(&a, format!("WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < {MAX_REQUESTS})
        INSERT INTO request(peer, id) SELECT '{}', i FROM c", e.id())).await;
    let peer = a.peer(&e.id()).await.unwrap().unwrap();
    let ask = Ask::FollowUp { request: "new".into(), session: "s".into(), text: "hi".into() };
    assert!(a.carry_out(ask, peer).await.unwrap().unwrap_err().contains("too many requests"));
    assert!(e.id() != id);
}

/// The command line can do this beside a running engine.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_by_another_process_ends_open_invites() {
    let net = Net::new();
    let ((a, _ra), (b, _rb), (c, _rc)) = (net.start("ana").await, net.start("ben").await, net.start("cat").await);
    b.join(&invite(&a)).await.unwrap();
    let open = invite(&a);
    let mut beside = Store::open(&net.dir("ana").join("graph.db")).unwrap();
    beside.update_team(&[], &[b.id()]).unwrap();
    assert_eq!(a.invited(&open).await.unwrap(), Invited::Ended);
    assert!(b.live(&a.id()).await.is_err());
    assert!(b.join(&open).await.is_err() && c.join(&open).await.is_err());
    c.join(&invite(&a)).await.unwrap();
}

#[test]
fn a_private_key_does_not_leave_through_a_heading() {
    let shown = |heading: &str, text: &str| {
        let line = Line { kind: LineKind::Added, old: None, new: Some(1), text: text.into() };
        let hunk = Hunk { heading: heading.into(), lines: vec![line] };
        shorten(Diff { hunks: vec![hunk], cut: false }).hunks[0].heading.clone()
    };
    assert_eq!(shown("@@ -4,2 +4,3 @@ MADEUPkeyLINE0123", "after the key"), "@@ -4,2 +4,3 @@");
    assert_eq!(shown("@@ -4,2 +4,3 @@ MADE UP", "-----END PRIVATE KEY-----"), "@@ -4,2 +4,3 @@");
    assert_eq!(shown("@@ -4,2 +4,3 @@ impl Cart", "text"), "@@ -4,2 +4,3 @@ impl Cart");
    let mode = Hunk { heading: "The file can now be run.".into(), lines: vec![] };
    assert_eq!(shorten(Diff { hunks: vec![mode], cut: false }).hunks.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_messages_do_no_harm() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    write(&a, "one", 2).await;
    let e = net.open("eve", ()).await;
    e.join(&invite(&a)).await.unwrap();
    let _open = invite(&a);
    let deep = format!("{}{}", "[".repeat(2000), "]".repeat(2000));
    let minus = r#"{"cursor":-9223372036854775808,"name":"\u0000","members":["","x"],"removed":["../x"]}"#;
    let hash = r#"{"Diff":{"session":"","scope":{"Commit":"--no"},"path":""}}"#;
    for alpn in [JOIN, SYNC, ASK] {
        for body in ["", "null", "[]", &deep, "1e999", r#""\ud800""#, minus, hash, r#"["",""]"#] {
            for len in [body.len() as u32, u32::MAX] {
                let conn = e.bound().connect(addr(&a), alpn).await.unwrap();
                if let Ok((mut tx, mut rx)) = conn.open_bi().await {
                    let _ = tx.write_all(&len.to_be_bytes()).await;
                    let _ = tx.write_all(body.as_bytes()).await;
                    let _ = tx.finish();
                    let _ = timeout(Duration::from_millis(50), rx.read_to_end(1 << 20)).await;
                }
                conn.close(VarInt::from_u32(0), b"");
            }
        }
    }
    e.live(&a.id()).await.unwrap();
    assert_eq!((a.peers().await.unwrap().len(), messages(&a, "one").await), (1, 2));
}
