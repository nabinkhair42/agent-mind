//! Whole engines that connect, lose each other and come back by themselves. Nothing leaves this computer.
//! To see how long each step takes: `cargo test -p agentmind-engine --test connect -- --nocapture`
#![cfg(unix)]

use agentmind_engine::app::{App, HERE, Invited, Link, Reach};
use agentmind_engine::graph::Place;
use agentmind_engine::{Folders, Network};
use iroh::address_lookup::{AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, MemoryLookup};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMap, RelayMode, RelayUrl};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Between this computer's own programs, without any server that knows where the others are.
fn direct() -> Network {
    Arc::new(|port| {
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).portmapper_config(PortmapperConfig::Disabled);
        builder.clear_ip_transports().bind_addr(("127.0.0.1", port)).unwrap()
    })
}

/// Looks nothing up, and keeps the endpoint so that the test can move it to another network.
#[derive(Clone, Default, Debug)]
struct Handle(Arc<Mutex<Option<Endpoint>>>);

impl AddressLookupBuilder for Handle {
    fn into_address_lookup(self, endpoint: &Endpoint) -> Result<impl AddressLookup, AddressLookupBuilderError> {
        *self.0.lock().unwrap() = Some(endpoint.clone());
        Ok(MemoryLookup::new())
    }
}

/// Only through a relay, like two computers whose networks let nothing in.
fn relayed(relay: &RelayMap, handle: &Handle) -> Network {
    let (relay, handle) = (relay.clone(), handle.clone());
    Arc::new(move |_| {
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Custom(relay.clone())).portmapper_config(PortmapperConfig::Disabled);
        builder.clear_ip_transports().ca_tls_config(CaTlsConfig::insecure_skip_verify()).address_lookup(handle.clone())
    })
}

fn session(n: u8) -> String {
    format!("{n}{n}{n}{n}{n}{n}{n}{n}-1111-1111-1111-111111111111")
}

/// Adds a session as Claude Code would.
fn work(folders: &Folders, n: u8, messages: usize) {
    let project = folders.claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    let row = |i| format!(r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"/made/up","message":{{"content":"made up {i} {}"}}}}"#, "words ".repeat(40)) + "\n";
    fs::write(project.join(format!("{}.jsonl", session(n))), (0..messages).map(row).collect::<String>()).unwrap();
}

struct Computer {
    app: App,
    folders: Folders,
}

fn open(root: &Path, name: &str, network: &Network) -> Computer {
    let folder = |part: &str| root.join(name).join(part);
    let folders = Folders {
        data: folder("data"),
        claude: folder("claude"),
        codex: folder("codex"),
        opencode: folder("opencode"),
        opencode_state: folder("opencode-state"),
        copilot: folder("copilot"),
        gemini: folder("gemini"),
        vscode: folder("vscode"),
    };
    fs::create_dir_all(&folders.data).unwrap();
    let app = App::open_on(folders.clone(), network.clone()).unwrap();
    app.start(|| {});
    Computer { app, folders }
}

impl Computer {
    /// How it stands with the only other computer.
    fn link(&self) -> Option<Link> {
        let other = self.app.computers().into_iter().find(|c| c.id != HERE)?;
        Some(self.app.link(&other.id))
    }

    fn sees(&self, n: u8, messages: usize) -> bool {
        let there = |s: &&str| s.contains('@') && s.ends_with(&session(n));
        let all = self.app.overview().unwrap().sessions;
        let Some(id) = all.iter().map(|s| s.id.as_str()).find(there) else { return false };
        messages == 0 || self.app.messages(id, Place::Latest).unwrap().messages.last().is_some_and(|m| m.body.starts_with(&format!("made up {} ", messages - 1)))
    }
}

fn until(what: &str, limit: u64, right: impl Fn() -> bool) {
    let begun = Instant::now();
    while !right() {
        assert!(begun.elapsed() < Duration::from_secs(limit), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{:>8.2} s  {what}", begun.elapsed().as_secs_f32());
}

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let begun = Instant::now();
    let done = work();
    println!("{:>8.2} s  {what}", begun.elapsed().as_secs_f32());
    done
}

// One test, because it changes this process's environment.
#[test]
fn computers_connect_and_come_back_by_themselves() {
    let root = std::env::temp_dir().join(format!("agentmind-connect-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    // SAFETY: this is the only test in this program that runs, and no thread is running yet.
    unsafe {
        // No agent can be found.
        std::env::set_var("PATH", &root);
        std::env::set_var("SHELL", root.join("none"));
    }
    on_the_same_network(&root.join("direct"));
    through_a_relay(&root.join("relay"));
    asleep(&root.join("sleep"));
    fs::remove_dir_all(root).unwrap();
}

fn on_the_same_network(root: &Path) {
    println!("On the same network, without any server:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    ana.app.set_name("Ana").unwrap();
    ben.app.set_name("Ben").unwrap();
    work(&ana.folders, 1, 3);
    work(&ben.folders, 2, 20_000);
    until("the history of 20,000 messages is read", 120, || ben.app.search("19999").is_ok_and(|hits| !hits.is_empty()));
    assert_eq!((ana.app.reach(), ana.link()), (Reach::Off, None));

    let invite = timed("invite, waiting in vain for a relay", || ana.app.invite().unwrap());
    assert_eq!(ana.app.reach(), Reach::Nearby);
    let pasted = format!("Hi! Paste this:\n> {}\n> {}\nAna", &invite[..90], &invite[90..]);
    let begun = Instant::now();
    assert_eq!(timed("join", || ben.app.join(&pasted).unwrap()), "Ana");
    assert_eq!(ben.app.computers()[1].name, "Ana", "it is there when the call returns");
    until("the other side shows it", 5, || ana.app.computers().get(1).is_some_and(|c| c.name == "Ben"));
    assert_eq!(ana.app.invited(&invite).unwrap(), Invited::Used);
    until("a session of 3 messages is there", 10, || ben.sees(1, 3));
    let seen = Mutex::new(Vec::new());
    until("20,000 messages are there", 120, || {
        if let Some(Link::FirstSync(percent)) = ana.link() {
            seen.lock().unwrap().push(percent);
        }
        ana.link() == Some(Link::Online)
    });
    println!("{:>8.2} s  in all since pasting the invite", begun.elapsed().as_secs_f32());
    let seen = seen.into_inner().unwrap();
    assert!(seen.is_sorted() && seen.iter().any(|percent| (1..100).contains(percent)), "{seen:?}");
    assert!(ana.sees(2, 20_000) && !ana.app.computers()[1].synced_at.is_empty());
    until("both are online", 10, || ben.link() == Some(Link::Online));

    work(&ana.folders, 3, 1);
    until("a new session shows on the other computer", 15, || ben.sees(3, 1));
    ben.app.set_name("Ben's PC").unwrap();
    until("a new name shows on the other computer", 5, || ana.app.computers()[1].name == "Ben's PC");

    let id = ben.app.computers()[1].id.clone();
    timed("close", || drop(ben));
    until("the other side shows it offline", 5, || ana.link() == Some(Link::Offline));
    assert_eq!(ana.app.computers()[1].problem.as_deref(), Some("Ben's PC is offline. Try again when AgentMind is open there."));
    ana.app.set_name("Ana's Mac").unwrap();
    work(&ana.folders, 4, 1);
    until("the new session is read", 10, || ana.app.overview().unwrap().sessions.iter().any(|s| s.id.ends_with(&session(4))));
    let ben = open(root, "ben", &network);
    until("back after a restart: both are online", 10, || ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online));
    until("the name from meanwhile", 5, || ben.app.computers()[1].name == "Ana's Mac");
    until("the session from meanwhile", 5, || ben.sees(4, 1));

    let spare = ana.app.invite().unwrap();
    assert_eq!(ben.app.join(&spare).unwrap_err(), "Ana's Mac is already in your team. The invite can still be used for another computer.");
    assert_eq!(ana.app.cancel_invite(&spare).unwrap(), Invited::Ended);
    let ben_id = ana.app.computers()[1].id.clone();
    ana.app.remove(&ben_id).unwrap();
    assert_eq!(ana.app.computers().len(), 1);
    until("a removed computer sees that it was removed", 5, || ben.app.link(&id) == Link::Removed);
    assert!(ben.sees(1, 3) && ana.sees(2, 0), "both keep what they have");
    assert!(ana.app.join(&ben.app.invite().unwrap()).unwrap_err().contains("was removed from the team"));
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("a new invite lets it in again", 10, || ana.link().is_some_and(|link| link.online()) && ben.link().is_some_and(|link| link.online()));
}

fn through_a_relay(root: &Path) {
    println!("Through a relay only:");
    let servers = tokio::runtime::Runtime::new().unwrap();
    let ((map, first, _first), (other_map, second, _second)) = servers.block_on(async {
        (iroh::test_utils::run_relay_server().await.unwrap(), iroh::test_utils::run_relay_server().await.unwrap())
    });
    let (at_ana, at_ben) = (Handle::default(), Handle::default());
    let (ana, ben) = (open(root, "ana", &relayed(&map, &at_ana)), open(root, "ben", &relayed(&map, &at_ben)));
    work(&ana.folders, 1, 3);
    work(&ben.folders, 2, 2_000);
    until("the history of 2,000 messages is read", 60, || ben.app.search("1999").is_ok_and(|hits| !hits.is_empty()));
    let invite = timed("invite", || ana.app.invite().unwrap());
    assert_eq!(ana.app.reach(), Reach::Everywhere);
    timed("join", || ben.app.join(&invite).unwrap());
    until("the sessions of both are there", 30, || ben.sees(1, 3) && ana.sees(2, 2_000));
    until("both are online", 10, || ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online));

    // Ben goes to another network, which uses another relay. Nobody tells ana.
    let moved: RelayUrl = second;
    let endpoint = at_ben.0.lock().unwrap().clone().unwrap();
    let begun = Instant::now();
    servers.block_on(async {
        endpoint.insert_relay(moved.clone(), other_map.get(&moved).unwrap()).await;
        endpoint.remove_relay(&first).await;
    });
    until("the computer is at another relay", 60, || endpoint.addr().relay_urls().any(|url| *url == moved));
    work(&ana.folders, 3, 1);
    until("a new session arrives there", 60, || ben.sees(3, 1));
    until("both are online", 30, || ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online));
    println!("{:>8.2} s  in all since it moved", begun.elapsed().as_secs_f32());
    drop(at_ana);
}

/// Stopping a whole program is like a computer that sleeps: it says nothing before, and its clock jumps after.
fn asleep(root: &Path) {
    println!("Asleep:");
    let ana = open(root, "ana", &direct());
    let mut sleeper = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_computer_in_a_program_of_its_own", "--ignored", "--nocapture"])
        .env("AGENTMIND_TEST_ROOT", root)
        .env("AGENTMIND_TEST_INVITE", ana.app.invite().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(sleeper.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("joined")));
    until("both are online", 20, || ana.link() == Some(Link::Online));
    let signal = |name: &str| assert!(Command::new("/bin/kill").args([name, &sleeper.id().to_string()]).status().unwrap().success());
    signal("-STOP");
    until("a computer that fell asleep shows offline", 40, || ana.link() == Some(Link::Offline));
    work(&ana.folders, 1, 1);
    std::thread::sleep(Duration::from_secs(12));
    signal("-CONT");
    until("back after it woke up", 15, || ana.link() == Some(Link::Online));
    timed("the session from meanwhile", || assert!(lines.any(|line| line.unwrap().contains("has the session"))));
    drop(sleeper.stdin.take());
    assert!(sleeper.wait().unwrap().success());
}

#[test]
#[ignore = "the other test starts it"]
fn a_computer_in_a_program_of_its_own() {
    let Some(root) = std::env::var_os("AGENTMIND_TEST_ROOT").map(PathBuf::from) else { return };
    let ben = open(&root, "ben", &direct());
    ben.app.join(&std::env::var("AGENTMIND_TEST_INVITE").unwrap()).unwrap();
    println!("joined");
    while !ben.sees(1, 1) {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("has the session");
    std::io::stdin().read_line(&mut String::new()).unwrap();
}
