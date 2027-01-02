//! Whole engines that connect, lose each other and come back by themselves. Nothing leaves this computer.
//! To see how long each step takes: `cargo test -p agentmind-engine --test connect -- --nocapture`

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

mod files;
mod follow_ups;
mod own_device;
#[cfg(unix)]
mod terminal;

use agentmind_engine::app::{App, Choice, Compare, HERE, Invited, Link, Overview, Reach, Way, only_nearby};
use agentmind_engine::graph::Place;
use agentmind_engine::{Folders, Network, Shared};
use files::{files_change, files_cross, files_open};
use follow_ups::follow_ups_wait;
use iroh::address_lookup::{AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, MemoryLookup};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMap, RelayMode, RelayUrl};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn direct() -> Network {
    Arc::new(|port| {
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        (builder.clear_ip_transports().bind_addr(("127.0.0.1", port)).unwrap(), RelayMode::Disabled)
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
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        let builder = builder.clear_ip_transports().ca_tls_config(CaTlsConfig::insecure_skip_verify());
        (builder.address_lookup(handle.clone()), RelayMode::Custom(relay.clone()))
    })
}

const NO_CREDIT: &str = r#"{"type":"assistant","timestamp":"2026-01-02T03:04:06Z","cwd":"/made/up","isApiErrorMessage":true,"error":"billing_error","message":{"model":"<synthetic>","content":[]}}
"#;

fn session(n: u8) -> String {
    format!("{n}{n}{n}{n}{n}{n}{n}{n}-1111-1111-1111-111111111111")
}

/// Adds a session as Claude Code would. It has no credit, which new words do not change, so its agent, which is not here, is
/// not asked to go on.
fn work(claude: &Path, n: u8, messages: usize) {
    work_in(claude, n, messages, "/made/up");
}

fn work_in(claude: &Path, n: u8, messages: usize, folder: &str) {
    let project = claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    let row = |i| {
        format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"{folder}","message":{{"content":"made up {i} {}"}}}}"#,
            "words ".repeat(40)
        ) + "\n"
    };
    fs::write(project.join(format!("{}.jsonl", session(n))), (0..messages).map(row).collect::<String>() + NO_CREDIT)
        .unwrap();
}

struct Computer {
    app: App,
    folders: Folders,
}

fn open(root: &Path, name: &str, network: &Network) -> Computer {
    let folder = |part: &str| root.join(name).join(part);
    let folders = Folders {
        data: folder("data"),
        home: folder("home"),
        claude: folder("claude"),
        codex: folder("codex"),
        opencode: folder("opencode"),
        opencode_state: folder("opencode-state"),
        copilot: folder("copilot"),
        gemini: folder("gemini"),
        kiro: folder("kiro"),
        cursor: folder("cursor"),
        grok: folder("grok"),
        cline: folder("cline"),
        cursor_editor: folder("cursor-editor"),
        vscode: folder("vscode"),
        documents: folder("documents"),
    };
    fs::create_dir_all(&folders.data).unwrap();
    // As the person does in the question at the first start: every agent may be read.
    let (all, graph) = (agentmind_engine::graph::Agent::ALL, agentmind::store::Store::open(&folders.graph()).unwrap());
    agentmind_engine::import::answer(&graph.conn, &all, &all).unwrap();
    let app = App::open_on(folders.clone(), network.clone()).unwrap();
    app.start(|| {});
    Computer { app, folders }
}

impl Computer {
    /// Team sync starts in the background after `open`, and on a slow computer later than the app waits for it. Until
    /// then nothing is sent.
    fn join(&self, invite: &str) -> Result<String, String> {
        let joined = once_it_runs(|| self.app.join(invite))?;
        self.mine();
        Ok(joined)
    }

    /// As a person does for their own computers: each one that this one knows gets everything (ADR 0055).
    fn mine(&self) {
        until("it knows the other one", 10, || self.app.computers().len() > 1);
        for other in self.app.computers().into_iter().filter(|c| c.id != HERE) {
            self.app.share(&other.id, &Shared::Everything).unwrap();
        }
    }

    fn invite(&self) -> Result<String, String> {
        once_it_runs(|| self.app.invite())
    }

    fn link(&self) -> Option<Link> {
        let other = self.app.computers().into_iter().find(|c| c.id != HERE)?;
        Some(self.app.link(&other.id))
    }

    fn lists(&self, n: u8) -> [bool; 2] {
        let there = |id: &str| id.contains('@') && id.ends_with(&session(n));
        [
            self.app.overview().unwrap().sessions.iter().any(|s| there(&s.id)),
            self.app.search("made up").unwrap().iter().any(|found| there(&found.session)),
        ]
    }

    fn sees(&self, n: u8, messages: usize) -> bool {
        let there = |s: &&str| s.contains('@') && s.ends_with(&session(n));
        let Overview { sessions, apart, .. } = self.app.overview().unwrap();
        let all = [sessions, apart].concat();
        let Some(id) = all.iter().map(|s| s.id.as_str()).find(there) else { return false };
        messages == 0
            || self
                .app
                .messages(id, Place::Latest)
                .unwrap()
                .messages
                .last()
                .is_some_and(|m| m.body.starts_with(&format!("made up {} ", messages - 1)))
    }
}

impl Computer {
    /// Of a session here or, with `far`, on the other computer: the words, how far they got, and why they failed.
    fn queue(&self, n: u8, far: bool) -> Vec<(String, Option<Way>, Option<String>)> {
        let id = if far { format!("session:@1/{}", session(n)) } else { format!("session:{}", session(n)) };
        self.app.detail(&id).unwrap().queue.into_iter().map(|f| (f.text, f.to.map(|(_, way)| way), f.failed)).collect()
    }

    fn send(&self, n: u8, text: &str) {
        self.app.send(&format!("session:@1/{}", session(n)), text, &Choice::default()).unwrap();
    }
}

fn row(text: &str, way: Option<Way>) -> (String, Option<Way>, Option<String>) {
    (text.into(), way, None)
}

fn once_it_runs<T>(ask: impl Fn() -> Result<T, String>) -> Result<T, String> {
    let begun = Instant::now();
    loop {
        match ask() {
            Err(why) if why.starts_with("Team sync is not running") && begun.elapsed() < Duration::from_secs(60) => {}
            done => return done,
        }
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
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        std::env::set_var("PATH", &root);
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "AGENTMIND_HOME",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "COPILOT_HOME",
            "KIRO_HOME",
            "GROK_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            std::env::set_var(var, root.join("home"));
        }
        std::env::remove_var("CODEX_INSTALL_DIR");
        std::env::set_var("SHELL", root.join("none"));
    }
    on_the_same_network(&root.join("direct"));
    through_a_relay(&root.join("relay"));
    a_slow_relay(&root.join("slow"));
    #[cfg(unix)] // Windows has no signal that stops a program for a while.
    asleep(&root.join("sleep"));
    a_broken_connection(&root.join("broken"));
    follow_ups_wait(&root.join("waiting"));
    files_cross(&root.join("files"));
    files_open(&root.join("open"));
    files_change(&root.join("change"));
    own_device::its_words_join_the_running_turn(&root.join("own"));
    own_device::a_session_is_led_and_deleted_from_the_other_device(&root.join("deeds"));
    own_device::a_choice_is_the_same_on_both(&root.join("choice"));
    own_device::what_runs_behind_is_shown_and_ended(&root.join("behind"));
    #[cfg(unix)] // The shell of the test is `sh`.
    terminal::a_shell_on_the_other_device(&root.join("terminal"));
    own_device::the_wish_list_is_the_same_on_both(&root.join("wishes"));
    own_device::what_was_imported_is_removed_on_both(&root.join("removed"));
    fs::remove_dir_all(root).unwrap();
}

fn on_the_same_network(root: &Path) {
    println!("On the same network, without any server:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    ana.app.set_name("Ana").unwrap();
    ben.app.set_name("Ben").unwrap();
    work(&ana.folders.claude, 1, 3);
    work(&ben.folders.claude, 2, 20_000);
    until("the history of 20,000 messages is read", 120, || ben.app.search("19999").is_ok_and(|hits| !hits.is_empty()));
    assert_eq!((ana.app.reach(), ana.link()), (Reach::Off, None));

    let invite = timed("invite, where there is no relay", || ana.invite().unwrap());
    assert_eq!(ana.app.reach(), Reach::Nearby);
    assert!(only_nearby(&invite).unwrap().contains("only works on this network"));
    let pasted = format!("Hi! Paste this:\n> {}\n> {}\nAna", &invite[..90], &invite[90..]);
    let begun = Instant::now();
    assert_eq!(timed("join", || ben.join(&pasted).unwrap()), "Ana");
    assert_eq!(ben.app.computers()[1].name, "Ana", "it is there when the call returns");
    until("the other side shows it", 5, || ana.app.computers().get(1).is_some_and(|c| c.name == "Ben"));
    ana.mine();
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

    work(&ana.folders.claude, 3, 1);
    until("a new session shows on the other computer", 5, || ben.sees(3, 1));
    ben.app.set_name("Ben's PC").unwrap();
    until("a new name shows on the other computer", 5, || ana.app.computers()[1].name == "Ben's PC");

    let id = ben.app.computers()[1].id.clone();
    timed("close", || drop(ben));
    until("the other side shows it offline", 5, || ana.link() == Some(Link::Offline));
    let there = ana.app.computers().remove(1);
    assert!(!there.online);
    assert_eq!(
        ana.app.link(&there.id).problem(&there.name).unwrap(),
        "Ben's PC is offline. Try again when AgentMind is open there."
    );
    ana.app.set_name("Ana's Mac").unwrap();
    work(&ana.folders.claude, 4, 1);
    until("the new session is read", 10, || {
        ana.app.overview().unwrap().sessions.iter().any(|s| s.id.ends_with(&session(4)))
    });
    let ben = open(root, "ben", &network);
    until("back after a restart: both are online", 10, || {
        ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online)
    });
    until("the name from meanwhile", 5, || ben.app.computers()[1].name == "Ana's Mac");
    until("the session from meanwhile", 5, || ben.sees(4, 1));

    let spare = ana.invite().unwrap();
    assert_eq!(
        ben.join(&spare).unwrap_err(),
        "Ana's Mac is already in your team. The invite can still be used for another device."
    );
    assert_eq!(ana.app.cancel_invite(&spare).unwrap(), Invited::Member, "nobody new came with it");
    let ben_id = ana.app.computers()[1].id.clone();
    ana.app.remove(&ben_id).unwrap();
    assert_eq!(ana.app.computers().len(), 1);
    assert_eq!(ana.lists(2), [false; 2], "its sessions leave the lists when the call returns");
    until("a removed computer sees that it was removed", 5, || ben.app.link(&id) == Link::Removed);
    until("the sessions leave its lists too", 5, || ben.lists(1) == [false; 2]);
    assert!(ben.sees(1, 3) && ana.sees(2, 0), "both keep what they have");
    assert!(ana.join(&ben.invite().unwrap()).unwrap_err().contains("was removed from the team"));
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("a new invite lets it in again", 10, || {
        ana.link().is_some_and(|link| link.online()) && ben.link().is_some_and(|link| link.online())
    });
}

fn through_a_relay(root: &Path) {
    println!("Through a relay only:");
    let servers = tokio::runtime::Runtime::new().unwrap();
    let ((map, first, _first), (other_map, second, _second)) = servers.block_on(async {
        (iroh::test_utils::run_relay_server().await.unwrap(), iroh::test_utils::run_relay_server().await.unwrap())
    });
    let (at_ana, at_ben) = (Handle::default(), Handle::default());
    let (ana, ben) = (open(root, "ana", &relayed(&map, &at_ana)), open(root, "ben", &relayed(&map, &at_ben)));
    work(&ana.folders.claude, 1, 3);
    work(&ben.folders.claude, 2, 2_000);
    until("the history of 2,000 messages is read", 60, || ben.app.search("1999").is_ok_and(|hits| !hits.is_empty()));
    let invite = timed("invite", || ana.invite().unwrap());
    assert_eq!(ana.app.reach(), Reach::Everywhere);
    timed("join", || ben.join(&invite).unwrap());
    ana.mine();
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
    work(&ana.folders.claude, 3, 1);
    until("a new session arrives there", 60, || ben.sees(3, 1));
    until("both are online", 30, || ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online));
    println!("{:>8.2} s  in all since it moved", begun.elapsed().as_secs_f32());
    drop(at_ana);
}

fn why_not(computer: &Computer, session: &str) -> String {
    let Overview { sessions, apart, .. } = computer.app.overview().unwrap();
    sessions.iter().chain(&apart).find(|s| s.id == session).unwrap().blocked.clone().unwrap_or_default()
}

fn a_broken_connection(root: &Path) {
    println!("Disconnected by the person:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    ana.app.set_name("Ana").unwrap();
    ben.app.set_name("Ben").unwrap();
    work(&ana.folders.claude, 1, 3);
    work(&ben.folders.claude, 2, 3);
    ben.join(&ana.invite().unwrap()).unwrap();
    ana.mine();
    until("both have the session of the other", 20, || {
        ana.sees(2, 3) && ben.sees(1, 3) && ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online)
    });
    let there = format!("session:@1/{}", session(2));
    let id = ana.app.computers()[1].id.clone();

    timed("disconnect", || ana.app.disconnect(&id).unwrap());
    assert_eq!((ana.link(), ana.lists(2)), (Some(Link::Disconnected), [false; 2]), "when the call returns");
    assert_eq!(ana.app.computers().len(), 2, "it stays in the list");
    until("the lists on the other computer follow", 3, || {
        ben.link() == Some(Link::DisconnectedThere) && ben.lists(1) == [false; 2]
    });
    assert_eq!(why_not(&ana, &there), "Ben is not connected.");
    assert_eq!(why_not(&ben, &format!("session:@1/{}", session(1))), "Ana is not connected. Press Reconnect there.");
    for refused in [
        ana.app.changed_files(&there, &Compare::Session).err(),
        ana.app.send(&there, "no", &Choice::default()).err(),
        ana.app.files(&id, "/made/up").err(),
    ] {
        assert_eq!(refused.as_deref(), Some("Ben is not connected."));
    }
    assert!(ben.app.send(&format!("session:@1/{}", session(1)), "no", &Choice::default()).is_err());
    work(&ben.folders.claude, 4, 1);
    std::thread::sleep(Duration::from_secs(4));
    assert!(!ana.sees(4, 0) && ana.sees(2, 3), "nothing new comes, and what was there stays");

    timed("reconnect", || ana.app.reconnect(&id).unwrap());
    assert_eq!(ana.lists(2), [true; 2], "from the disk, before the other computer answers");
    until("the lists on the other computer follow", 5, || ben.lists(1) == [true; 2]);
    until("both are online and the news is here", 10, || {
        ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online) && ana.sees(4, 1)
    });
}

/// iroh first waits up to 3 seconds for an answer over UDP, which many networks do not let through, and takes a relay only
/// then. An invite written until then works on the same network only.
fn a_slow_relay(root: &Path) {
    println!("The relay is only found after 3 seconds:");
    let servers = tokio::runtime::Runtime::new().unwrap();
    let (map, url, _relay) = servers.block_on(iroh::test_utils::run_relay_server()).unwrap();
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut relay = (*map.get(&url).unwrap()).clone();
    relay.quic.as_mut().unwrap().port = silent.local_addr().unwrap().port();
    let relays = RelayMode::Custom(relay.into());
    let network: Network = Arc::new(move |port| {
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        let builder = builder.clear_ip_transports().bind_addr(("127.0.0.1", port)).unwrap();
        (builder.ca_tls_config(CaTlsConfig::insecure_skip_verify()), relays.clone())
    });
    let ana = open(root, "ana", &network);
    let invite = timed("the first invite", || ana.invite().unwrap());
    assert_eq!((only_nearby(&invite), ana.app.reach()), (None, Reach::Everywhere));
}

/// Stopping a whole program is like a computer that sleeps: it says nothing before, and its clock jumps after.
#[cfg(unix)]
fn asleep(root: &Path) {
    use std::io::{BufRead, BufReader, Lines};
    use std::process::{Child, ChildStdout, Command, Stdio};
    /// A failed test must not leave the other program asleep for ever.
    struct Sleeper(Child);
    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    println!("Asleep:");
    let ana = open(root, "ana", &direct());
    let start = |invite: &str| {
        let mut sleeper = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_computer_in_a_program_of_its_own", "--ignored", "--nocapture"])
            .env("AGENTMIND_TEST_ROOT", root)
            .env("AGENTMIND_TEST_INVITE", invite)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(sleeper.stdout.take().unwrap()).lines();
        (Sleeper(sleeper), lines)
    };
    let (sleeper, mut lines) = start(&ana.invite().unwrap());
    let says = |lines: &mut Lines<BufReader<ChildStdout>>, what: &str| {
        assert!(lines.any(|line| line.unwrap().contains(what)), "{what}")
    };
    says(&mut lines, "joined");
    ana.mine();
    until("both are online and its session is here", 20, || ana.link() == Some(Link::Online) && ana.sees(9, 1));
    let signal = |sleeper: &Sleeper, name: &str| {
        assert!(Command::new("/bin/kill").args([name, &sleeper.0.id().to_string()]).status().unwrap().success())
    };
    signal(&sleeper, "-STOP");
    ana.send(9, "sent into its sleep");
    until("a computer that fell asleep shows offline", 90, || ana.link() == Some(Link::Offline));
    // On the open connection it may have arrived. While something else uses that one, it never left. Both are true then.
    let way = ana.queue(9, true).pop().unwrap().1;
    assert!(matches!(way, Some(Way::Here | Way::Leaving)), "{way:?}");
    ana.send(9, "written while it slept");
    work(&ana.folders.claude, 1, 1);
    std::thread::sleep(Duration::from_secs(12));
    signal(&sleeper, "-CONT");
    until("back after it woke up", 15, || ana.link() == Some(Link::Online));
    timed("the session from meanwhile", || says(&mut lines, "has the session"));
    let arrived = ["sent into its sleep", "written while it slept"];
    until("both follow-ups are there", 15, || ana.queue(9, true) == arrived.map(|text| row(text, Some(Way::There))));

    // This time it is killed, and so is this computer's engine, with a follow-up on its way.
    signal(&sleeper, "-STOP");
    ana.send(9, "sent before the end");
    until("the follow-up is on its way", 5, || {
        ana.queue(9, true).last() == Some(&row("sent before the end", Some(Way::Leaving)))
    });
    drop(sleeper);
    drop(ana);
    let ana = open(root, "ana", &direct());
    let (mut sleeper, mut lines) = start("");
    says(&mut lines, "has the session");
    until("it is there after both were started again", 20, || {
        ana.queue(9, true).last() == Some(&row("sent before the end", Some(Way::There)))
    });
    drop(sleeper.0.stdin.take());
    let told: Vec<String> = lines.map(Result::unwrap).filter(|line| line.starts_with("queue: ")).collect();
    assert_eq!(
        told,
        ["queue: sent into its sleep", "queue: written while it slept", "queue: sent before the end"],
        "each arrived once"
    );
    assert!(sleeper.0.wait().unwrap().success());
}

#[test]
#[ignore = "the other test starts it"]
fn a_computer_in_a_program_of_its_own() {
    let Some(root) = std::env::var_os("AGENTMIND_TEST_ROOT").map(PathBuf::from) else { return };
    let ben = open(&root, "ben", &direct());
    let invite = std::env::var("AGENTMIND_TEST_INVITE").unwrap();
    if !invite.is_empty() {
        work(&ben.folders.claude, 9, 1);
        ben.join(&invite).unwrap();
        println!("joined");
    }
    while !ben.sees(1, 1) {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("has the session");
    std::io::stdin().read_line(&mut String::new()).unwrap();
    ben.queue(9, false).iter().for_each(|(text, ..)| println!("queue: {text}"));
}
