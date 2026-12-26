//! Real endpoints on this computer, talking over loopback without relays or address servers.

mod asking;
mod finding;
mod joining;

use super::*;
use crate::contact::{ADDRESS, LIVE, address_at, keep_address, possible, receive, send};
use crate::exchange::{Hello, MAX_BATCH, MAX_HELLO, Member, fitting};
use crate::invites::{INVITE_PREFIX, read_invite, write_invite};
use crate::questions::{Ask, MAX_ANSWER, MAX_ASK, MAX_REQUESTS, MAX_TEXT, MAX_WHY, News, shorten};
use agentmind::ingest::Agent;
use agentmind::live::Live as Picture;
use agentmind::models::{Choice, Model};
use agentmind::modes::{Modes, known, offered};
use agentmind::store::{put_edge, put_node};
use agentmind::team::{Batch, Row};
use agentmind::usage::Limit;
use agentmind_changes::{Diff, FileChange, Hunk, Kind, Line, LineKind, Scope};
use iroh::address_lookup::MemoryLookup;
use iroh::endpoint::PortmapperConfig;
use iroh::tls::CaTlsConfig;
use iroh::{EndpointAddr, SecretKey, TransportAddr};
use serde_json::Value;
use std::collections::HashSet;
use std::collections::hash_map::Entry;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Instant, SystemTime};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

mod apart;
mod files;
mod limits;
mod nearby;
mod reconnect;
mod removed;
mod two_teams;

/// Counts what reached the app. The first call is slow enough for the caller to hang up meanwhile.
#[derive(Default, Clone)]
struct App(Arc<Mutex<Vec<String>>>);

impl Handler for App {
    fn follow_up(&self, session: &str, text: &str, choice: &Choice, sender: &Peer) -> Result<String, String> {
        if text == "fail" {
            return Err("no such session".into());
        }
        let with = choice.model.iter().chain(&choice.mode).map(|id| format!(" with {id}")).collect::<String>();
        self.0.lock().unwrap().push(format!("{} to {session}{with}: {text}", sender.name));
        if text == "slow" {
            std::thread::sleep(Duration::from_millis(400));
        }
        Ok(format!("queue-{}", self.0.lock().unwrap().len()))
    }
    fn new_task(
        &self,
        agent: &str,
        folder: &str,
        text: &str,
        choice: &Choice,
        sender: &Peer,
    ) -> Result<String, String> {
        let with = choice
            .model
            .iter()
            .chain(&choice.effort)
            .chain(&choice.mode)
            .map(|id| format!(" with {id}"))
            .collect::<String>();
        self.0.lock().unwrap().push(format!("{} started {agent} in {folder}{with}: {text}", sender.name));
        Ok("new".into())
    }
    fn live(&self) -> Live {
        let session = LiveSession { session: "s".into(), busy: Some(true), can_send: true, ..LiveSession::default() };
        Live {
            sessions: vec![session],
            folders: vec!["/work/shop".into()],
            projects: vec!["acme/shop".into()],
            agents: vec!["claude".into()],
            lists_and_moves: true,
            answers: true,
            chooses: true,
            switches: true,
            modes: true,
            tells_steps: true,
            tells_context: true,
            takes_files: true,
            goes_on: vec!["codex".into()],
            refuses: vec!["old".into()],
            stuck: [("Gone.".into(), vec!["old".into()])].into(),
            again: vec!["done".into()],
            worktrees: [("done".into(), Some("fix/cart".into()))].into(),
            starts: vec!["kiro".into()],
            limits: vec![Limit { agent: "claude".into(), minutes: 300, used: 62., ..Limit::default() }],
            version: "0.1.0".into(),
        }
    }
    fn files(&self, folder: &str) -> Result<Vec<String>, String> {
        Ok(vec![format!("{folder}/a.rs")])
    }
    fn move_follow_up(&self, queued: &str, before: Option<&str>, sender: &Peer) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("{} moved {queued} before {before:?}", sender.name));
        Ok(())
    }
    fn changed_files(&self, session: &str, scope: &Scope) -> Result<Changed, String> {
        self.0.lock().unwrap().push(format!("the changes of {session}"));
        if session != "s" {
            return Err("that session is not on this device".into());
        }
        let file = |path: &str| FileChange {
            path: path.into(),
            old_path: None,
            kind: Kind::Modified,
            added: 1,
            removed: 0,
            binary: false,
        };
        Ok(Changed {
            folder: "/work/shop".into(),
            scope: scope.clone(),
            files: vec![file("small.rs"), file("huge.rs"), file("key.pem")],
        })
    }
    fn diff(&self, _changed: &Changed, file: &FileChange) -> Result<Diff, String> {
        let texts: Vec<String> = match file.path.as_str() {
            "small.rs" => vec!["let password = \"hunter2hunter2\";".into()],
            "key.pem" => {
                ["-----BEGIN PRIVATE KEY-----", "MIIabc", "-----END PRIVATE KEY-----"].map(String::from).to_vec()
            }
            _ => vec!["\u{1}".repeat(1000); 5000],
        };
        let lines =
            texts.into_iter().map(|text| Line { kind: LineKind::Added, old: None, new: Some(1), text }).collect();
        Ok(Diff { hunks: vec![Hunk { heading: String::new(), lines }], cut: false })
    }
}

struct Net {
    /// Stands for the servers that know where every computer is. None when they cannot be reached.
    lookup: Option<MemoryLookup>,
    root: PathBuf,
}

impl Net {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("agentmind-sync-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&root);
        Self { lookup: Some(MemoryLookup::new()), root }
    }

    fn without_servers() -> Self {
        let mut net = Self::new();
        net.lookup = None;
        net
    }

    fn dir(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Not on the network yet.
    fn quiet(&self, name: &str, handler: impl Handler) -> Arc<Team> {
        self.quiet_at("127.0.0.1", name, handler)
    }

    fn quiet_at(&self, at: &str, name: &str, handler: impl Handler) -> Arc<Team> {
        let (lookup, dir, at) = (self.lookup.clone(), self.dir(name), at.parse::<std::net::IpAddr>().unwrap());
        let store = Store::open(&dir.join("graph.db")).unwrap();
        let network = move |port| {
            let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
            let builder = builder.clear_ip_transports().bind_addr((at, port)).unwrap();
            let builder = match &lookup {
                Some(lookup) => builder.address_lookup(lookup.clone()),
                None => builder,
            };
            (builder, RelayMode::Disabled)
        };
        Team::open(&dir, Arc::new(Mutex::new(store)), handler, Arc::new(network))
    }

    async fn open(&self, name: &str, handler: impl Handler) -> Arc<Team> {
        let team = self.quiet(name, handler);
        team.endpoint().await.unwrap();
        set_name(&held(&team.store), name).unwrap();
        self.moved(&team);
        team
    }

    /// The servers hear where a computer is now.
    fn moved(&self, team: &Team) {
        self.lookup.as_ref().map(|lookup| lookup.set_endpoint_info(addr(team)));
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
    let addrs = endpoint.bound_sockets().into_iter().map(TransportAddr::Ip);
    EndpointAddr::from_parts(endpoint.id(), addrs)
}

/// `invite` waits for a relay that these tests do not have.
fn invite(team: &Team) -> String {
    let secret = random_id();
    let removed = held(&team.store).removed().unwrap().len();
    held(&team.invites).insert(
        secret.clone(),
        Made { at: SystemTime::now(), begun: Instant::now(), removed, used: false, member: false },
    );
    write_invite(&addr(team), &secret).unwrap()
}

fn hello(members: &[String], removed: &[String]) -> Hello {
    let addr = SecretKey::generate().public().into();
    let members = members.iter().map(|id| Member { id: id.clone(), name: None, addr: None }).collect();
    Hello { cursor: 0, addr, members, removed: removed.into() }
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

async fn link(team: &Team, id: &str) -> Option<Link> {
    team.computers().await.unwrap().into_iter().find(|near| near.peer.id == id).map(|near| near.link)
}

async fn several(net: &Net, count: usize) -> Vec<Arc<Team>> {
    let mut teams = Vec::new();
    for n in 0..count {
        let (team, _) = net.start(&format!("pc{n}")).await;
        write(&team, &format!("s{n}"), 2).await;
        teams.push(team);
    }
    teams
}

/// Everyone has everyone's session, with its name.
async fn all_have_all(teams: &[Arc<Team>]) {
    let missing = async || {
        let mut missing = Vec::new();
        for (n, team) in teams.iter().enumerate() {
            for (m, other) in teams.iter().enumerate().filter(|(m, _)| *m != n) {
                if messages(team, &format!("s{m}")).await != 2
                    || owners(team, &format!("s{m}")).await != [format!("pc{m}")]
                {
                    missing.push(format!("{n} from {m}: {:?}", link(team, &other.id()).await));
                }
            }
        }
        missing
    };
    let begun = Instant::now();
    while !missing().await.is_empty() {
        assert!(begun.elapsed() < Duration::from_secs(20), "{:#?}", missing().await);
        sleep(Duration::from_millis(50)).await;
    }
    println!("all {} have everything after {:?}", teams.len(), begun.elapsed());
}

async fn eventually(what: &str, check: impl AsyncFn() -> bool) {
    eventually_in(10, what, check).await;
}

async fn eventually_in(secs: u64, what: &str, check: impl AsyncFn() -> bool) {
    for _ in 0..secs * 20 {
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
    eventually("both graphs to match", async || messages(&a, "two").await == 4 && messages(&b, "one").await == 3).await;
    eventually("names", async || owners(&a, "two").await == ["ben"] && owners(&b, "one").await == ["ana"]).await;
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
    send(&mut tx, &hello(&[], &[])).await.unwrap();
    assert_eq!(receive::<String>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap(), "ana");
    let (rows, cursor, left): (_, i64, u32) = receive(&mut rx, MAX_BATCH, MESSAGE_WAIT).await.unwrap();
    assert!(left > 0, "the graph must not arrive in one batch");
    let (batch, from) = (Batch { rows, cursor, more: true }, id.clone());
    b.db(move |s| Ok(s.apply(&from, &batch).map_err(|e| e.to_string())?)).await.unwrap();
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

/// When each of them last synced with each of the others, which changes with every sync.
async fn synced(teams: &[Arc<Team>]) -> Vec<Vec<String>> {
    let mut times = Vec::new();
    for team in teams {
        times.push(all(team, "SELECT synced_at FROM computer ORDER BY n".into()).await);
    }
    times
}

/// Long enough for a sync or a question that brings about the next one, and too short for the sync on the timer.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_without_news_does_not_sync() {
    let teams = several(&Net::without_servers(), 5).await;
    for other in &teams[1..] {
        other.join(&invite(&teams[0])).await.unwrap();
    }
    all_have_all(&teams).await;
    let mut synced_again = 0;
    // Once can still be the end of the joining, or a connection that a busy computer lost.
    for _ in 0..3 {
        sleep(Duration::from_secs(2)).await;
        let before = synced(&teams).await;
        sleep(Duration::from_secs(11)).await;
        let after = synced(&teams).await;
        synced_again =
            before.iter().flatten().zip(after.iter().flatten()).filter(|(before, after)| before != after).count();
        if synced_again == 0 {
            return;
        }
    }
    panic!("{synced_again} of 20 synced again without news");
}

/// Three that have everything of each other. Returns once a computer that slept can come back without a sync.
async fn three_that_know_all() -> Vec<Arc<Team>> {
    let teams = several(&Net::without_servers(), 3).await;
    for other in &teams[1..] {
        other.join(&invite(&teams[0])).await.unwrap();
    }
    all_have_all(&teams).await;
    // What they learned about each other while joining can still be news once.
    for _ in 0..4 {
        sleep(Duration::from_secs(1)).await;
        let before = synced(&teams).await;
        teams[0].woke_up();
        sleep(Duration::from_secs(3)).await;
        for team in &teams {
            let online = async || team.computers().await.unwrap().iter().all(|near| near.link == Link::Online);
            eventually("all to be online again", online).await;
        }
        if synced(&teams).await == before {
            return teams;
        }
    }
    panic!("they sync again after each sleep");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_slept_syncs_only_what_is_new() {
    let teams = three_that_know_all().await;
    // Nobody is told of these, as when they were written just before the sleep. One is on each side.
    write(&teams[0], "here", 2).await;
    write(&teams[1], "there", 2).await;
    let begun = Instant::now();
    teams[0].woke_up();
    eventually("what is new on both sides", async || {
        messages(&teams[1], "here").await == 2 && messages(&teams[0], "there").await == 2
    })
    .await;
    assert!(begun.elapsed() < LIVE / 5, "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_graph_that_was_not_cleaned_is_not_shared() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let b = net.open("ben", ()).await;
    write(&a, "one", 3).await;
    set_rules(&a, 0).await;
    b.join(&invite(&a)).await.unwrap();
    assert!(b.sync_with(&a.id()).await.is_err());
    assert!(b.live(&a.id()).await.unwrap_err().to_string().contains("still cleaning its history"));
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
    eventually("a device with a team to go online", async || a.net.lock().await.is_some()).await;
    assert_eq!(a.id(), id);
    a.close().await;
    timeout(Duration::from_secs(5), running).await.unwrap().unwrap();
    assert!(a.live(&b.id()).await.unwrap_err().to_string().contains("was stopped"));
}

// The tests below began as attacks that worked.
