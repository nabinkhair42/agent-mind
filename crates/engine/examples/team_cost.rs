//! Measures what it costs to keep several computers together: whole engines, each in a program and folder of its own,
//! that reach each other over 127.0.0.1 and nothing else.
//!
//! `cargo run --release -p agentmind-engine --example team_cost <folder> <computers> <what> [seconds]`
//!
//! `what` is one of
//! - `join`: a new computer gets everything from the others. Each has 1,000 sessions with 100,000 messages.
//! - `news`: from a new message on one computer until the boards of all others show it.
//! - `follow`: from sending a follow-up until it is in the queue of the other computer.
//! - `quiet`: what a team costs in which nothing happens, for so many seconds.
//! - `back`: one computer returns, and it and all others have 5,000 new messages.
//!
//! The first run makes the history up, which takes some minutes. Stand-in agents are put on the PATH, so no real
//! one is ever asked.

#![expect(clippy::unwrap_used, reason = "a measurement ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::store::Store;
use agentmind_engine::app::{App, Choice, HERE};
use agentmind_engine::graph::Place;
use agentmind_engine::{Folders, Network};
use iroh::address_lookup::{AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, MemoryLookup};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SESSIONS: u64 = 1_000;
const MESSAGES: u64 = 100_000;
const PROJECTS: u64 = 40;
const MOST: usize = 10;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn words(&mut self, n: u64) -> String {
        const PARTS: [&str; 16] =
            ["ka", "lo", "mi", "ren", "tu", "va", "sel", "dor", "ni", "pa", "qui", "ros", "tem", "ul", "bri", "cen"];
        let mut word = || (0..1 + self.below(3)).map(|_| PARTS[self.below(16) as usize]).collect::<String>();
        (0..n).map(|_| word()).collect::<Vec<_>>().join(" ")
    }
}

/// `2026-01-31T14:05:00.000Z` for seconds since 1970.
fn iso(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Microseconds since 1970, which all programs on this computer agree on.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros() as u64
}

fn at_now() -> String {
    iso((now() / 1_000_000) as i64)
}

fn uuid(n: u64) -> String {
    format!("{n:08x}-1111-4111-8111-111111111111")
}

fn folders(root: &Path) -> Folders {
    let at = |name: &str| root.join(name);
    Folders {
        data: at("data"),
        claude: at("claude"),
        codex: at("codex"),
        opencode: at("share/opencode"),
        opencode_state: at("state/opencode"),
        copilot: at("copilot"),
        gemini: at(".gemini"),
        kiro: at("kiro"),
        cursor: at(".cursor"),
        grok: at("grok"),
        cline: at("cline"),
        cursor_editor: at("config/Cursor/User/globalStorage/state.vscdb"),
        vscode: at("config/Code"),
        documents: at("documents"),
    }
}

/// Adds messages to a session, as Claude Code would.
fn write(root: &Path, session: u64, cwd: &Path, messages: impl Iterator<Item = String>) {
    let folder = folders(root).claude.join("projects").join(cwd.file_name().unwrap());
    fs::create_dir_all(&folder).unwrap();
    let file =
        fs::File::options().append(true).create(true).open(folder.join(format!("{}.jsonl", uuid(session)))).unwrap();
    let mut file = std::io::BufWriter::new(file);
    for text in messages {
        let row =
            json!({"type":"user","timestamp":at_now(),"cwd":cwd,"origin":{"kind":"human"},"message":{"content":text}});
        writeln!(file, "{row}").unwrap();
    }
}

fn project(root: &Path, n: u64) -> PathBuf {
    root.join("projects").join(format!("p{n:02}"))
}

/// One computer's history, and its graph when it has already received the same from 0 to 9 others.
fn prepare(root: &Path) {
    let (model, begun) = (root.join("model"), Instant::now());
    if model.join(format!("{}.db", MOST - 1)).exists() {
        return;
    }
    let _ = fs::remove_dir_all(&model);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for n in 0..PROJECTS {
        let folder = project(root, n);
        fs::create_dir_all(&folder).unwrap();
        let git =
            |args: &[&str]| assert!(Command::new("git").current_dir(&folder).args(args).status().unwrap().success());
        git(&["init", "-q"]);
        git(&["remote", "add", "origin", &format!("https://example.test/team/p{n}.git")]);
    }
    let today = (now() / 1_000_000) as i64;
    for s in 0..SESSIONS {
        let cwd = project(root, rng.below(PROJECTS));
        let folder = folders(&model).claude.join("projects").join(cwd.file_name().unwrap());
        fs::create_dir_all(&folder).unwrap();
        let mut file = std::io::BufWriter::new(fs::File::create(folder.join(format!("{}.jsonl", uuid(s)))).unwrap());
        let mut at = today - 3 * 86400 - rng.below(300 * 86400) as i64;
        for m in 0..MESSAGES / SESSIONS {
            at += 10 + rng.below(290) as i64;
            let (time, words) = (iso(at), if m % 2 == 0 { 5 + rng.below(35) } else { 30 + rng.below(200) });
            let row = match m % 2 {
                0 => {
                    json!({"type":"user","timestamp":time,"cwd":cwd,"origin":{"kind":"human"},"message":{"content":rng.words(words)}})
                }
                _ => {
                    json!({"type":"assistant","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"text","text":rng.words(words)}]}})
                }
            };
            writeln!(file, "{row}").unwrap();
            if m % 10 == 5 {
                let edited = cwd.join(format!("src/{}/{}.rs", rng.words(1), rng.words(1)));
                let row = json!({"type":"assistant","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"tool_use","id":"e","name":"Edit","input":{"file_path":edited}}]}});
                writeln!(file, "{row}").unwrap();
            }
        }
    }
    let graph = |n: usize| model.join(format!("{n}.db"));
    let mut own = Store::open(&graph(0)).unwrap();
    let mut ingester = Ingester::new();
    let from = folders(&model);
    for (agent, path) in from.transcripts() {
        ingester.file(&mut own, agent, &path).unwrap();
    }
    let settle = |store: &Store| store.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    settle(&own);
    println!("made the history up: {:.1?}", begun.elapsed());
    for n in 1..MOST {
        let part = model.join("part.db");
        fs::copy(graph(n - 1), &part).unwrap();
        let (mut all, begun, peer) = (Store::open(&part).unwrap(), Instant::now(), format!("place {n}"));
        all.update_team(std::slice::from_ref(&peer), &[]).unwrap();
        loop {
            let batch = own.changes(all.cursor(&peer).unwrap()).unwrap();
            all.apply(&peer, &batch).unwrap();
            if !batch.more {
                break;
            }
        }
        settle(&all);
        drop(all);
        fs::rename(part, graph(n)).unwrap();
        println!("stored computer {n} next to {} others, without a network: {:.1?}", n - 1, begun.elapsed());
    }
}

/// Stand-in agents, so that the engine never asks a real one.
fn stand_in_agents(root: &Path) -> PathBuf {
    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for (name, script) in [
        ("claude", "#!/bin/sh\necho '[]'\n"),
        ("codex", "#!/bin/sh\nexit 1\n"),
        ("shell", "#!/bin/sh\nprintf '\\n%s' \"$PATH\"\n"),
    ] {
        fs::write(bin.join(name), script).unwrap();
        #[cfg(unix)]
        fs::set_permissions(bin.join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    bin
}

/// The folders of a team in which everyone has everything, except that the first computer is new when `new`.
fn make_team(root: &Path, run: &Path, count: usize, new: bool) -> Vec<Member> {
    let model = root.join("model");
    let keys: Vec<SecretKey> = (0..count).map(|_| SecretKey::generate()).collect();
    let sockets: Vec<UdpSocket> = keys.iter().map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<SocketAddr> = sockets.iter().map(|s| s.local_addr().unwrap()).collect();
    let bin = stand_in_agents(root);
    (0..count)
        .map(|me| {
            let home = run.join(format!("computer-{me}"));
            let to = folders(&home);
            for folder in [&to.data, &to.codex, &to.claude.join("projects")] {
                fs::create_dir_all(folder).unwrap();
            }
            let has = if new && me == 0 { None } else { Some(count - 1 - usize::from(new)) };
            if let Some(others) = has {
                fs::copy(model.join(format!("{others}.db")), to.graph()).unwrap();
                let from = folders(&model);
                for (_, path) in from.transcripts() {
                    let copy = to.claude.join(path.strip_prefix(&from.claude).unwrap());
                    fs::create_dir_all(copy.parent().unwrap()).unwrap();
                    fs::copy(&path, &copy).unwrap();
                    let modified = path.metadata().unwrap().modified().unwrap();
                    fs::File::options().write(true).open(&copy).unwrap().set_modified(modified).unwrap();
                }
            }
            fs::write(to.data.join("machine.key"), keys[me].to_bytes()).unwrap();
            let mut store = Store::open(&to.graph()).unwrap();
            let (model, here) = (model.to_string_lossy(), home.to_string_lossy());
            store.conn.execute("UPDATE source SET path = replace(path, ?1, ?2)", [&*model, &*here]).unwrap();
            store.set_my_name(&format!("Computer {me}")).unwrap();
            // The new one comes last, because the others got the numbers before it.
            let others: Vec<usize> = (0..count).filter(|other| *other != me).collect();
            let known = others.iter().filter(|other| !(new && **other == 0));
            for (n, other) in known.chain(others.iter().filter(|other| new && **other == 0)).enumerate() {
                let id = keys[*other].public().to_string();
                store
                    .conn
                    .execute("UPDATE computer SET id = ?1 WHERE id = ?2", [&id, &format!("place {}", n + 1)])
                    .unwrap();
                store.update_team(std::slice::from_ref(&id), &[]).unwrap();
                store.name_peer(&id, &format!("Computer {other}")).unwrap();
                let addr = serde_json::to_string(&EndpointAddr::new(keys[*other].public()).with_ip_addr(addrs[*other]))
                    .unwrap();
                store.conn.execute("INSERT INTO meta VALUES (?1, ?2)", [format!("address:{id}"), addr]).unwrap();
            }
            Member { home, port: addrs[me].port(), bin: bin.clone() }
        })
        .collect()
}

struct Member {
    home: PathBuf,
    port: u16,
    bin: PathBuf,
}

struct Running {
    child: Child,
    ask: ChildStdin,
}

/// What the engines say: which one, and the words of the line.
type Said = Receiver<(usize, Vec<String>)>;

struct Runs {
    engines: HashMap<usize, Running>,
    said: Said,
    say: std::sync::mpsc::Sender<(usize, Vec<String>)>,
    /// Lines that came while waiting for another one.
    early: Vec<(usize, Vec<String>)>,
}

impl Runs {
    fn new() -> Self {
        let (say, said) = channel();
        Self { engines: HashMap::new(), said, say, early: Vec::new() }
    }

    fn start(&mut self, me: usize, member: &Member, how: &str) {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["engine", how, &member.port.to_string()]).arg(&member.home);
        let to = folders(&member.home);
        command
            .env("PATH", format!("{}:/usr/bin:/bin", member.bin.display()))
            .env("SHELL", member.bin.join("shell"))
            .env("HOME", &member.home);
        command.env("AGENTMIND_HOME", to.data).env("CLAUDE_CONFIG_DIR", to.claude).env("CODEX_HOME", to.codex);
        command
            .env("COPILOT_HOME", to.copilot)
            .env("KIRO_HOME", to.kiro)
            .env("GROK_HOME", to.grok)
            .env("CLINE_SESSION_DATA_DIR", to.cline)
            .env("XDG_DATA_HOME", member.home.join("share"));
        command.env("XDG_STATE_HOME", member.home.join("state")).env("XDG_CONFIG_HOME", member.home.join("config"));
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (ask, lines, say) =
            (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()).lines(), self.say.clone());
        spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = say.send((me, line.split('\t').map(String::from).collect()));
            }
        });
        self.engines.insert(me, Running { child, ask });
    }

    fn ask(&mut self, me: usize, what: &str) {
        writeln!(self.engines.get_mut(&me).unwrap().ask, "{what}").unwrap();
    }

    /// The next line that fits. Fails after ten minutes.
    fn next(&mut self, fits: impl Fn(usize, &[String]) -> bool) -> (usize, Vec<String>) {
        if let Some(ix) = self.early.iter().position(|(me, words)| fits(*me, words)) {
            return self.early.remove(ix);
        }
        let begun = Instant::now();
        loop {
            let left = Duration::from_secs(600).checked_sub(begun.elapsed()).expect("nothing came for ten minutes");
            let line = self.said.recv_timeout(left).expect("nothing came for ten minutes");
            if fits(line.0, &line.1) {
                return line;
            }
            self.early.push(line);
        }
    }

    /// Waits until this engine is connected to that many others.
    fn online(&mut self, me: usize, others: usize) {
        loop {
            let (_, words) = self.next(|from, words| from == me && words[0] == "online");
            if words[1].parse::<usize>().unwrap() >= others {
                return;
            }
        }
    }

    fn usage(&mut self, me: usize) -> Vec<f64> {
        self.ask(me, "usage");
        let (_, words) = self.next(|from, words| from == me && words[0] == "usage");
        words[1..].iter().map(|n| n.parse().unwrap()).collect()
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        for (_, Running { mut child, ask }) in self.engines.drain() {
            drop(ask); // It stops when nobody can ask any more.
            let _ = child.wait();
        }
    }
}

/// Seconds from `begun` to the time in a line.
fn since(begun: u64, words: &[String]) -> f64 {
    (words.last().unwrap().parse::<u64>().unwrap() as f64 - begun as f64) / 1e6
}

fn middle(times: &mut [f64]) -> String {
    times.sort_by(f64::total_cmp);
    format!("middle {:.2} s, longest {:.2} s", times[times.len() / 2], times[times.len() - 1])
}

const MB: f64 = 1024.0 * 1024.0;

fn join(runs: &mut Runs, team: &[Member]) {
    for (me, member) in team.iter().enumerate().skip(1) {
        runs.start(me, member, "calm");
    }
    for me in 1..team.len() {
        runs.online(me, team.len() - 2);
    }
    sleep(Duration::from_secs(5));
    let before: Vec<_> = (1..team.len()).map(|me| runs.usage(me)).collect();
    let begun = now();
    runs.start(0, &team[0], "eager");
    let mut done = Vec::new();
    for _ in 1..team.len() {
        let (_, words) = runs.next(|me, words| me == 0 && words[0] == "complete");
        done.push(format!("{:.1}", since(begun, &words)));
    }
    println!("everything from each computer was there after {} s", done.join(", "));
    let new = runs.usage(0);
    println!(
        "new computer: {:.1} s of processor time, at most {:.0} MB, received {:.0} MB",
        new[0],
        new[4] / MB,
        new[6] / MB
    );
    let after: Vec<_> = (1..team.len()).map(|me| runs.usage(me)).collect();
    let most = |ix: usize| after.iter().map(|a| a[ix]).fold(0.0, f64::max);
    let used = after.iter().zip(&before).map(|(a, b)| a[0] - b[0]).fold(0.0, f64::max);
    println!("each of the others: at most {used:.1} s of processor time, {:.0} MB", most(4) / MB);
    runs.ask(0, "board");
    let (_, words) = runs.next(|me, words| me == 0 && words[0] == "board");
    println!(
        "the board and one session of the new computer: middle {} ms, longest {} ms, read {} times",
        words[1], words[2], words[3]
    );
}

/// Everyone runs and is connected.
fn start_all(runs: &mut Runs, team: &[Member]) {
    for (me, member) in team.iter().enumerate() {
        runs.start(me, member, "calm");
    }
    for me in 0..team.len() {
        runs.online(me, team.len() - 1);
    }
    sleep(Duration::from_secs(10));
}

fn news(runs: &mut Runs, team: &[Member], root: &Path) {
    start_all(runs, team);
    let mut rng = Rng(now() | 1);
    let (mut own, mut all, mut last) = (Vec::new(), Vec::new(), Vec::new());
    for round in 0..20 {
        sleep(Duration::from_millis(3000 + rng.below(3000)));
        let (from, text) = (round % team.len(), format!("news-{round}"));
        let begun = now();
        // Every other message is in a session that was not open before.
        let session = if round % 2 == 0 { 5000 } else { 6000 + round as u64 };
        write(&team[from].home, session, &project(root, 1), std::iter::once(text.clone()));
        let mut slowest = 0f64;
        for _ in team {
            let (me, words) = runs.next(|_, words| words[0] == "saw" && words[1] == text);
            let took = since(begun, &words);
            if me == from {
                own.push(took)
            } else {
                all.push(took)
            }
            slowest = slowest.max(took);
        }
        last.push(slowest);
    }
    println!("a new message shows on its own computer: {}", middle(&mut own));
    println!("on another one: {}", middle(&mut all));
    println!("on the last one: {}", middle(&mut last));
}

fn follow(runs: &mut Runs, team: &[Member]) {
    start_all(runs, team);
    let stores: Vec<_> = team.iter().map(|member| Store::open(&folders(&member.home).graph()).unwrap()).collect();
    let mut times = Vec::new();
    for round in 0..20 {
        sleep(Duration::from_millis(300));
        let to = 1 + round % (team.len() - 1);
        runs.ask(0, &format!("send\tComputer {to}\tfollow-up {round}"));
        let (_, words) = runs.next(|me, words| me == 0 && words[0] == "sent");
        let there = "SELECT count(*) FROM follow_up WHERE text LIKE '%' || ?1";
        while stores[to]
            .conn
            .query_row(there, [format!("follow-up {round}")], |r| r.get::<_, i64>(0))
            .unwrap_or_default()
            == 0
        {
            sleep(Duration::from_millis(1));
        }
        times.push((now() - words[1].parse::<u64>().unwrap()) as f64 / 1e6);
    }
    times.sort_by(f64::total_cmp);
    println!("a follow-up is in the queue there: middle {:.0} ms, longest {:.0} ms", times[10] * 1e3, times[19] * 1e3);
}

fn quiet(runs: &mut Runs, team: &[Member], seconds: u64) {
    start_all(runs, team);
    sleep(Duration::from_secs(20));
    let before: Vec<_> = (0..team.len()).map(|me| runs.usage(me)).collect();
    let begun = Instant::now();
    sleep(Duration::from_secs(seconds));
    let after: Vec<_> = (0..team.len()).map(|me| runs.usage(me)).collect();
    let took = begun.elapsed().as_secs_f64();
    let rate = |ix: usize| {
        let all: Vec<f64> = after.iter().zip(&before).map(|(a, b)| (a[ix] - b[ix]) / took).collect();
        (all.iter().sum::<f64>() / all.len() as f64, all.iter().copied().fold(0.0, f64::max))
    };
    println!("for {took:.0} s, for each computer, average and most:");
    println!(
        "  processor {:.2}% {:.2}%, and {:.2}% {:.2}% in programs it started",
        rate(0).0 * 1e2,
        rate(0).1 * 1e2,
        rate(1).0 * 1e2,
        rate(1).1 * 1e2
    );
    println!("  wake-ups each second {:.1} {:.1}", rate(2).0, rate(2).1);
    println!("  sent {:.0} {:.0} bytes a second, received {:.0} {:.0}", rate(5).0, rate(5).1, rate(6).0, rate(6).1);
    println!("  told the window {:.1} times a minute", rate(7).0 * 60.0);
    println!("  memory {:.0} MB", after.iter().map(|a| a[3]).fold(0.0, f64::max) / MB);
}

fn back(runs: &mut Runs, team: &[Member], root: &Path) {
    for (me, member) in team.iter().enumerate().skip(1) {
        runs.start(me, member, "calm");
    }
    for me in 1..team.len() {
        runs.online(me, team.len() - 2);
    }
    let mut rng = Rng(77);
    for (me, member) in team.iter().enumerate() {
        for n in 0..50 {
            let texts: Vec<String> = (0..100)
                .map(|_| {
                    let n = 10 + rng.below(150);
                    rng.words(n)
                })
                .collect();
            write(&member.home, 7000 + n, &project(root, n % PROJECTS), texts.into_iter());
        }
        // Read last, because its path is the last one.
        write(&member.home, 0xffff_ffff, &root.join("projects/zz"), std::iter::once(format!("last-{me}")));
    }
    // The others have it from each other before the first one comes back.
    for _ in 1..team.len() {
        for from in 1..team.len() {
            runs.next(|_, words| words[0] == "saw" && words[1] == format!("last-{from}"));
        }
    }
    sleep(Duration::from_secs(5));
    let begun = now();
    runs.start(0, &team[0], "calm");
    let mut here = 0f64;
    for from in 1..team.len() {
        let (_, words) = runs.next(|me, words| me == 0 && words[0] == "saw" && words[1] == format!("last-{from}"));
        here = here.max(since(begun, &words));
    }
    let mut there = 0f64;
    for _ in 1..team.len() {
        let (_, words) = runs.next(|me, words| me != 0 && words[0] == "saw" && words[1] == "last-0");
        there = there.max(since(begun, &words));
    }
    let used = runs.usage(0);
    println!(
        "since it started again: it has everything after {here:.1} s, and the others have everything of it after {there:.1} s"
    );
    println!("it used {:.1} s of processor time and at most {:.0} MB", used[0], used[4] / MB);
}

/// Keeps the endpoint, so that its traffic can be counted.
#[derive(Clone, Default, Debug)]
struct Handle(Arc<Mutex<Option<Endpoint>>>);

impl AddressLookupBuilder for Handle {
    fn into_address_lookup(self, endpoint: &Endpoint) -> Result<impl AddressLookup, AddressLookupBuilderError> {
        *self.0.lock().unwrap() = Some(endpoint.clone());
        Ok(MemoryLookup::new())
    }
}

fn direct(port: u16, handle: &Handle) -> Network {
    let handle = handle.clone();
    Arc::new(move |_| {
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        (
            builder.clear_ip_transports().bind_addr(("127.0.0.1", port)).unwrap().address_lookup(handle.clone()),
            RelayMode::Disabled,
        )
    })
}

/// Seconds of processor time here and in ended children, wake-ups, bytes of memory now and at most.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "only the system itself knows what a program used")]
fn usage() -> [f64; 5] {
    #[repr(C)]
    struct Usage {
        uuid: [u8; 16],
        // As in `rusage_info_v4`.
        numbers: [u64; 35],
    }
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut Usage) -> i32;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }
    let (mut all, mut base) = (Usage { uuid: [0; 16], numbers: [0; 35] }, [0u32; 2]);
    // SAFETY: both only write to what they are given, which has the size they expect.
    unsafe {
        assert_eq!(proc_pid_rusage(std::process::id() as i32, 4, &mut all), 0);
        mach_timebase_info(&mut base);
    }
    let n = all.numbers;
    let seconds = |ticks: u64| ticks as f64 * f64::from(base[0]) / f64::from(base[1]) / 1e9;
    [seconds(n[0] + n[1]), seconds(n[10] + n[11]), (n[2] + n[3]) as f64, n[7] as f64, n[28] as f64]
}

// shortcut: only a Mac is measured, read /proc/self on Linux when that is needed.
#[cfg(not(target_os = "macos"))]
fn usage() -> [f64; 5] {
    [0.0; 5]
}

/// One computer, with a window that reads what a real one would.
fn engine(how: &str, port: u16, home: &Path) {
    let (handle, told) = (Handle::default(), Arc::new(AtomicU64::new(0)));
    let app = Arc::new(App::open_on(folders(home), direct(port, &handle)).unwrap());
    let (tell, changed) = channel();
    let count = told.clone();
    app.start(move || {
        count.fetch_add(1, Ordering::Relaxed);
        let _ = tell.send(());
    });
    let window = app.clone();
    spawn(move || {
        let (mut seen, mut online) = (HashSet::new(), usize::MAX);
        while changed.recv().is_ok() {
            changed.try_iter().for_each(drop);
            for session in window.overview().unwrap().sessions {
                let line = &session.latest.line;
                if (line.starts_with("news-") || line.starts_with("last-")) && seen.insert(line.clone()) {
                    println!("saw\t{line}\t{}", now());
                }
            }
            let connected = window.computers().iter().filter(|c| c.id != HERE && c.online).count();
            if std::mem::replace(&mut online, connected) != connected {
                println!("online\t{connected}");
            }
        }
    });
    let reads = Arc::new(Mutex::new(Vec::new()));
    if how == "eager" {
        let (window, all) = (app.clone(), reads.clone());
        spawn(move || {
            let mut complete = HashSet::new();
            loop {
                for computer in window.computers() {
                    if !computer.synced_at.is_empty() && complete.insert(computer.id) {
                        println!("complete\t{}\t{}", computer.name, now());
                    }
                }
                let begun = Instant::now();
                if let Some(session) = window.overview().unwrap().sessions.first() {
                    window.messages(&session.id, Place::Latest).unwrap();
                }
                all.lock().unwrap().push(begun.elapsed());
                sleep(Duration::from_millis(200));
            }
        });
    }
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split('\t').collect();
        match words[0] {
            "usage" => {
                let traffic = handle
                    .0
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|e| (e.metrics().socket.send_ipv4.get(), e.metrics().socket.recv_data_ipv4.get()));
                let (sent, received) = traffic.unwrap_or_default();
                let used = usage().map(|n| n.to_string()).join("\t");
                println!("usage\t{used}\t{sent}\t{received}\t{}", told.load(Ordering::Relaxed));
            }
            "board" => {
                let mut all = reads.lock().unwrap().clone();
                all.sort();
                println!(
                    "board\t{}\t{}\t{}",
                    all[all.len() / 2].as_millis(),
                    all[all.len() - 1].as_millis(),
                    all.len()
                );
            }
            "send" => {
                let sessions = app.overview().unwrap().sessions;
                let session = sessions.iter().find(|s| s.computer.as_deref() == Some(words[1])).unwrap();
                let begun = now();
                app.send(&session.id, words[2], &Choice::default()).unwrap();
                println!("sent\t{begun}");
            }
            _ => {}
        }
    }
    app.stop();
    std::process::exit(0);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["engine", how, port, home] = args[..] {
        return engine(how, port.parse().unwrap(), Path::new(home));
    }
    let [root, count, what, rest @ ..] = &args[..] else {
        panic!("say a folder, how many computers, and what to measure")
    };
    let (root, count): (PathBuf, usize) = (root.into(), count.parse().unwrap());
    assert!((1..=MOST).contains(&count));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    prepare(&root);
    let run = root.join(format!("run-{}", std::process::id()));
    let team = make_team(&root, &run, count, *what == "join");
    println!("{what}, {count} computers:");
    let mut runs = Runs::new();
    match *what {
        "join" => join(&mut runs, &team),
        "news" => news(&mut runs, &team, &root),
        "follow" => follow(&mut runs, &team),
        "quiet" => quiet(&mut runs, &team, rest.first().map_or(300, |s| s.parse().unwrap())),
        "back" => back(&mut runs, &team, &root),
        _ => panic!("nothing to measure is called {what}"),
    }
    drop(runs);
    fs::remove_dir_all(run).unwrap();
}
