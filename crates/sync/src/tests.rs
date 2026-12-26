//! Real endpoints on this computer, talking over loopback without relays or address servers.

use super::*;
use crate::contact::{ADDRESS, Cut, LIVE, address_at, keep_address, possible, receive, send};
use crate::exchange::{Hello, MAX_BATCH, MAX_HELLO, Member, fitting};
use crate::invites::{INVITE_PREFIX, read_invite, write_invite};
use crate::questions::{Ask, MAX_ANSWER, MAX_ASK, MAX_REQUESTS, MAX_TEXT, MAX_WHY, News, shorten};
use agentmind::live::Live as Picture;
use agentmind::ingest::Agent;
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
mod nearby;
mod reconnect;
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
    fn new_task(&self, agent: &str, folder: &str, text: &str, choice: &Choice, sender: &Peer) -> Result<String, String> {
        let with = choice.model.iter().chain(&choice.effort).chain(&choice.mode).map(|id| format!(" with {id}")).collect::<String>();
        self.0.lock().unwrap().push(format!("{} started {agent} in {folder}{with}: {text}", sender.name));
        Ok("new".into())
    }
    fn live(&self) -> Live {
        let session = LiveSession { session: "s".into(), busy: Some(true), can_send: true, ..LiveSession::default() };
        Live { sessions: vec![session], folders: vec!["/work/shop".into()], projects: vec!["acme/shop".into()], agents: vec!["claude".into()], lists_and_moves: true, answers: true, chooses: true, switches: true, modes: true, tells_steps: true, tells_context: true, takes_files: true, goes_on: vec!["codex".into()], refuses: vec!["old".into()], stuck: [("Gone.".into(), vec!["old".into()])].into(), again: vec!["done".into()], worktrees: [("done".into(), Some("fix/cart".into()))].into(), starts: vec!["kiro".into()], limits: vec![Limit { agent: "claude".into(), minutes: 300, used: 62., ..Limit::default() }], version: "0.1.0".into() }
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
        let file = |path: &str| FileChange { path: path.into(), old_path: None, kind: Kind::Modified, added: 1, removed: 0, binary: false };
        Ok(Changed { folder: "/work/shop".into(), scope: scope.clone(), files: vec![file("small.rs"), file("huge.rs"), file("key.pem")] })
    }
    fn diff(&self, _changed: &Changed, file: &FileChange) -> Result<Diff, String> {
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
    held(&team.invites).insert(secret.clone(), Made { at: SystemTime::now(), begun: Instant::now(), removed, used: false, member: false });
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
    send(&mut tx, &hello(&[], &[])).await.unwrap();
    assert_eq!(receive::<String>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await.unwrap(), "ana");
    let (rows, cursor, left): (_, i64, u32) = receive(&mut rx, MAX_BATCH, MESSAGE_WAIT).await.unwrap();
    assert!(left > 0, "the graph must not arrive in one batch");
    let (batch, from) = (Batch { rows, cursor, more: true }, id.clone());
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
    assert_eq!(messages(&c, "one").await, 0, "only its own device sends a session");
    let (_a, _ra) = net.start("ana").await;
    while messages(&c, "one").await == 0 {
        sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(owners(&c, "one").await, ["ana"], "the name is there before the first row");
    eventually("c to have a's session", async || messages(&c, "one").await == 3).await;
}

/// Stands for another program at the port of a computer that was just closed.
async fn take_port(addr: &EndpointAddr) -> std::net::UdpSocket {
    let Some(TransportAddr::Ip(at)) = addr.addrs.first() else { panic!("{addr:?}") };
    loop {
        match std::net::UdpSocket::bind(at) {
            Ok(socket) => return socket,
            Err(_) => sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Everyone has everyone's session, with its name.
async fn all_have_all(teams: &[Arc<Team>]) {
    let missing = async || {
        let mut missing = Vec::new();
        for (n, team) in teams.iter().enumerate() {
            for (m, other) in teams.iter().enumerate().filter(|(m, _)| *m != n) {
                if messages(team, &format!("s{m}")).await != 2 || owners(team, &format!("s{m}")).await != [format!("pc{m}")] {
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

async fn several(net: &Net, count: usize) -> Vec<Arc<Team>> {
    let mut teams = Vec::new();
    for n in 0..count {
        let (team, _) = net.start(&format!("pc{n}")).await;
        write(&team, &format!("s{n}"), 2).await;
        teams.push(team);
    }
    teams
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_finds_each_other_without_servers() {
    let teams = several(&Net::without_servers(), 5).await;
    for pair in teams.windows(2) {
        pair[1].join(&invite(&pair[0])).await.unwrap();
    }
    all_have_all(&teams).await;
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
        synced_again = before.iter().flatten().zip(after.iter().flatten()).filter(|(before, after)| before != after).count();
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
    eventually("what is new on both sides", async || messages(&teams[1], "here").await == 2 && messages(&teams[0], "there").await == 2).await;
    assert!(begun.elapsed() < LIVE / 5, "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_travels_at_once_although_there_is_no_other_news() {
    let teams = three_that_know_all().await;
    let lost = teams[2].id();
    let begun = Instant::now();
    teams[0].remove(&lost).await.unwrap();
    eventually("the other one to drop it", async || !knows(&teams[1], &lost).await).await;
    assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn many_join_at_once_through_different_members_without_servers() {
    let teams = several(&Net::without_servers(), 9).await;
    // Each one is new, and joins somebody who is in the team already.
    for new in [1..3, 3..7, 7..9] {
        let mut joining = JoinSet::new();
        for n in new {
            let (team, invite) = (teams[n].clone(), invite(&teams[(n - 1) / 2]));
            joining.spawn(async move { team.join(&invite).await.unwrap() });
        }
        joining.join_all().await;
    }
    all_have_all(&teams).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_find_each_other_after_both_were_closed_without_servers() {
    let net = Net::without_servers();
    let ((a, ra), (b, rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to, ports) = (a.id(), b.id(), [&a, &b].map(|team| addr(team)));
    let online = async |a: &Team, b: &Team| link(a, &to).await == Some(Link::Online) && link(b, &at).await == Some(Link::Online);
    eventually("both to be online", async || online(&a, &b).await).await;
    stop(a, ra).await;
    stop(b, rb).await;
    let ((a, ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    assert_eq!([&a, &b].map(|team| addr(team)), ports, "each one keeps its port");
    eventually("both to be online again", async || online(&a, &b).await).await;

    // Another program takes the port while ana is closed. Ana calls ben from another one.
    stop(a, ra).await;
    let _other = take_port(&ports[0]).await;
    let (a, _ra) = net.start("ana").await;
    assert_ne!(addr(&a), ports[0]);
    eventually("both to be online at a new port", async || online(&a, &b).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_choose_whom_others_call_nor_cut_them_off() {
    let net = Net::without_servers();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    b.join(&invite(&a)).await.unwrap();
    ra.abort();
    let id = b.id();
    let says = |addrs: &[&str]| {
        let addr = |text: &&str| text.parse().map(TransportAddr::Ip).unwrap_or_else(|_| TransportAddr::Relay(text.parse().unwrap()));
        Hello { addr: EndpointAddr::from_parts(id.parse().unwrap(), addrs.iter().map(addr)), ..hello(&[], &[]) }
    };
    let relay = iroh::defaults::prod::default_relay_map().urls::<Vec<_>>().remove(0).to_string();
    let long = format!("http://127.0.0.1:9/{}", "x".repeat(900_000));
    let all = ["127.0.0.1:53", "192.168.1.1:80", "224.0.0.1:5353", "192.168.1.9:7777", "203.0.113.9:7777", "http://127.0.0.1:8080/any/path", &long, &relay];
    a.learn(&id, says(&all)).await.unwrap();
    let kept = a.address_of(&id).await.unwrap();
    let want = EndpointAddr::from_parts(kept.id, [TransportAddr::Relay(relay.parse().unwrap()), TransportAddr::Ip("192.168.1.9:7777".parse().unwrap()), TransportAddr::Ip("203.0.113.9:7777".parse().unwrap())]);
    assert_eq!(kept, want);
    // The same from a row that an older AgentMind kept.
    keep_address(&held(&a.store), &id, &says(&all).addr);
    assert_eq!(a.address_of(&id).await.unwrap(), want);

    // With few places, the relay and the address that the internet sees come first.
    let many: Vec<String> = (1..9).map(|n| format!("10.0.0.{n}:7777")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).chain(["203.0.113.9:7777", &relay]).collect();
    let few = possible(says(&many).addr, &a.relays().await.unwrap(), MAX_HINTS);
    assert!(few.addrs.len() == MAX_HINTS && few.relay_urls().count() == 1 && few.ip_addrs().any(|at| at.to_string() == "203.0.113.9:7777"), "{few:?}");

    // The largest team there can be, with the longest names, still fits. Whatever is larger loses its hints.
    let member = |name: String| {
        let id = SecretKey::generate().public();
        Member { id: id.to_string(), name: Some(name), addr: Some(EndpointAddr::from_parts(id, few.addrs.clone())) }
    };
    let team = |name: &str| Hello { members: (0..1000).map(|_| member(name.into())).collect(), ..hello(&[], &[]) };
    let hinted = |hello: Hello| fitting(hello).unwrap().members.iter().filter(|m| m.name.is_some() || m.addr.is_some()).count();
    assert_eq!(hinted(team(&"\u{1f5a5}".repeat(MAX_NAME))), 1000);
    assert_eq!(hinted(team(&"x".repeat(2000))), 0);
}

/// Many that cannot be reached, for example because a member made them up.
#[tokio::test(flavor = "multi_thread")]
async fn a_newcomer_is_seen_at_once_beside_many_that_cannot_be_reached() {
    let net = Net::without_servers();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = [TransportAddr::Ip(silent.local_addr().unwrap())];
    let made_up: Vec<Member> = (0..60)
        .map(|_| SecretKey::generate().public())
        .map(|id| Member { id: id.to_string(), name: None, addr: Some(EndpointAddr::from_parts(id, addrs.clone())) })
        .collect();
    let hinter = SecretKey::generate().public();
    a.add_peer(hinter.to_string(), "eve".into(), hinter.into()).await.unwrap();
    a.learn(&hinter.to_string(), Hello { members: made_up, ..hello(&[], &[]) }).await.unwrap();
    sleep(Duration::from_secs(2)).await; // All places to meet somebody are taken.
    b.join(&invite(&a)).await.unwrap();
    let begun = Instant::now();
    let id = b.id();
    eventually("ana to see ben", async || link(&a, &id).await.is_some_and(|link| link.online())).await;
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_member_helps_two_that_both_moved_without_servers() {
    let net = Net::without_servers();
    let ((a, ra), (b, rb), (c, _rc)) = (net.start("ana").await, net.start("ben").await, net.start("cy").await);
    b.join(&invite(&a)).await.unwrap();
    c.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    let online = async |a: &Team, b: &Team| link(a, &to).await == Some(Link::Online) && link(b, &at).await == Some(Link::Online);
    eventually("ana and ben to be online", async || online(&a, &b).await).await;
    eventually("cy and ben to be online", async || link(&c, &to).await == Some(Link::Online)).await;
    let old = [&a, &b].map(|team| addr(team));
    stop(a, ra).await;
    stop(b, rb).await;
    // Neither can have its port again, so neither is where the other one knows it.
    let _taken = [take_port(&old[0]).await, take_port(&old[1]).await];
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    assert!(addr(&a) != old[0] && addr(&b) != old[1]);
    eventually("ana and ben to be online again", async || online(&a, &b).await).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_member_says_about_others_is_only_a_hint() {
    let net = Net::without_servers();
    let ((a, ra), b) = (net.start("ana").await, net.open("ben", ()).await);
    b.join(&invite(&a)).await.unwrap();
    ra.abort(); // Nobody is called from here on.
    let (made_up, victim) = (SecretKey::generate().public(), "192.0.2.7");
    let says = |id: &str, name: &str, ports: std::ops::Range<u16>| {
        let addrs = ports.map(|port| TransportAddr::Ip(format!("{victim}:{port}").parse().unwrap()));
        let members = vec![Member { id: id.into(), name: Some(name.into()), addr: Some(EndpointAddr::from_parts(id.parse().unwrap(), addrs)) }];
        Hello { members, ..hello(&[], &[]) }
    };
    let shown = async |team: &Team, id: &str| team.peer(id).await.unwrap().unwrap().name;
    // Of a computer that nobody met, a name without what cannot be seen, and a few addresses at most.
    let id = made_up.to_string();
    a.learn(&b.id(), says(&id, "Studio\u{202e} ghp_abcdefghijklmnopqrstuvwxyz", 40..60)).await.unwrap();
    assert!(shown(&a, &id).await.starts_with("Studio [secret removed: GitHub token]"));
    assert!(a.address_of(&id).await.unwrap().is_empty(), "ports of well-known services are not called");
    a.learn(&b.id(), says(&id, "Ben", 5000..6000)).await.unwrap();
    assert_eq!(a.address_of(&id).await.unwrap().addrs.len(), MAX_HINTS);
    assert!(shown(&a, &id).await.starts_with("Ben (") && shown(&a, &b.id()).await.starts_with("ben ("), "a taken name shows whose it is");
    // Ben gave his own name and address.
    let mine = a.address_of(&b.id()).await.unwrap();
    a.learn(&b.id(), says(&b.id(), "Eve", 7000..7001)).await.unwrap();
    assert!(shown(&a, &b.id()).await.starts_with("ben ("));
    assert!(mine.addrs.is_subset(&a.address_of(&b.id()).await.unwrap().addrs));
    // And what was only heard is not passed on.
    let heard = a.db(move |s| Ok((s.given_name(&id)?, address_at(s, ADDRESS, &id, &HashSet::new())))).await.unwrap();
    assert_eq!(heard, (None, None));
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
    stranger.add_peer(a.id(), "ana".into(), addr(&a)).await.unwrap();

    let error = stranger.sync_with(&a.id()).await.unwrap_err().to_string();
    assert!(error.contains("has not heard of this device yet"), "{error}");
    let sent = stranger.follow_up(&a.id(), "r1", "session:secret", "run this", &Choice::default()).await;
    assert!(matches!(&sent, Delivery::NotSent(Link::Stopped(why)) if why.contains("has not heard of this device yet")), "{sent:?}");
    for error in [
        stranger.new_task(&a.id(), "r2", "claude", "/work/shop", "run this", &Choice::default()).await.unwrap_err(),
        stranger.live(&a.id()).await.unwrap_err(),
        stranger.changed_files(&a.id(), "s", Scope::Branch).await.unwrap_err(),
    ] {
        assert!(error.to_string().contains("has not heard of this device yet"), "{error}");
    }
    assert_eq!((messages(&stranger, "secret").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty() && a.peers().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_once_and_every_failure_says_what_to_do() {
    let net = Net::new();
    let (a, ra) = net.start("ana").await;
    let (b, c) = (net.open("ben", ()).await, net.open("cy", ()).await);
    let refused = async |team: &Team, invite: &str, why: &str| {
        let error = team.join(invite).await.unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    };
    let used = invite(&a);
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Waiting);
    b.join(&used).await.unwrap();
    assert_eq!(a.invited(&used).await.unwrap(), Invited::Used);
    refused(&c, &used, "already used").await;
    assert_eq!(a.cancel(&used).await.unwrap(), Invited::Used, "too late to cancel");

    let (cancelled, other) = (invite(&a), invite(&a));
    assert_eq!(a.cancel(&cancelled).await.unwrap(), Invited::Ended);
    refused(&c, &cancelled, "was cancelled, or").await;
    assert_eq!(b.join(&other).await.unwrap(), "ana", "both may have moved, so this brings them together again");
    b.touch(&a.id(), |t| t.link = Link::Online);
    refused(&b, &other, "ana is already in your team").await;
    assert_eq!(a.invited(&other).await.unwrap(), Invited::Member, "a member does not use it up");

    // The clock was set back an hour after this one was made.
    let ahead = invite(&a);
    held(&a.invites).values_mut().for_each(|made| made.at += Duration::from_secs(3600));
    assert_eq!(a.invited(&ahead).await.unwrap(), Invited::Waiting);
    held(&a.invites).values_mut().for_each(|made| made.at -= Duration::from_secs(3600));

    let old = invite(&a);
    held(&a.invites).values_mut().for_each(|made| made.at -= INVITE_LIFE);
    assert_eq!(a.invited(&old).await.unwrap(), Invited::Ended);
    refused(&c, &old, "ran out").await;
    refused(&a, &invite(&a), "made on this device").await;

    // The answer to a computer that joined was lost, so only ana knows of it.
    let lost = invite(&a);
    a.add_peer(c.id(), "cy".into(), addr(&c)).await.unwrap();
    held(&a.invites).values_mut().for_each(|made| made.used = true);
    assert_eq!(c.join(&lost).await.unwrap(), "ana");

    let d = net.open("dan", ()).await;
    let late = invite(&a);
    stop(a, ra).await;
    refused(&d, &late, "did not answer").await;
    let (_a, _ra) = net.start("ana").await;
    net.moved(&_a);
    refused(&d, &late, "AgentMind was closed there").await;
    assert!(d.peers().await.unwrap().is_empty());
}

#[test]
fn an_invite_is_found_in_what_a_person_pastes() {
    let addr = EndpointAddr::from_parts(SecretKey::generate().public(), [TransportAddr::Ip("192.0.2.1:7777".parse().unwrap())]);
    // Every length, because base64 ends differently for each.
    for extra in ["", "a", "ab"] {
        let secret = random_id() + extra;
        let invite = write_invite(&addr, &secret).unwrap();
        let (start, end) = invite.split_at(100);
        for text in [
            invite.clone(),
            format!("  {invite}\r\n"),
            format!("{start}\n{end}"),
            format!("> {start}\n> {end}\n>\n> See you"),
            format!("Here is it:{invite} Paste it soon."),
            format!("agentmind join \"{invite}\""),
            format!("The agentmind-invite is **{invite}**, best, Ana"),
        ] {
            assert_eq!(read_invite(&text).unwrap(), (addr.clone(), secret.clone()), "{text}");
        }
        for at in [0, 40, 150, invite.len() - 11] {
            let mut wrong = invite.clone();
            wrong.replace_range(10 + at..11 + at, if &invite[10 + at..11 + at] == "x" { "y" } else { "x" });
            assert!(read_invite(&wrong).unwrap_err().to_string().contains("not complete, or it comes from another version"), "{at}");
        }
        assert!(read_invite(&invite[..invite.len() - 20]).unwrap_err().to_string().contains("not complete"));
    }
    for text in ["", "hello", "agentmind"] {
        assert!(read_invite(text).unwrap_err().to_string().contains("no invite in this text"));
    }
    assert!(read_invite(&INVITE_PREFIX.repeat(100_000)).is_err());
}

#[test]
fn a_name_can_be_seen() {
    for nothing in ["", " \t", "\u{200b}", "\u{202e}\u{feff}", "\u{200d}\u{200c} ", "\u{3164}"] {
        assert_eq!(clean_name(nothing), "Unnamed computer", "{nothing:?}");
        let store = Store::open(Path::new(":memory:")).unwrap();
        assert!(set_name(&store, nothing).is_err() && store.my_name().unwrap().is_none());
    }
    assert_eq!(clean_name(" An\u{200b}a's \u{202e}Mac\n"), "Ana's Mac");
    assert_eq!(clean_name("نامه\u{200c}ها"), "نامه\u{200c}ها");
}

/// Two computers that reach each other only through this: slow, and one packet in five is lost.
async fn slow_way(to: std::net::SocketAddr) -> std::net::SocketAddr {
    let front = Arc::new(tokio::net::UdpSocket::bind("[::1]:0").await.unwrap());
    let at = front.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut backs, mut count) = (HashMap::new(), 0u32);
        let mut lost = move || {
            count = count.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (count >> 16).is_multiple_of(5)
        };
        let mut packet = vec![0; 65536];
        loop {
            let Ok((size, from)) = front.recv_from(&mut packet).await else { continue };
            if let Entry::Vacant(place) = backs.entry(from) {
                let back = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
                place.insert(back.clone());
                let (front, mut n) = (front.clone(), from.port() as u32);
                tokio::spawn(async move {
                    let mut packet = vec![0; 65536];
                    while let Ok((size, _)) = back.recv_from(&mut packet).await {
                        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        if !(n >> 16).is_multiple_of(5) {
                            let (front, packet) = (front.clone(), packet[..size].to_vec());
                            tokio::spawn(async move { sleep(Duration::from_millis(150)).await; front.send_to(&packet, from).await });
                        }
                    }
                });
            }
            if !lost() {
                let (back, packet) = (backs[&from].clone(), packet[..size].to_vec());
                tokio::spawn(async move { sleep(Duration::from_millis(150)).await; back.send_to(&packet, to).await });
            }
        }
    });
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_invite_works_on_a_bad_connection() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let way = slow_way(a.bound().bound_sockets()[0]).await;
    let mut joining = JoinSet::new();
    for n in 0..8 {
        let (addr, secret) = read_invite(&invite(&a)).unwrap();
        let invite = write_invite(&EndpointAddr::from_parts(addr.id, [TransportAddr::Ip(way)]), &secret).unwrap();
        let team = net.quiet_at("::1", &format!("far {n}"), ());
        joining.spawn(async move {
            let begun = Instant::now();
            (team.join(&invite).await.map_err(|e| e.to_string()), begun.elapsed())
        });
    }
    let done = joining.join_all().await;
    println!("{done:?}");
    // About one in 400 does not even get through the first handshake in time. The person tries that one again.
    let joined = done.iter().filter(|(name, _)| name.as_deref() == Ok("ana")).count();
    assert!(joined >= 7 && a.peers().await.unwrap().len() >= joined, "{done:?}");
    let blames = |(name, _): &(Result<String, String>, _)| name.as_ref().is_err_and(|e| !e.contains("did not answer"));
    assert!(!done.iter().any(blames), "the invite is good: {done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_when_the_computer_that_made_it_can_answer_only_through_the_relay() {
    let (map, relay, _server) = iroh::test_utils::run_relay_server().await.unwrap();
    let net = Net::new();
    let [ana, ben] = ["ana", "ben"].map(|name| {
        let (dir, map) = (net.dir(name), map.clone());
        let network = move |port| {
            let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
            let builder = builder.clear_ip_transports().bind_addr(("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), port)).unwrap();
            (builder.ca_tls_config(CaTlsConfig::insecure_skip_verify()), RelayMode::Custom(map.clone()))
        };
        let store = Store::open(&dir.join("graph.db")).unwrap();
        Team::open(&dir, Arc::new(Mutex::new(store)), (), Arc::new(network))
    });
    let invite = ana.invite().await.unwrap();
    tokio::spawn(ana.clone().run());
    // What comes here goes on to ana. What she sends back is lost.
    let (way, to) = (tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap(), ana.bound().bound_sockets()[0]);
    let at = way.local_addr().unwrap();
    tokio::spawn(async move {
        let mut packet = vec![0; 65536];
        while let Ok((size, from)) = way.recv_from(&mut packet).await {
            if from != to {
                let _ = way.send_to(&packet[..size], to).await;
            }
        }
    });
    let (addr, secret) = read_invite(&invite).unwrap();
    let both = EndpointAddr::from_parts(addr.id, [TransportAddr::Ip(at), TransportAddr::Relay(relay)]);
    ben.join(&write_invite(&both, &secret).unwrap()).await.unwrap();
    assert!(knows(&ana, &ben.id()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn silent_strangers_do_not_keep_a_teammate_out() {
    let net = Net::new();
    let (a, _ra) = net.start("ana").await;
    let (b, eve) = (net.open("ben", ()).await, net.open("eve", ()).await);
    b.join(&invite(&a)).await.unwrap(); // From here on, ana listens to whoever wants to join.
    let _open = invite(&a);
    let mut silent = JoinSet::new();
    for _ in 0..40 {
        let (eve, to) = (eve.bound(), addr(&a));
        silent.spawn(async move {
            loop {
                if let Ok(conn) = eve.connect(to.clone(), JOIN).await {
                    conn.closed().await;
                }
                sleep(Duration::from_millis(20)).await;
            }
        });
    }
    sleep(Duration::from_secs(2)).await;
    for _ in 0..10 {
        let begun = Instant::now();
        b.live(&a.id()).await.unwrap();
        assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed()); // On a very busy computer too.
    }
}

async fn link(team: &Team, id: &str) -> Option<Link> {
    team.computers().await.unwrap().into_iter().find(|near| near.peer.id == id).map(|near| near.link)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_comes_back_at_another_address_by_itself() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    let online = async || link(&a, &to).await == Some(Link::Online) && link(&b, &at).await == Some(Link::Online);
    eventually("both to be online", online).await;

    // Everything ben had open is gone, and the lookup still has the old address.
    let old = addr(&b);
    let (endpoint, _file) = b.net.lock().await.take().unwrap();
    endpoint.close().await;
    drop(_file);
    eventually("ana to notice", async || link(&a, &to).await == Some(Link::Offline)).await;
    write(&a, "meanwhile", 2).await;
    b.tell();
    let begun = Instant::now();
    eventually("both to be online again", online).await;
    println!("back after {:?}", begun.elapsed());
    assert_ne!(addr(&b), old);
    eventually("ben to have what it missed", async || messages(&b, "meanwhile").await == 2).await;

    set_name(&held(&b.store), "Studio Mac").unwrap();
    b.tell();
    eventually("the new name", async || a.peers().await.unwrap()[0].name == "Studio Mac").await;
    // Before the removal, because ben hears of it at once.
    assert!(!held(&b.store).refused_by(&at).unwrap());
    a.remove(&to).await.unwrap();
    eventually("ben to see that it was removed", async || link(&b, &at).await == Some(Link::Removed)).await;
    assert!(held(&b.store).refused_by(&at).unwrap(), "the command line can say it too");
    b.join(&invite(&a)).await.unwrap();
    eventually("ben to be back", async || link(&b, &at).await == Some(Link::Online)).await;
    assert!(!held(&b.store).refused_by(&at).unwrap());
    assert_eq!(link(&a, &to).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_and_a_newer_version_both_say_to_update() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    b.join(&invite(&a)).await.unwrap();
    eventually("both to be online", async || {
        link(&a, &b.id()).await == Some(Link::Online) && link(&b, &a.id()).await == Some(Link::Online)
    })
    .await;
    let another = || ["join", "sync", "ask"].map(|part| format!("agentmind/{part}/99").into_bytes()).to_vec();
    a.bound().set_alpns(another());
    b.bound().set_alpns(another());
    for team in [&a, &b] {
        held(&team.open).drain(..).for_each(|(_, conn)| conn.upgrade().unwrap().close(VarInt::from_u32(0), b""));
    }
    for (team, other, name) in [(&a, b.id(), "ben"), (&b, a.id(), "ana")] {
        let update = Some(Link::Stopped(format!("{name} {OTHER_VERSION}")));
        eventually("the state to say so", async || link(team, &other).await == update).await;
    }
    let error = b.live(&a.id()).await.unwrap_err();
    assert_eq!(error.to_string(), format!("ana {OTHER_VERSION}"));
    assert!(matches!(error.downcast::<Cut>().unwrap().0, Link::Stopped(_)));
    assert!(b.join(&invite(&a)).await.unwrap_err().to_string().contains("another version"));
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
    let ask = Ask::FollowUp { request: "r1".into(), session: "s".into(), text: "slow".into(), choice: Choice::default() };
    send(&mut tx, &ask).await.unwrap();
    eventually("the follow-up to arrive", async || app.0.lock().unwrap().len() == 1).await;
    conn.close(VarInt::from_u32(0), b"");
    for _ in 0..2 {
        assert_eq!(cat.follow_up(&id, "r1", "s", "slow", &Choice::default()).await, Delivery::Done);
    }
    assert_eq!(*app.0.lock().unwrap(), ["cat to s: slow"]);

    assert_eq!(cat.live(&id).await.unwrap(), Live { modes: false, limits: Vec::new(), ..app.live() }, "a teammate chooses no mode, and hears nothing about the subscription");
    for _ in 0..2 {
        let started = cat.new_task(&id, "r2", "claude", "/work/shop", "add tests", &Choice::default()).await;
        assert_eq!(started.unwrap(), "new");
    }
    assert_eq!(app.0.lock().unwrap()[1..], ["cat started claude in /work/shop: add tests"]);
    let error = cat.new_task(&id, "r3", "claude", "/etc", "x", &Choice::default()).await.unwrap_err().to_string();
    assert!(error.contains("not available"), "{error}");
    assert_eq!(cat.follow_up(&id, "r4", "s", "fail", &Choice::default()).await, Delivery::Refused("ana: no such session".into()));
    let long = cat.follow_up(&id, "r5", "s", &"x".repeat(MAX_TEXT + 1), &Choice::default()).await;
    assert!(matches!(&long, Delivery::Refused(why) if why.contains("too long")), "{long:?}");
    assert!(matches!(cat.follow_up("someone", "r6", "s", "hi", &Choice::default()).await, Delivery::NotSent(_)));
    assert_eq!(app.0.lock().unwrap().len(), 2);

    // It lists only folders it named itself, and moves only what came from here.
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
    assert!(!older.lists_and_moves && older.goes_on.is_empty() && older.refuses.is_empty());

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
    let mut diffs = b.diffs(&id, "s", &Scope::Uncommitted, &["small.rs", "key.pem", "../../.ssh/id_rsa", "huge.rs"]).await.unwrap().into_iter();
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
    ] {
        assert!(error.to_string().contains(want), "{error}");
    }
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
    send(&mut tx, &Ask::Live { about: vec![] }).await.unwrap();
    receive::<Result<News, String>>(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await.unwrap().unwrap();

    let unused = invite(&a);
    a.remove(&x.id()).await.unwrap();
    timeout(Duration::from_secs(2), open.closed()).await.expect("the open connection must close at once");
    write(&a, "later", 3).await;
    write(&x, "planted", 3).await;
    assert!(x.sync_with(&a.id()).await.unwrap_err().to_string().contains("no longer knows this device"));
    assert!(x.follow_up(&a.id(), "r1", "s", "hi", &Choice::default()).await != Delivery::Done);
    assert!(x.new_task(&a.id(), "r2", "claude", "/work/shop", "hi", &Choice::default()).await.is_err());
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (0, 0));
    assert!(app.0.lock().unwrap().is_empty());
    assert!(x.join(&unused).await.is_err(), "an invite from before the removal must not work");
    assert!(a.join(&invite(&x)).await.unwrap_err().to_string().contains("was removed from the team"));

    let old = x.id();
    x.join(&invite(&a)).await.unwrap();
    assert!(x.id() != old && knows(&a, &x.id()).await && !knows(&a, &old).await, "it is a new device now");
    x.sync_with(&a.id()).await.unwrap();
    assert_eq!((messages(&x, "later").await, messages(&a, "planted").await), (3, 3));
    assert_eq!(x.follow_up(&a.id(), "r3", "s", "hi", &Choice::default()).await, Delivery::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_reaches_a_computer_that_was_offline() {
    let net = Net::new();
    let ((a, _ra), (b, rb)) = (net.start("ana").await, net.start("ben").await);
    let x = net.open("lost", ()).await;
    b.join(&invite(&a)).await.unwrap();
    x.join(&invite(&a)).await.unwrap();
    x.sync_with(&a.id()).await.unwrap();
    // Until then they would look like two teams.
    eventually("b to hear of the other one", async || knows(&b, &x.id()).await).await;
    x.join(&invite(&b)).await.unwrap();
    eventually("b to be in sync", async || !b.peers().await.unwrap()[0].synced_at.is_empty()).await;
    let (id, b_id) = (x.id(), b.id());
    x.sync_with(&b_id).await.unwrap();
    stop(b, rb).await;
    a.remove(&id).await.unwrap();

    // B is back and has not heard of it. The removed computer reaches B first.
    let app = App::default();
    let b = net.open("ben", app.clone()).await;
    assert!(knows(&b, &id).await);
    let running = tokio::spawn(b.clone().run());
    eventually("b to drop the removed device", async || !knows(&b, &id).await).await;
    assert!(x.sync_with(&b_id).await.unwrap_err().to_string().contains("no longer knows this device"));
    assert!(x.follow_up(&b_id, "r1", "s", "hi", &Choice::default()).await != Delivery::Done);
    // Nor does it get anywhere by naming one computer as the target while calling another.
    assert!(x.new_task(&a.id(), "r2", "claude", "/work/shop", "hi", &Choice::default()).await.is_err());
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
    assert!(!knows(&a, &x.id()).await && x.follow_up(&a.id(), "r", "s", "do this", &Choice::default()).await != Delivery::Done);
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
    eventually("ben to know the third device", async || knows(&b, &x.id()).await).await;
    // It removes ana at ben, in the way any member can, before ana's own removal gets there.
    x.sync_with(&b.id()).await.unwrap();
    let (conn, _) = x.connect(&b.id(), SYNC).await.unwrap();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &hello(&[], &[a.id()])).await.unwrap();
    eventually("ben to drop ana", async || !knows(&b, &a.id()).await).await;
    a.remove(&x.id()).await.unwrap();
    eventually("ana to be told what to do", async || link(&a, &b.id()).await == Some(Link::Removed)).await;

    a.join(&invite(&b)).await.unwrap();
    net.moved(&a);
    a.wake.send_replace(());
    eventually("ben to drop the stolen device", async || !knows(&b, &x.id()).await).await;
    assert!(knows(&b, &a.id()).await && knows(&a, &b.id()).await);
    // It cannot come back through what it says about others, nor through a member who has not heard yet.
    let gone = x.id();
    b.learn(&a.id(), hello(std::slice::from_ref(&gone), &[])).await.unwrap();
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
    assert_eq!(b.follow_up(&computer, "r", &there, "private plan", &Choice::default()).await, Delivery::Done);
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
    a.add_peer(e.id(), "eve".into(), addr(&e)).await.unwrap();
    sql(&a, "UPDATE computer SET held = (4 << 30) - 20000000".into()).await;
    let server = e.clone();
    tokio::spawn(async move {
        let conn = server.bound().accept().await.unwrap().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let _: Hello = receive(&mut rx, MAX_HELLO, MESSAGE_WAIT).await.unwrap();
        send(&mut tx, &"eve").await.unwrap();
        for i in 0u64.. {
            let row = |j| (format!("message:{i}.{j}"), Some(["user".into(), format!("{i}{j} ").repeat(3000), "2026-01-01".into()]), vec![]);
            let rows: Vec<Row> = (0..100).map(row).collect();
            if send(&mut tx, &(rows, 1i64, 9)).await.is_err() {
                return;
            }
        }
    });
    let error = timeout(Duration::from_secs(180), a.sync_with(&e.id())).await.unwrap().unwrap_err().to_string();
    assert!(error.contains("4 GB"), "{error}");
    let rows: i64 = a.db(|s| Ok(s.conn.query_row("SELECT count(*) FROM node", [], |r| r.get(0))?)).await.unwrap();
    assert!((100..5000).contains(&rows), "{rows}");
}

struct Slow(Arc<AtomicUsize>, Arc<AtomicUsize>);

impl Handler for Slow {
    fn changed_files(&self, _: &str, scope: &Scope) -> Result<Changed, String> {
        let now = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        self.1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(2));
        self.0.fetch_sub(1, Ordering::SeqCst);
        Ok(Changed { folder: PathBuf::new(), scope: scope.clone(), files: vec![] })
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
            receive::<Value>(&mut rx, MAX_ANSWER, MESSAGE_WAIT).await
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
        let began = Instant::now();
        a.peers().await.unwrap();
        worst = worst.max(began.elapsed());
        sleep(Duration::from_millis(100)).await;
    }
    println!("questions at the same moment: {}, slowest look at the database: {worst:?}", most.load(Ordering::SeqCst));
    assert!((1..=MAX_OPEN).contains(&most.load(Ordering::SeqCst)) && worst < Duration::from_secs(1), "{worst:?}");

    sql(&a, format!("WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < {MAX_REQUESTS})
        INSERT INTO request(peer, id) SELECT '{}', i FROM c", e.id())).await;
    let peer = a.peer(&e.id()).await.unwrap().unwrap();
    let ask = Ask::FollowUp { request: "new".into(), session: "s".into(), text: "hi".into(), choice: Choice::default() };
    assert!(a.carry_out(ask, peer).await.unwrap().unwrap_err().contains("too many requests"));
    assert!(e.id() != id);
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

    assert_eq!(cat.session_modes(&ana.id(), "plan").await.unwrap(), Modes { now: known(Agent::Claude, "plan"), all: offered(Agent::Claude), ..Modes::default() });
    assert_eq!(cat.task_modes(&ana.id(), "claude").await.unwrap().all, offered(Agent::Codex));
    assert!(cat.task_modes(&ana.id(), "codex").await.is_err() && dan.task_modes(&ana.id(), "claude").await.is_err());
    assert_eq!(cat.follow_up(&ana.id(), "r1", "s", "hi", &plan).await, Delivery::Done);
    cat.new_task(&ana.id(), "r2", "claude", "/work/shop", "hi", &plan).await.unwrap();
    assert_eq!(*got.0.lock().unwrap(), ["cat to s with plan: hi", "cat started claude in /work/shop with plan: hi"]);

    cat.permit(&ana.id(), "s", "p1", true).await.unwrap();
    assert_eq!((cat.live(&ana.id()).await.unwrap().limits.len(), dan.live(&ana.id()).await.unwrap().limits.len()), (1, 0));

    // A teammate is told of none, and nothing leaves with one. Nor may one allow what an agent asks.
    assert!(dan.permit(&ana.id(), "s", "p1", true).await.is_err());
    assert_eq!(dan.session_modes(&ana.id(), "plan").await.unwrap(), Modes::default());
    assert!(dan.ask::<Modes>(&ana.id(), &Ask::SessionModes { session: "plan".into() }).await.is_err(), "also when it asks all the same");
    assert!(matches!(dan.follow_up(&ana.id(), "r3", "s", "hi", &plan).await, Delivery::Refused(why) if why.starts_with("ana takes no mode from this device")));
    assert!(dan.new_task(&ana.id(), "r4", "claude", "/work/shop", "hi", &plan).await.unwrap_err().to_string().contains("My device"));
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
    fn new_task(&self, agent: &str, folder: &str, text: &str, choice: &Choice, sender: &Peer) -> Result<String, String> {
        self.0.new_task(agent, folder, text, choice, sender)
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
    fn permit(&self, session: &str, id: &str, yes: bool) -> Result<(), String> {
        if (session, id, yes) == ("s", "p1", true) { Ok(()) } else { Err("another question".into()) }
    }
    fn stop(&self, session: &str, turn: &str) -> Result<(), String> {
        if turn == "t1" && session == "s" { Ok(()) } else { Err(format!("no {turn} in {session}")) }
    }
    fn live(&self) -> Live {
        Live { chooses: self.1, switches: self.1, ..self.0.live() }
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
    let (ana, ben) = (net.open("ana", Models(new.clone(), true)).await, net.open("ben", Models(old.clone(), false)).await);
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
    assert_eq!(why, "ben has an older AgentMind that cannot use the chosen model or effort. Update it there, or start the task without choosing.");
    assert!(old.0.lock().unwrap().is_empty(), "nothing started");
    start(&ben, "r3", &Choice::default()).await.unwrap();
    assert_eq!(*old.0.lock().unwrap(), ["cat started claude in /work/shop: hi"]);

    // The same with a follow-up.
    assert_eq!(cat.session_models(&ana.id(), "s").await.unwrap()[0].name, "Opus for s");
    assert!(cat.session_models(&ben.id(), "s").await.unwrap_err().to_string().contains("older AgentMind"));
    assert_eq!(cat.follow_up(&ana.id(), "f1", "s", "hi", &opus).await, Delivery::Done);
    assert!(matches!(cat.follow_up(&ben.id(), "f2", "s", "hi", &opus).await, Delivery::Refused(why) if why.starts_with("ben has an older AgentMind")));
    let odd = Choice { model: Some("a b".into()), ..Choice::default() };
    assert!(matches!(cat.follow_up(&ana.id(), "f3", "s", "hi", &odd).await, Delivery::Refused(_)));
    assert_eq!((new.0.lock().unwrap().pop().unwrap().as_str(), old.0.lock().unwrap().len()), ("cat to s with opus: hi", 1));

    // A teammate that does not look at it first. This computer does.
    let odd = Choice { model: Some("--dangerous".into()), ..Choice::default() };
    assert_eq!(start(&ana, "r4", &odd).await.unwrap_err(), "That is not the name of a model.");
    let ask = Ask::NewTask { request: "r5".into(), agent: "claude".into(), folder: "/work/shop".into(), text: "hi".into(), choice: odd };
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
    assert!(matches!(serde_json::from_str(follow_up).unwrap(), Ask::FollowUp { choice, .. } if choice == Choice::default()));
    let live: Live = serde_json::from_str(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert!(!live.chooses && !live.switches);
}

/// Starts tasks as slowly as Claude Code can, and fails to say what its sessions do when told to.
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
    let (id, other) = (a.id(), b.id());
    eventually("both to be online", async || link(&b, &id).await == Some(Link::Online) && link(&a, &other).await == Some(Link::Online)).await;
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
    // Ana's computer stops while the follow-up is being queued.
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

/// The command line can do this beside a running engine.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_by_another_process_ends_open_invites() {
    let net = Net::new();
    let ((a, _ra), (b, _rb), (c, _rc)) = (net.start("ana").await, net.start("ben").await, net.start("cat").await);
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    eventually("ben to be online", async || link(&b, &at).await == Some(Link::Online)).await;
    let open = invite(&a);
    let mut beside = Store::open(&net.dir("ana").join("graph.db")).unwrap();
    beside.update_team(&[], &[b.id()]).unwrap();
    let begun = Instant::now();
    eventually("ben to be shut out", async || link(&b, &at).await == Some(Link::Removed)).await;
    assert!(begun.elapsed() < Duration::from_secs(3) && link(&a, &to).await.is_none(), "{:?}", begun.elapsed());
    assert_eq!(a.invited(&open).await.unwrap(), Invited::Ended);
    assert!(b.live(&a.id()).await.is_err());
    assert!(b.join(&open).await.is_err() && c.join(&open).await.is_err());
    // One made after the removal goes on, also when this program notices only now that somebody was removed.
    let (after, x) = (invite(&a), SecretKey::generate().public().to_string());
    beside.update_team(std::slice::from_ref(&x), &[]).unwrap();
    a.remove(&x).await.unwrap();
    assert_eq!(a.invited(&after).await.unwrap(), Invited::Ended);
    let after = invite(&a);
    beside.set_meta("made up", "x").unwrap();
    sleep(Duration::from_millis(2500)).await;
    assert_eq!(a.invited(&after).await.unwrap(), Invited::Waiting);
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

/// Notes what a teammate says became of two follow-ups.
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
        let fates = vec![("other", Fate::Sent), ("mine", Fate::Failed(why)), ("mine", Fate::Sent), ("mine", Fate::Gone), ("sent", Fate::Sent)];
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
    assert!(why.starts_with("eve: ") && !why.contains("hunter2") && !why.contains('\n') && why.chars().count() == MAX_WHY + 5, "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_works_when_all_places_are_full() {
    let net = Net::new();
    let ((a, _ra), (b, _rb)) = (net.start("ana").await, net.start("ben").await);
    for team in [&a, &b] {
        let full = "WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) INSERT INTO computer(id, removed) SELECT 'made up ' || i, 1 FROM n";
        sql(team, full.into()).await;
    }
    b.join(&invite(&a)).await.unwrap();
    let (at, to) = (a.id(), b.id());
    eventually("both to be online", async || link(&b, &at).await == Some(Link::Online) && link(&a, &to).await == Some(Link::Online)).await;
}

/// Tells what one agent does, as often as the test says.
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
        Ok(Some(agentmind::steps::Output { asked: format!("{id} {step}"), text: Some("password=zebrafish1".into()), cut: 3 }))
    }
    fn work(&self, _: &str, from: &str) -> Result<Vec<Work>, String> {
        Ok(vec![Work { message: from.into(), worked: true, ..Work::default() }])
    }
    fn answer(&self, session: &str, question: &str) -> Result<String, String> {
        if session == "s" { Ok(format!("password=zebrafish1 {question}")) } else { Err("It is out of credit.".into()) }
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

    // What goes over the network.
    let (conn, _) = c.connect(&a.id(), ASK).await.unwrap();
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    send(&mut tx, &Ask::Follow { id: "session:s".into() }).await.unwrap();
    let mut next = async |limit| receive::<Result<(usize, Picture), String>>(&mut rx, MAX_ANSWER, limit).await.map(|next| next.unwrap());
    let (same, live) = next(MESSAGE_WAIT).await.unwrap();
    assert_eq!((same, live.steps.len(), live.steps[0].step.text.as_str()), (0, 1, "ls password=[secret removed: password]"));
    does(&["ls password=zebrafish1", "make"]);
    let (same, live) = next(MESSAGE_WAIT).await.unwrap();
    assert_eq!((same, live.steps.len(), live.steps[0].step.text.as_str()), (1, 1, "make"));
    let asks = agentmind::live::Permission { id: "p1".into(), open: true, question: false, kind: agentmind::steps::Kind::Ran, about: "make".into(), text: "make".into() };
    agent.send_modify(|live| live.permission = Some(asks));
    let asked = next(MESSAGE_WAIT).await.unwrap().1.permission.unwrap();
    assert_eq!((asked.text.as_str(), asked.open), ("make", false), "a teammate sees it and cannot answer");
    assert!(next(Duration::from_secs(1)).await.is_err(), "nothing changed");
    conn.close(0u32.into(), b"");
    eventually("nobody reads for one who left", async || agent.receiver_count() == 0).await;

    // The caller puts it together again.
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let (caller, ana) = (c.clone(), a.id());
    let page = tokio::spawn(async move { caller.follow_page(&ana, "session:s", |live| tell.send(live.steps.len()).unwrap_or_default()).await.map_err(|e| e.to_string()) });
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(2));
    does(&["ls password=zebrafish1", "make", "make test"]);
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(3));
    does(&["cat"]);
    assert_eq!(timeout(MESSAGE_WAIT, told.recv()).await.unwrap(), Some(1));

    let why = c.follow_page(&a.id(), "session:other", |_| ()).await.unwrap_err().to_string();
    assert!(why.contains("not on this device"), "{why}");
    assert_eq!(c.steps(&a.id(), "message:s/1").await.unwrap().unwrap()[0].text, "ls password=[secret removed: password]");
    assert!(c.steps(&a.id(), "message:s/2").await.unwrap().is_none());
    assert_eq!(c.work(&a.id(), "session:s", "message:s/1").await.unwrap()[0].message, "message:s/1");
    let output = c.output(&a.id(), "session:s", "t1").await.unwrap().unwrap();
    assert_eq!((output.asked.as_str(), output.text.as_deref(), output.cut), ("session:s t1", Some("password=[secret removed: password]"), 3));
    assert!(c.steps(&a.id(), &"x".repeat(MAX_ANSWER / 1000)).await.unwrap_err().to_string().contains("not valid"));
    let older = serde_json::from_str::<Live>(r#"{"sessions":[],"folders":[],"agents":[]}"#).unwrap();
    assert!(!older.tells_steps && !older.answers);
    assert_eq!(c.ask_session(&a.id(), "s", "Why?").await.unwrap(), "password=[secret removed: password] Why?");
    assert_eq!(c.ask_session(&a.id(), "t", "Why?").await.unwrap_err().to_string(), "ana: It is out of credit.");
    assert!(c.ask_session(&a.id(), "s", &"x".repeat(MAX_TEXT + 1)).await.unwrap_err().to_string().contains("not valid"));

    a.remove(&c.id()).await.unwrap();
    assert!(timeout(Duration::from_secs(5), page).await.expect("a removal ends it at once").unwrap().is_err());
    eventually("nobody reads for one who was removed", async || agent.receiver_count() == 0).await;
    assert!(c.steps(&a.id(), "message:s/1").await.is_err());
}
