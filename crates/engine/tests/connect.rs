//! Whole engines that connect, lose each other and come back by themselves. Nothing leaves this computer.
//! To see how long each step takes: `cargo test -p agentmind-engine --test connect -- --nocapture`

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind_engine::app::{App, Choice, Compare, HERE, Invited, Link, Overview, Reach, Way, What, only_nearby};
use agentmind_engine::graph::Place;
use agentmind_engine::pictures::{self, Picture};
use agentmind_engine::{Folders, Network};
use iroh::address_lookup::{AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, MemoryLookup};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMap, RelayMode, RelayUrl};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Between this computer's own programs, without any server that knows where the others are.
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

const STOPPED: &str = r#"{"type":"user","timestamp":"2026-01-02T03:04:06Z","cwd":"/made/up","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}
"#;

fn session(n: u8) -> String {
    format!("{n}{n}{n}{n}{n}{n}{n}{n}-1111-1111-1111-111111111111")
}

/// Adds a session as Claude Code would. The person stopped it, so its agent, which is not here, is not asked to go on.
fn work(claude: &Path, n: u8, messages: usize) {
    let project = claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    let row = |i| {
        format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"/made/up","message":{{"content":"made up {i} {}"}}}}"#,
            "words ".repeat(40)
        ) + "\n"
    };
    fs::write(project.join(format!("{}.jsonl", session(n))), (0..messages).map(row).collect::<String>() + STOPPED)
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
        claude: folder("claude"),
        codex: folder("codex"),
        opencode: folder("opencode"),
        opencode_state: folder("opencode-state"),
        copilot: folder("copilot"),
        gemini: folder("gemini"),
        kiro: folder("kiro"),
        cursor: folder("cursor"),
        grok: folder("grok"),
        cursor_editor: folder("cursor-editor"),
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

    /// Whether the board, the sidebar and the search have this session of another computer.
    fn lists(&self, n: u8) -> [bool; 2] {
        let there = |id: &str| id.contains('@') && id.ends_with(&session(n));
        [
            self.app.overview().unwrap().sessions.iter().any(|s| there(&s.id)),
            self.app.search("made up").unwrap().iter().any(|found| there(&found.session)),
        ]
    }

    /// Whether it is kept here, also when no list has it.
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
    /// The follow-ups for a session here or, with `far`, on the other computer: their words, how far they got, and why they failed.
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
        // No agent can be found.
        std::env::set_var("PATH", &root);
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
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

    let invite = timed("invite, where there is no relay", || ana.app.invite().unwrap());
    assert_eq!(ana.app.reach(), Reach::Nearby);
    assert!(only_nearby(&invite).unwrap().contains("only works on this network"));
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

    let spare = ana.app.invite().unwrap();
    assert_eq!(
        ben.app.join(&spare).unwrap_err(),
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
    assert!(ana.app.join(&ben.app.invite().unwrap()).unwrap_err().contains("was removed from the team"));
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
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
    work(&ana.folders.claude, 3, 1);
    until("a new session arrives there", 60, || ben.sees(3, 1));
    until("both are online", 30, || ana.link() == Some(Link::Online) && ben.link() == Some(Link::Online));
    println!("{:>8.2} s  in all since it moved", begun.elapsed().as_secs_f32());
    drop(at_ana);
}

/// Why this session takes nothing.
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
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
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

fn follow_ups_wait(root: &Path) {
    println!("Follow-ups for a computer that is closed:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    ben.app.set_name("Ben").unwrap();
    work(&ben.folders.claude, 2, 3);
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("ben's session is there", 20, || ana.sees(2, 3) && ana.link() == Some(Link::Online));
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    let there = format!("session:@1/{}", session(2));
    let blocked = |ana: &Computer| why_not(ana, &there);
    assert!(blocked(&ana).contains("was finished when Ben was last online"), "{}", blocked(&ana));
    timed("four are written", || ["one", "two", "three", "four"].iter().for_each(|text| ana.send(2, text)));
    std::thread::sleep(Duration::from_secs(4)); // Nothing happens to them.
    let queue = ana.app.detail(&there).unwrap().queue;
    assert!(queue.iter().all(|f| f.editable && f.to == Some(("Ben".into(), Way::Here)) && f.at.is_some()), "{queue:?}");
    ana.app.reword(&there, queue[1].id, "two", "2").unwrap();
    ana.app.remove_followup(&there, queue[2].id).unwrap();
    // Until they leave, they can change places.
    ana.app.move_followup(&there, queue[3].id, Some(queue[1].id)).unwrap();
    assert_eq!(ana.queue(2, true), ["one", "four", "2"].map(|text| row(text, Some(Way::Here))));
    ana.app.move_followup(&there, queue[3].id, None).unwrap();
    let ben_id = ana.app.computers()[1].id.clone();
    assert!(ana.app.files(&ben_id, "/made/up").unwrap_err().contains("Ben is offline"));
    drop(ana);
    let ana = open(root, "ana", &network); // They outlast a restart here.
    assert!(blocked(&ana).contains("was finished when Ben was last online"), "{}", blocked(&ana));
    assert_eq!(ana.queue(2, true), ["one", "2", "four"].map(|text| row(text, Some(Way::Here))));

    let ben = open(root, "ben", &network);
    until("ben has them", 10, || ana.queue(2, true) == ["one", "2", "four"].map(|text| row(text, Some(Way::There))));
    assert_eq!(ben.queue(2, false), ["one", "2", "four"].map(|text| row(text, None)), "once and in order");
    let first = ana.app.detail(&there).unwrap().queue;
    ana.app.move_followup(&there, first[2].id, Some(first[0].id)).unwrap();
    assert_eq!(ana.queue(2, true), ["four", "one", "2"].map(|text| row(text, Some(Way::There))));
    assert_eq!(
        ben.queue(2, false),
        ["four", "one", "2"].map(|text| row(text, None)),
        "its agent gets them in this order"
    );
    ana.app.move_followup(&there, first[2].id, None).unwrap();
    assert_eq!(ben.queue(2, false), ["one", "2", "four"].map(|text| row(text, None)));
    let mine = format!("session:{}", session(2));
    ben.app.remove_followup(&mine, ben.app.detail(&mine).unwrap().queue[0].id).unwrap();
    until("ana hears that ben removed one", 10, || {
        ana.queue(2, true)[0].2.as_deref() == Some("It was removed on that computer before its agent took it.")
    });
    ana.send(2, "five");
    until("ben has another one", 2, || ben.queue(2, false).len() == 3);
    let (folders, id) = (ben.folders.clone(), ben.app.computers()[1].id.clone());
    drop(ben);
    until("ben is offline again", 5, || ana.link() == Some(Link::Offline));
    ana.send(2, "to nobody");
    // Without anybody in his team, ben would not be on the network at all.
    let other = iroh::SecretKey::generate().public().to_string();
    agentmind::store::Store::open(&folders.graph()).unwrap().update_team(&[other], &[id]).unwrap();
    let ben = open(root, "ben", &network);
    until("ana hears that she was removed", 10, || ana.link() == Some(Link::Removed));
    assert!(blocked(&ana).contains("no longer knows this device"), "{}", blocked(&ana));
    until("nothing waits for ben any more", 10, || ana.queue(2, true).iter().all(|(.., failed)| failed.is_some()));
    assert!(ana.queue(2, true).last().unwrap().2.as_deref().unwrap().contains("needs a new invite"));
    // Taken back, she sends it again at once. What she knows of ben can still be from before.
    ana.app.join(&ben.app.invite().unwrap()).unwrap();
    ana.app.send_again(&there, ana.app.detail(&there).unwrap().queue.last().unwrap().id).unwrap();
    until("ben took it after he took ana back", 15, || ben.queue(2, false).last() == Some(&row("to nobody", None)));
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(5) {
        assert_eq!(ana.queue(2, true).last().unwrap().2, None, "ben has it, after {:?}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(20));
    }
    ana.app.remove(&ana.app.computers()[1].id.clone()).unwrap();
    assert!(ana.queue(2, true).iter().all(|(.., failed)| failed.is_some()));
    assert!(ana.app.send(&there, "six", &Choice::default()).unwrap_err().contains("no longer in the team"));

    // Ben removes her as well. They connect again when both want it, and nothing from before goes out once more.
    let others = |one: &Computer| one.app.computers().into_iter().filter(|c| c.id != HERE).collect::<Vec<_>>();
    until("ben hears that he was removed", 10, || others(&ben).iter().any(|c| ben.app.link(&c.id) == Link::Removed));
    for one in [&ana, &ben] {
        others(one).iter().for_each(|c| one.app.remove(&c.id).unwrap()); // Also the made-up one, or they would have a team.
    }
    let before = (ana.queue(2, true), ben.queue(2, false));
    ana.app.join(&ben.app.invite().unwrap()).unwrap();
    until("they are one team again", 15, || [&ana, &ben].into_iter().all(|one| others(one).iter().any(|c| c.online)));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((ana.queue(2, true), ben.queue(2, false)), before);
}

fn files_cross(root: &Path) {
    println!("Pictures and files:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    let (png, there) = (&b"\x89PNG\r\n\x1a\n"[..], format!("session:@1/{}", session(2)));
    work(&ben.folders.claude, 2, 1);
    let picture = r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}}"#;
    let row = format!(
        r#"{{"type":"user","timestamp":"2026-01-02T03:04:07Z","cwd":"/made/up","message":{{"content":[{{"type":"text","text":"made up look"}},{picture}]}}}}"#
    ) + "\n";
    let transcript = ben.folders.claude.join(format!("projects/shop/{}.jsonl", session(2)));
    fs::write(&transcript, fs::read_to_string(&transcript).unwrap() + &row).unwrap();
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("both are online", 20, || {
        ana.link() == Some(Link::Online) && ana.app.takes_files(&there).is_ok() && ana.sees(2, 0)
    });

    // The picture of a message there is read here, also once more without that computer.
    let key = || {
        ana.app
            .messages(&there, Place::Latest)
            .ok()?
            .messages
            .iter()
            .find(|m| m.body.contains("made up look"))
            .map(|m| m.key)
    };
    until("the message with a picture is here", 10, || key().is_some());
    let shown =
        || matches!(&ana.app.pictures(key().unwrap()).unwrap().unwrap()[..], [Picture::Bytes(bytes)] if bytes == png);
    assert!(shown());

    // What is sent while it is away waits, also over a restart, and goes once.
    let folders = ben.folders.clone();
    drop(ben);
    until("ben is offline", 5, || ana.link() == Some(Link::Offline));
    assert!(shown());
    let log = root.join("run 1.log");
    fs::write(&log, "made up lines").unwrap();
    let (copy, file) = (ana.app.keep_picture(png).unwrap().unwrap(), ana.app.keep_file(&log).unwrap());
    ana.app.send(&there, &pictures::with(&format!("Read @{file} please"), &[copy]), &Choice::default()).unwrap();
    fs::remove_file(&log).unwrap();
    drop(ana);
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    until("the follow-up is there", 20, || {
        !ben.queue(2, false).is_empty() && ana.queue(2, true)[0].1 == Some(Way::There)
    });
    let texts = || -> Vec<String> {
        let store = agentmind::store::Store::open(&folders.graph()).unwrap();
        let mut stmt = store.conn.prepare("SELECT text FROM follow_up ORDER BY id").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let got = texts();
    assert_eq!(got.len(), 1);
    let (words, copies) = pictures::taken(&got[0]);
    let named = words.split(['@', ' ']).find(|word| word.ends_with("-run_1.log")).unwrap();
    assert!([named, &copies[0]].into_iter().all(|path| Path::new(path).starts_with(&folders.data)), "{got:?}");
    assert_eq!((fs::read(named).unwrap(), fs::read(&copies[0]).unwrap()), (b"made up lines".to_vec(), png.to_vec()));

    // From a computer that ben calls his own they arrive the same way, although the words count as typed there.
    ben.app.set_mine(&ben.app.computers()[1].id.clone(), true).unwrap();
    let copy = ana.app.keep_picture(png).unwrap().unwrap();
    ana.app.send(&there, &pictures::with("From my own", &[copy]), &Choice::default()).unwrap();
    until("the second one is there", 10, || texts().len() == 2);
    let (words, copies) = pictures::taken(&texts()[1]);
    assert_eq!((words.as_str(), fs::read(&copies[0]).unwrap()), ("From my own", png.to_vec()));
}

fn files_open(root: &Path) {
    println!("Files of a session:");
    let network = direct();
    let (ana, ben) = (open(root, "ana", &network), open(root, "ben", &network));
    let (shop, there) = (root.join("shop"), format!("session:@1/{}", session(2)));
    fs::create_dir_all(shop.join("docs")).unwrap();
    let png = &b"\x89PNG\r\n\x1a\n"[..];
    for (name, bytes) in [
        ("cart.rs", &b"let total = 1;\nlet password = \"hunter2-made-up-9f8e7d\";\n"[..]),
        ("docs/guide.md", b"See cart.rs"),
        ("shop.png", png),
    ] {
        fs::write(shop.join(name), bytes).unwrap();
    }
    fs::write(root.join("outside.rs"), "made up").unwrap();
    // Whole at once, because the engine reads it the moment it is there.
    let at = serde_json::to_string(&shop).unwrap();
    work(&root.join("draft"), 2, 1);
    let written = fs::read_to_string(root.join("draft/projects/shop").join(format!("{}.jsonl", session(2)))).unwrap();
    let project = ben.folders.claude.join("projects/shop");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(format!("{}.jsonl", session(2))), written.replace("\"/made/up\"", &at)).unwrap();
    ben.app.join(&ana.app.invite().unwrap()).unwrap();
    until("both are online", 20, || {
        ana.link() == Some(Link::Online) && ana.app.takes_files(&there).is_ok() && ana.sees(2, 0)
    });

    // A teammate gets none of them, and reads what to do.
    let name = ana.app.computers()[1].name.clone();
    let refused = |why: String| {
        assert_eq!(
            why,
            format!(
                "Only the files that this session changed open here. If {name} is your own device, choose “My device” for this one there, in Settings under Devices."
            )
        )
    };
    refused(ana.app.session_files(&there).unwrap_err());
    refused(ana.app.find_file(&there, "", "cart.rs").unwrap_err());
    refused(ana.app.open_file(&there, "cart.rs", None).unwrap_err());

    ben.app.set_mine(&ben.app.computers()[1].id.clone(), true).unwrap();
    assert_eq!((ben.app.overview().unwrap().own, ana.app.overview().unwrap().own), (vec![1], vec![]));
    until("ben's files open", 20, || {
        ana.app.find_file(&there, "", "cart.rs").inspect_err(|why| println!("{why}")).is_ok()
    });
    // Git lists them. Where this test finds no git, the question still came through.
    match ana.app.session_files(&there) {
        Ok(mut all) => {
            all.sort();
            assert_eq!(all, ["cart.rs", "docs/guide.md", "shop.png"]);
        }
        Err(why) => assert!(why.to_lowercase().contains("git"), "{why}"),
    }
    let find = |from: &str, path: &str| ana.app.find_file(&there, from, path).unwrap();
    assert_eq!(find("", &shop.join("cart.rs").to_string_lossy()).as_deref(), Some("cart.rs"));
    assert_eq!(find("docs/guide.md", "../shop.png").as_deref(), Some("shop.png"));
    // What the conversation names outside of the project opens too, unless it can hold keys.
    fs::write(root.join("key.pem"), "made up").unwrap();
    let outside = find("", &root.join("outside.rs").to_string_lossy()).unwrap();
    assert!(outside.ends_with("/outside.rs") && find("", "../outside.rs").as_ref() == Some(&outside));
    assert_eq!(ana.app.open_file(&there, &outside, None).unwrap().what, What::Text { cut: false });
    assert_eq!(find("", "../key.pem"), None);

    let file = ana.app.open_file(&there, "cart.rs", None).unwrap();
    let text = String::from_utf8(file.bytes).unwrap();
    assert!(
        file.what == What::Text { cut: false } && text.contains(" let total = 1;\n") && !text.contains("hunter2"),
        "{text}"
    );
    assert_eq!(ana.app.open_file(&there, "cart.rs", file.stamp).unwrap().what, What::Same);
    let picture = ana.app.open_file(&there, "shop.png", None).unwrap();
    assert_eq!((picture.what, &picture.bytes[..]), (What::Picture, png));
    assert!(
        matches!(ana.app.open_file(&there, "../key.pem", None).unwrap().what, What::Nothing(why) if why.contains("can hold keys"))
    );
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
    let invite = timed("the first invite", || ana.app.invite().unwrap());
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
    let (sleeper, mut lines) = start(&ana.app.invite().unwrap());
    let says = |lines: &mut Lines<BufReader<ChildStdout>>, what: &str| {
        assert!(lines.any(|line| line.unwrap().contains(what)), "{what}")
    };
    says(&mut lines, "joined");
    until("both are online and its session is here", 20, || ana.link() == Some(Link::Online) && ana.sees(9, 1));
    let signal = |sleeper: &Sleeper, name: &str| {
        assert!(Command::new("/bin/kill").args([name, &sleeper.0.id().to_string()]).status().unwrap().success())
    };
    signal(&sleeper, "-STOP");
    ana.send(9, "sent into its sleep");
    until("a computer that fell asleep shows offline", 90, || ana.link() == Some(Link::Offline));
    assert_eq!(ana.queue(9, true), [row("sent into its sleep", Some(Way::Leaving))], "it may have arrived");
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
        ben.app.join(&invite).unwrap();
        println!("joined");
    }
    while !ben.sees(1, 1) {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("has the session");
    std::io::stdin().read_line(&mut String::new()).unwrap();
    ben.queue(9, false).iter().for_each(|(text, ..)| println!("queue: {text}"));
}
