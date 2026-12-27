//! Makes up a very large history and measures how fast the engine serves it.
//!
//! `cargo run --release -p agentmind-engine --example big_history [folder] [scale]`
//!
//! The folder holds everything and is never in git; the default is `agentmind-big-history` in the temporary
//! folder. `scale` divides every count, so `100` gives a quick check. Delete `data/graph.db` to measure the first
//! scan again, or the whole folder to make the history again.
//!
//! This computer has 5,000 sessions with 500,000 messages in 200 projects. Four teammates each send 1,000
//! sessions with 100,000 messages in the same projects. Stand-in `claude` and `codex` programs are put on the
//! PATH, so no real agent is ever asked.

#![expect(clippy::unwrap_used, reason = "a measurement ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::store::{Store, put_edge, put_node};
use agentmind_engine::app::App;
use agentmind_engine::graph::{self, Graph, LiveMap, Place};
use agentmind_engine::{Folders, Network};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, RelayMode, SecretKey};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SESSIONS: u64 = 5_000;
const MESSAGES: u64 = 500_000;
const PROJECTS: u64 = 200;
const TEAMMATES: u64 = 4;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn word(&mut self) -> String {
        const PARTS: [&str; 24] = [
            "ka", "lo", "mi", "ren", "tu", "va", "sel", "dor", "ni", "pa", "qui", "ros", "tem", "ul", "bri", "cen",
            "fal", "gur", "hex", "jun", "mor", "nol", "pix", "zan",
        ];
        (0..1 + self.below(3)).map(|_| PARTS[self.below(24) as usize]).collect()
    }

    fn words(&mut self, n: u64) -> String {
        let mut text = String::new();
        for i in 0..n {
            if i > 0 {
                text.push(if self.below(12) == 0 { '\n' } else { ' ' });
            }
            text += &match self.below(100) {
                0 => "coupon".into(),
                1 if self.below(50) == 0 => "zymurgy".into(),
                _ => self.word(),
            };
        }
        text
    }

    fn uuid(&mut self) -> String {
        let (a, b) = (self.next(), self.next());
        format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            a >> 32,
            a >> 16 & 0xffff,
            a & 0xffff,
            b >> 48,
            b & 0xff_ffff_ffff
        )
    }

    fn hash(&mut self) -> String {
        format!("{:016x}{:016x}{:08x}", self.next(), self.next(), self.next() >> 32)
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

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// How many messages each session gets, so that they add up to `total`. Every fortieth is a long one.
fn sizes(rng: &mut Rng, sessions: u64, total: u64) -> Vec<u64> {
    let weights: Vec<u64> = (0..sessions).map(|i| if i % 40 == 39 { 40 } else { 1 + rng.below(4) }).collect();
    let sum: u64 = weights.iter().sum();
    let mut sizes: Vec<u64> = weights.iter().map(|w| (w * total / sum).max(2)).collect();
    let given: u64 = sizes.iter().sum();
    *sizes.last_mut().unwrap() += total.saturating_sub(given);
    sizes
}

struct History {
    root: PathBuf,
    scale: u64,
}

impl History {
    fn folders(&self) -> Folders {
        Folders {
            data: self.root.join("data"),
            claude: self.root.join("claude"),
            codex: self.root.join("codex"),
            ..Default::default()
        }
    }

    fn project(&self, i: u64) -> PathBuf {
        self.root.join("projects").join(format!("p{i}"))
    }

    fn make_transcripts(&self) {
        let begun = Instant::now();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let (sessions, messages, projects) =
            (SESSIONS / self.scale, MESSAGES / self.scale, (PROJECTS / self.scale).max(1));
        for i in 0..projects {
            let folder = self.project(i);
            fs::create_dir_all(&folder).unwrap();
            let git = |args: &[&str]| {
                assert!(Command::new("git").current_dir(&folder).args(args).status().unwrap().success())
            };
            git(&["init", "-q"]);
            git(&["remote", "add", "origin", &format!("https://example.test/team/p{i}.git")]);
        }
        let today = now();
        for (s, size) in sizes(&mut rng, sessions, messages).into_iter().enumerate() {
            let project = rng.below(projects);
            let cwd = self.project(project).to_string_lossy().into_owned();
            let id = rng.uuid();
            let path = self.root.join("claude/projects").join(format!("p{project}")).join(format!("{id}.jsonl"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = std::io::BufWriter::new(fs::File::create(&path).unwrap());
            let mut at = today - rng.below(365 * 86400) as i64;
            let row = |file: &mut dyn Write, r: Value| writeln!(file, "{r}").unwrap();
            for m in 0..size {
                at += 10 + rng.below(290) as i64;
                let time = iso(at);
                if m % 2 == 0 {
                    let n = 5 + rng.below(35);
                    row(
                        &mut file,
                        json!({"type":"user","timestamp":time,"cwd":cwd,"origin":{"kind":"human"},"message":{"content":rng.words(n)}}),
                    );
                } else {
                    let n = 30 + rng.below(270);
                    let text = format!("## {}\n\n{}", rng.words(4), rng.words(n));
                    row(
                        &mut file,
                        json!({"type":"assistant","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"text","text":text}]}}),
                    );
                }
                // Tools make up most of a real transcript.
                let tool = format!("t{s}-{m}");
                let command =
                    if m % 25 == 24 { format!("git commit -qm \"{}\"", rng.words(5)) } else { "cargo test".into() };
                row(
                    &mut file,
                    json!({"type":"assistant","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"tool_use","id":tool,"name":"Bash","input":{"command":command}}]}}),
                );
                let output =
                    if m % 25 == 24 { format!("[main {}] {}", &rng.hash()[..7], rng.words(5)) } else { rng.words(150) };
                row(
                    &mut file,
                    json!({"type":"user","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"tool_result","tool_use_id":tool,"content":output}]}}),
                );
                if m % 10 == 5 {
                    let edited = format!("{cwd}/src/{}/{}.rs", rng.word(), rng.word());
                    row(
                        &mut file,
                        json!({"type":"assistant","timestamp":time,"cwd":cwd,"message":{"content":[{"type":"tool_use","id":"e","name":"Edit","input":{"file_path":edited}}]}}),
                    );
                }
            }
        }
        println!(
            "made {sessions} transcripts with {messages} messages in {projects} projects: {:.1?}",
            begun.elapsed()
        );
    }

    /// Four teammates, each with a fifth as much, sent through the real sharing code.
    fn add_teammates(&self, main: &mut Store) {
        let begun = Instant::now();
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let (sessions, messages, projects) =
            (SESSIONS / 5 / self.scale, MESSAGES / 5 / self.scale, (PROJECTS / self.scale).max(1));
        let ids: Vec<String> = (0..TEAMMATES).map(|_| SecretKey::generate().public().to_string()).collect();
        main.update_team(&ids, &[]).unwrap();
        for (n, id) in ids.iter().enumerate() {
            main.name_peer(id, &format!("Computer {}", n + 1)).unwrap();
            fs::create_dir_all(self.root.join("teammates")).unwrap();
            let mut theirs = Store::open(&self.root.join("teammates").join(format!("{}.db", n + 1))).unwrap();
            let tx = theirs.conn.transaction().unwrap();
            let today = now();
            for size in sizes(&mut rng, sessions, messages) {
                let (session, project) =
                    (format!("session:{}", rng.uuid()), format!("project:example.test/team/p{}", rng.below(projects)));
                let mut at = today - rng.below(365 * 86400) as i64;
                let mut last = String::new();
                for m in 0..size {
                    at += 10 + rng.below(290) as i64;
                    last = iso(at);
                    let message = format!("message:{}:{m}", &session[8..]);
                    let (who, text) = if m % 2 == 0 { ("user", rng.words(20)) } else { ("assistant", rng.words(150)) };
                    put_node(&tx, &message, "message", who, &text, &last).unwrap();
                    put_edge(&tx, &message, "said_in", &session, &last).unwrap();
                    if m % 10 == 5 {
                        let file = format!("file:{}:src/{}/{}.rs", &project[8..], rng.word(), rng.word());
                        put_edge(&tx, &session, "edited", &file, &last).unwrap();
                    }
                    if m % 25 == 24 {
                        let commit = format!("commit:{}:{}", &project[8..], rng.hash());
                        put_node(
                            &tx,
                            &commit,
                            "commit",
                            &format!("{} {}", &commit[commit.len() - 40..][..7], rng.words(5)),
                            "",
                            &last,
                        )
                        .unwrap();
                        put_edge(&tx, &session, "committed", &commit, &last).unwrap();
                    }
                }
                put_node(&tx, &session, "session", &rng.words(6), "", &last).unwrap();
                put_edge(&tx, &session, "in", &project, &last).unwrap();
            }
            tx.commit().unwrap();
            loop {
                let batch = theirs.changes(main.cursor(id).unwrap()).unwrap();
                main.apply(id, &batch).unwrap();
                if !batch.more {
                    break;
                }
            }
        }
        println!(
            "received {TEAMMATES} teammates with {sessions} sessions and {messages} messages each: {:.1?}",
            begun.elapsed()
        );
    }

    /// Reads every transcript once, as the engine and `agentmind scan` do. Returns how many changed.
    fn scan(&self, ingester: &mut Ingester, store: &mut Store) -> usize {
        let folders = self.folders();
        let mut changed = 0;
        for (agent, path) in folders.transcripts() {
            changed += ingester.file(store, agent, &path).unwrap() as usize;
        }
        changed
    }

    /// The scan of a new graph, while another thread reads it as the window would, as often as it can.
    fn first_scan(&self) -> Store {
        let folders = self.folders();
        fs::create_dir_all(&folders.data).unwrap();
        let mut store = Store::open(&folders.graph()).unwrap();
        let (done, worst) = (AtomicBool::new(false), AtomicU64::new(0));
        let (begun, mut changed) = (Instant::now(), 0);
        std::thread::scope(|s| {
            s.spawn(|| {
                let graph = Graph::open(&folders.graph()).unwrap();
                while !done.load(Ordering::Relaxed) {
                    let asked = Instant::now();
                    let sessions = graph.sessions(&LiveMap::new()).unwrap();
                    if let Some(session) = sessions.first() {
                        graph::messages(&graph.store().conn, &session.id, Place::Latest).unwrap();
                    }
                    worst.fetch_max(asked.elapsed().as_micros() as u64, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
            changed = self.scan(&mut Ingester::new(), &mut store);
            done.store(true, Ordering::Relaxed);
        });
        println!(
            "first scan: {:.1?} for {changed} sessions; a read waited at most {:.1?} meanwhile",
            begun.elapsed(),
            Duration::from_micros(worst.load(Ordering::Relaxed))
        );
        store
    }

    /// Stand-in agents, so that the engine never asks a real one.
    fn stand_in_agents(&self) {
        let bin = self.root.join("bin");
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
        // SAFETY: called first thing, before any other thread exists.
        #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
        unsafe {
            std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
            std::env::set_var("SHELL", bin.join("shell"));
        }
    }
}

/// A network that reaches nobody, so the engine behaves as with teammates that are all offline.
fn offline() -> Network {
    Arc::new(|_| {
        let builder = Endpoint::builder(presets::Minimal)
            .portmapper_config(PortmapperConfig::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap();
        (builder, RelayMode::Disabled)
    })
}

/// Runs `work` a few times and gives the first and the best time.
fn timed<T>(name: &str, times: usize, mut work: impl FnMut() -> T) -> T {
    let mut best = Duration::MAX;
    let mut first = Duration::ZERO;
    let mut result = None;
    for i in 0..times {
        let begun = Instant::now();
        result = Some(work());
        let took = begun.elapsed();
        if i == 0 {
            first = took;
        }
        best = best.min(took);
    }
    println!("{name}: first {first:.1?}, best {best:.1?}");
    result.unwrap()
}

/// Kilobytes of memory this process holds, as the system reports it.
fn memory_kb() -> String {
    let out = Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|_| "unknown".into())
}

/// Processor time this process has used, in seconds.
fn cpu_seconds() -> f64 {
    let out = Command::new("ps").args(["-o", "time=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .split(':')
        .fold(0.0, |total, part| total * 60.0 + part.parse::<f64>().unwrap_or(0.0))
}

fn main() {
    assert_eq!(iso(1_769_868_300), "2026-01-31T14:05:00.000Z");
    let mut args = std::env::args().skip(1);
    let root = args.next().map_or_else(|| std::env::temp_dir().join("agentmind-big-history"), PathBuf::from);
    let scale = args.next().map_or(1, |s| s.parse().expect("scale must be a number"));
    let history = History { root, scale };
    history.stand_in_agents();
    let folders = history.folders();
    if !folders.claude.join("projects").is_dir() {
        history.make_transcripts();
    }
    if !folders.graph().exists() {
        let mut store = history.first_scan();
        history.add_teammates(&mut store);
    }

    let mut store = timed("open the graph, which upgrades an older one", 1, || Store::open(&folders.graph()).unwrap());
    timed("scan without changes, new reader", 3, || assert_eq!(history.scan(&mut Ingester::new(), &mut store), 0));
    let mut ingester = Ingester::new();
    timed("scan without changes, same reader", 3, || assert_eq!(history.scan(&mut ingester, &mut store), 0));
    let longest: String = store
        .conn
        .query_row("SELECT dst FROM edge WHERE rel = 'said_in' GROUP BY dst ORDER BY count(*) DESC LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    drop(store);

    let app = App::open_on(folders.clone(), offline()).unwrap();
    let overview = timed("overview", 5, || app.overview().unwrap());
    println!("  {} sessions, {} projects", overview.sessions.len(), overview.projects.len());
    timed("detail", 5, || app.detail(&longest).unwrap());
    timed("what was imported", 5, || app.import().unwrap());
    let page = timed("messages, latest page", 5, || app.messages(&longest, Place::Latest).unwrap());
    timed("questions, all", 5, || app.questions(&longest, None).unwrap());
    timed("messages, page before", 5, || app.messages(&longest, Place::Before(page.messages[0].key)).unwrap());
    for query in ["coupon", "zymurgy", "ka", "kalo ren"] {
        let hits = timed(&format!("search {query:?}"), 3, || app.search(query).unwrap());
        println!("  {} sessions", hits.len());
    }
    let (first, wait) = std::thread::scope(|s| {
        s.spawn(|| app.search("ka"));
        std::thread::sleep(Duration::from_millis(20));
        let begun = Instant::now();
        (app.search("kalo").unwrap().len(), begun.elapsed())
    });
    println!("search \"kalo\" typed while \"ka\" still runs: {wait:.1?}, {first} sessions");
    println!("memory: {} kB", memory_kb());

    // Reads while another thread searches, then while it reads a changed transcript.
    let worst = AtomicU64::new(0);
    let done = AtomicBool::new(false);
    let read = || {
        while !done.load(Ordering::Relaxed) {
            let asked = Instant::now();
            app.overview().unwrap();
            app.messages(&longest, Place::Latest).unwrap();
            worst.fetch_max(asked.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
    };
    std::thread::scope(|s| {
        s.spawn(read);
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(4) {
            app.search("ka").unwrap();
        }
        done.store(true, Ordering::Relaxed);
    });
    println!(
        "overview and messages while searching: at most {:.1?}",
        Duration::from_micros(worst.swap(0, Ordering::Relaxed))
    );
    done.store(false, Ordering::Relaxed);
    let grown = folders.transcripts().into_iter().max_by_key(|(_, p)| p.metadata().unwrap().len()).unwrap().1;
    let mut file = fs::File::options().append(true).open(&grown).unwrap();
    let mut rng = Rng(7);
    for _ in 0..2000 {
        writeln!(
            file,
            "{}",
            json!({"type":"user","timestamp":iso(now()),"origin":{"kind":"human"},"message":{"content":rng.words(30)}})
        )
        .unwrap();
    }
    std::thread::scope(|s| {
        s.spawn(read);
        let mut store = Store::open(&folders.graph()).unwrap();
        let begun = Instant::now();
        assert_eq!(history.scan(&mut Ingester::new(), &mut store), 1);
        println!("scan with one grown transcript: {:.1?}", begun.elapsed());
        done.store(true, Ordering::Relaxed);
    });
    println!(
        "overview and messages while reading it: at most {:.1?}",
        Duration::from_micros(worst.load(Ordering::Relaxed))
    );

    let (cpu, begun) = (cpu_seconds(), Instant::now());
    app.start(|| {});
    std::thread::sleep(Duration::from_secs(2));
    println!("memory just after the engine started: {} kB", memory_kb());
    std::thread::sleep(Duration::from_secs(13));
    let used = cpu_seconds() - cpu;
    println!(
        "idle for {:.0?}: {used:.2} s of processor time, {:.1}%",
        begun.elapsed(),
        100.0 * used / begun.elapsed().as_secs_f64()
    );
    worst.store(0, Ordering::Relaxed);
    done.store(false, Ordering::Relaxed);
    app.import_again();
    std::thread::scope(|s| {
        s.spawn(read);
        let begun = Instant::now();
        while app.import().unwrap().reading {
            std::thread::sleep(Duration::from_millis(300));
        }
        done.store(true, Ordering::Relaxed);
        println!("import again: {:.1?}, {:?} new sessions", begun.elapsed(), app.import().unwrap().found);
    });
    println!("overview and messages during it: at most {:.1?}", Duration::from_micros(worst.load(Ordering::Relaxed)));
    app.stop();
    println!("memory at the end: {} kB", memory_kb());
}
