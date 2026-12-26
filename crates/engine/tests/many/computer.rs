//! What run.sh needs on each made-up computer and the `agentmind` command does not offer: made-up sessions, stand-in
//! agents, an engine that sends follow-ups or uses a relay of our own, and a comparison of all graphs.

use agentmind_engine::app::{App, Choice, HERE, Nearby, Step};
use agentmind_engine::{Folders, Network};
use iroh::address_lookup::{PkarrPublisher, PkarrResolver};
use iroh::endpoint::presets;
use iroh::{Endpoint, RelayMap, RelayMode, RelayUrl, SecretKey};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::ops::RangeInclusive;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Res<T> = Result<T, Box<dyn Error>>;
const ROOT: &str = "/team";
const BLINK: Duration = Duration::from_millis(200);

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["seed", n, sessions, messages] => seed(number(n), number(sessions), number(messages)),
        ["more", n, messages] => more(number(n), number(messages)),
        ["agents", n] => agents(number(n)),
        ["claude", ..] => claude(&args[1..]),
        ["codex", ..] => codex(&args[1..]),
        ["run"] => run(),
        ["addresses"] => addresses(),
        ["ask", ..] => ask(&args[1..]),
        ["compare", since, limit, ..] => compare(since, number(limit), &args[3..]),
        ["until-held", reader, owner, rows, limit] => until_held(reader, owner, number(rows), number(limit)),
        ["held", reader, owner] => held(reader, owner).map(|rows| println!("{rows}")),
        ["received", count, limit, ..] => until_received(number(count), number(limit), &args[3..]),
        ["arrived", from, ..] => arrived(from, &args[2..]),
        ["queued", name] => queued(name),
        ["answer-lost", from, to] => answer_lost(from, to),
        ["check", name] => check(name),
        ["logs", ..] => logs(&args[1..]),
        _ => Err("see crates/engine/tests/many/run.sh".into()),
    };
    if let Err(e) = done {
        eprintln!("computer: {e}");
        exit(1);
    }
}

fn number(text: &str) -> u64 {
    text.parse().unwrap_or_else(|_| panic!("{text} is not a number"))
}

fn home(name: &str) -> PathBuf {
    Path::new(ROOT).join(name)
}

// Made-up sessions. The first Claude Code and the first Codex session of each computer are open.

fn claude_id(n: u64, s: u64) -> String {
    format!("{n:08}-0000-4000-8000-{s:012}")
}

fn codex_id(n: u64) -> String {
    format!("{n:08}-0000-4000-9000-000000000000")
}

fn seed(n: u64, sessions: u64, messages: u64) -> Res<()> {
    let home = home(&format!("c{n}"));
    for folder in ["claude/projects/made-up", "codex/thread-writer-locks", "codex/sessions/2026/12/01", "data/claude"] {
        fs::create_dir_all(home.join(folder))?;
    }
    // One project that all share by its remote, and one that only this computer knows.
    for (project, remote) in [("shop", Some("https://example.com/made-up/shop.git")), ("notes", None)] {
        let folder = home.join("work").join(project);
        fs::create_dir_all(&folder)?;
        Command::new("git").arg("-C").arg(&folder).args(["init", "-q"]).status()?;
        if let Some(remote) = remote {
            Command::new("git").arg("-C").arg(&folder).args(["remote", "add", "origin", remote]).status()?;
        }
    }
    for s in 0..sessions {
        let cwd = home.join("work").join(if s % 2 == 0 { "shop" } else { "notes" });
        let mut rows = String::new();
        for i in 0..messages {
            rows += &said(n, s, i, &cwd);
        }
        let tool = |id: &str, name: &str, input: Value| json!({"type":"assistant","timestamp":time(messages),"cwd":cwd,"message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
        rows += &format!("{}\n", tool("e", "Edit", json!({"file_path": cwd.join(format!("file{s}.rs"))})));
        rows += &format!("{}\n", tool("c", "Bash", json!({"command":"git cherry-pick abcdef1"})));
        let printed = format!("[main {n:04x}{s:04x}] Made-up change {s}\n 1 file changed");
        rows += &format!(
            "{}\n",
            json!({"type":"user","timestamp":time(messages),"message":{"content":[{"type":"tool_result","tool_use_id":"c","content":printed}]}})
        );
        fs::write(home.join("claude/projects/made-up").join(format!("{}.jsonl", claude_id(n, s))), rows)?;
    }
    let cwd = home.join("work/shop");
    for (agent, about) in [
        ("a1", json!({"agentType":"Explore","description":"Made-up task"})),
        ("a2", json!({"description":"Made-up check","parentAgentId":"a1","finished":true})),
    ] {
        let path = helper(&home, n, agent);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path.with_extension("meta.json"), about.to_string())?;
        fs::write(path, said(n, HELPER, 0, &cwd))?;
    }
    let first = json!({"type":"session_meta","timestamp":time(0),"payload":{"cwd":cwd,"source":"cli"}});
    let text = json!({"type":"response_item","timestamp":time(1),"payload":{"type":"message","role":"user","content":[{"text":format!("made up codex {n}")}]}});
    let name = format!("codex/sessions/2026/12/01/rollout-2026-12-01T00-00-00-{}.jsonl", codex_id(n));
    fs::write(home.join(name), format!("{first}\n{text}\n"))?;
    newest(&home, n, messages - 1, 0)
}

/// Stands for the sub-agents in the texts of their messages, where sessions have their number.
const HELPER: u64 = 90;

/// The transcript of a sub-agent of the first session.
fn helper(home: &Path, n: u64, agent: &str) -> PathBuf {
    home.join("claude/projects/made-up").join(claude_id(n, 0)).join("subagents").join(format!("agent-{agent}.jsonl"))
}

fn time(i: u64) -> String {
    format!("2026-12-{:02}T{:02}:{:02}:{:02}Z", 1 + i / 86_400, i / 3600 % 24, i / 60 % 60, i % 60)
}

fn said(n: u64, s: u64, i: u64, cwd: &Path) -> String {
    let text = format!("made up {n}.{s}.{i} {}", "words ".repeat(40));
    let row = match i % 2 {
        0 => json!({"type":"user","timestamp":time(i),"cwd":cwd,"message":{"content":text}}),
        _ => {
            json!({"type":"assistant","timestamp":time(i),"cwd":cwd,"message":{"content":[{"type":"text","text":text}]}})
        }
    };
    format!("{row}\n")
}

/// Its engine still has to read these messages of the first session and its sub-agent. Without that, graphs would be equal
/// before anything new was read.
fn newest(home: &Path, n: u64, session: u64, agent: u64) -> Res<()> {
    Ok(fs::write(home.join("newest"), format!("made up {n}.0.{session} \nmade up {n}.{HELPER}.{agent} "))?)
}

/// The first session goes on, and so does its sub-agent.
fn more(n: u64, messages: u64) -> Res<()> {
    let home = home(&format!("c{n}"));
    let path = home.join("claude/projects/made-up").join(format!("{}.jsonl", claude_id(n, 0)));
    let begun = BufReader::new(File::open(&path)?).lines().count() as u64;
    let rows: String = (begun..begun + messages).map(|i| said(n, 0, i, &home.join("work/shop"))).collect();
    OpenOptions::new().append(true).open(path)?.write_all(rows.as_bytes())?;
    let path = helper(&home, n, "a1");
    let next = BufReader::new(File::open(&path)?).lines().count() as u64;
    OpenOptions::new().append(true).open(path)?.write_all(said(n, HELPER, next, &home.join("work/shop")).as_bytes())?;
    newest(&home, n, begun + messages - 1, next)
}

// Stand-in agents.

/// Holds both sessions open. Does for the Claude Code one what crates/messaging/claude-mod does inside Claude Code.
fn agents(n: u64) -> Res<()> {
    let (home, session) = (home(&format!("c{n}")), claude_id(n, 0));
    let lock = File::create(home.join("codex/thread-writer-locks").join(format!("{}.lock", codex_id(n))))?;
    lock.lock()?;
    let signal = |name: &str| home.join("data/claude").join(format!("{session}.{name}"));
    let agentmind = |args: &[&str]| Command::new("agentmind").args(args).output();
    loop {
        fs::write(signal("alive"), "")?;
        while signal("waiting").exists() {
            let next = agentmind(&["claude-next", &session])?;
            let Ok(message) = serde_json::from_slice::<Value>(&next.stdout) else { break };
            note(&home, &session, message["text"].as_str().unwrap_or_default())?;
            agentmind(&["claude-done", &message["id"].to_string(), "sent"])?;
        }
        sleep(Duration::from_secs(1));
    }
}

fn mine() -> Res<(u64, PathBuf)> {
    let data = PathBuf::from(std::env::var("AGENTMIND_HOME")?);
    let home = data.parent().ok_or("no home")?.to_path_buf();
    let n = home.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix('c')).ok_or("no number")?.parse()?;
    Ok((n, home))
}

fn claude(args: &[&str]) -> Res<()> {
    let (n, home) = mine()?;
    match args.first() {
        Some(&"agents") => println!(
            "{}",
            json!([{"pid":1,"sessionId":claude_id(n, 0),"cwd":home.join("work/shop"),"kind":"interactive","status":"idle"}])
        ),
        Some(&"plugin") => println!("[]"),
        _ => println!("2.1.333 (Claude Code)"), // The oldest that takes follow-ups.
    }
    Ok(())
}

fn codex(args: &[&str]) -> Res<()> {
    let ["queue", "--thread", session, message] = args[..] else { return Ok(()) };
    let text = message.strip_prefix("--message=").ok_or("no message")?;
    if text.ends_with("refuse this") {
        return Err("this made-up session refuses it".into());
    }
    note(&mine()?.1, session, text)
}

/// Writes down what an agent was given, in one write, so that two at once do not mix.
fn note(home: &Path, session: &str, text: &str) -> Res<()> {
    let mut log = OpenOptions::new().create(true).append(true).open(home.join("received"))?;
    Ok(log.write_all(format!("{}\n", json!([session, text])).as_bytes())?)
}

// An engine like the one of `agentmind run`, which takes orders over a socket.

/// Like the one of the app, but with a relay and an address server of our own in place of iroh's public ones.
fn network() -> Network {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let relay = var("RELAY").map(|url| RelayMap::from(url.parse::<RelayUrl>().expect("RELAY is a URL")));
    let server = var("ADDRESSES");
    Arc::new(move |port| {
        let mut builder = Endpoint::builder(presets::Minimal)
            .bind_addr((std::net::Ipv4Addr::UNSPECIFIED, port))
            .expect("a valid address");
        if let Some(url) = &server {
            let url = || url.parse().expect("ADDRESSES is a URL");
            builder =
                builder.address_lookup(PkarrPublisher::builder(url())).address_lookup(PkarrResolver::builder(url()));
        }
        (builder, relay.clone().map_or(RelayMode::Disabled, RelayMode::Custom))
    })
}

/// Keeps what is put under a path, and gives it back. That is all an address server has to do: the entries are signed.
fn addresses() -> Res<()> {
    let kept: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
    for caller in TcpListener::bind("[::]:8080")?.incoming() {
        let (mut caller, kept) = (caller?, kept.clone());
        spawn(move || -> std::io::Result<()> {
            let mut asked = BufReader::new(caller.try_clone()?);
            let (mut first, mut size) = (String::new(), 0);
            asked.read_line(&mut first)?;
            loop {
                let mut line = String::new();
                asked.read_line(&mut line)?;
                match line.to_lowercase().split_once(':') {
                    Some(("content-length", n)) => size = n.trim().parse().unwrap_or(0),
                    Some(_) => {}
                    None => break,
                }
            }
            let mut words = first.split(' ');
            let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default().to_string());
            let mut body = vec![0; size];
            asked.read_exact(&mut body)?;
            let found = match method {
                "PUT" => {
                    kept.lock().unwrap().insert(path, body);
                    Some(Vec::new())
                }
                _ => kept.lock().unwrap().get(&path).cloned(),
            };
            let status = if found.is_some() { "200 OK" } else { "404 Not Found" };
            let found = found.unwrap_or_default();
            caller.write_all(
                format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", found.len()).as_bytes(),
            )?;
            caller.write_all(&found)
        });
    }
    Ok(())
}

fn run() -> Res<()> {
    let folders = Folders::find()?;
    let socket = folders.data.join("ask");
    let app = Arc::new(App::open_on(folders, network())?);
    app.start(|| {});
    let _ = fs::remove_file(&socket);
    for asked in UnixListener::bind(socket)?.incoming() {
        let (mut asked, app) = (asked?, app.clone());
        spawn(move || {
            let mut words = String::new();
            let _ = asked.read_to_string(&mut words);
            let words: Vec<&str> = words.split('\n').collect();
            let answer = obey(&app, &words).unwrap_or_else(|e| format!("error: {e}"));
            let _ = asked.write_all(answer.as_bytes());
        });
    }
    Ok(())
}

fn ask(words: &[&str]) -> Res<()> {
    let mut socket = UnixStream::connect(Folders::find()?.data.join("ask"))?;
    socket.write_all(words.join("\n").as_bytes())?;
    socket.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    socket.read_to_string(&mut answer)?;
    println!("{answer}");
    if answer.starts_with("error: ") { Err("that did not work".into()) } else { Ok(()) }
}

fn obey(app: &Arc<App>, words: &[&str]) -> Res<String> {
    Ok(match words {
        ["invite"] => app.invite()?,
        ["join", invite] => app.join(invite)?,
        ["remove", name] => {
            let found = app.computers().into_iter().find(|c| c.name == *name).ok_or("no such computer")?;
            app.remove(&found.id).map(|()| "removed".into())?
        }
        // As two people do it: this one looks until it sees a computer of this name, then calls it and types its code, or shows one.
        ["find", name, part @ ("call" | "wait"), limit] => {
            find(app, name, *part == "call", Duration::from_secs(number(limit)))?
        }
        ["stop"] => {
            app.stop();
            exit(0)
        }
        ["links"] => {
            let others = app.computers().into_iter().filter(|c| c.id != HERE);
            others.map(|c| format!("{} {:?}", c.name, app.link(&c.id))).collect::<Vec<_>>().join(", ")
        }
        // What the window would show of the follow-ups of a session.
        ["queue", session] => {
            let id = graph_id(app, session)?;
            format!("{:?}", app.detail(&id)?.queue.into_iter().map(|q| (q.text, q.failed)).collect::<Vec<_>>())
        }
        ["send", session, text] => {
            app.send(&graph_id(app, session)?, text, &Choice::default())?;
            "accepted".into()
        }
        ["flood", me, first, last, limit] => {
            flood(app, me, number(first)..=number(last), Duration::from_secs(number(limit)))?
        }
        _ => return Err("unknown order".into()),
    })
}

fn find(app: &App, name: &str, calls: bool, limit: Duration) -> Res<String> {
    let looking = app.look_nearby()?;
    let (begun, mut steps) = (Instant::now(), Vec::new());
    let mut wait = |what: &str, done: &dyn Fn(&Nearby) -> bool| {
        loop {
            let now = looking.now();
            if done(&now) {
                steps.push(format!("{what} after {:.1} s", begun.elapsed().as_secs_f32()));
                return Ok(now);
            }
            if matches!(now.step, Step::Failed(_)) || begun.elapsed() > limit {
                return Err(format!("not {what}, {}: {now:?}", steps.join(", ")));
            }
            sleep(BLINK);
        }
    };
    // Whoever types it reads it from the other one's screen.
    let screen = |name: &str| Path::new(ROOT).join(name).join("code");
    let code = if calls {
        let row = |now: &Nearby| now.found.iter().find(|row| row.name == name).cloned();
        let id = row(&wait("found", &|now| row(now).is_some())?).ok_or("it left")?.id;
        looking.connect(&id);
        wait("asked for a code", &|now| matches!(now.step, Step::Typing { .. }))?;
        let mut code = String::new();
        while code.is_empty() && begun.elapsed() < limit {
            sleep(BLINK);
            code = fs::read_to_string(screen(name)).unwrap_or_default();
        }
        looking.code(&code);
        code
    } else {
        let Step::Showing { code, .. } = wait("called", &|now| matches!(now.step, Step::Showing { .. }))?.step else {
            return Err("no code".into());
        };
        fs::write(screen(&app.nearby_name()?), &code)?;
        code
    };
    wait("connected", &|now| matches!(now.step, Step::Connected { .. }))?;
    Ok(format!("{code} {}", steps.join(", ")))
}

fn graph_id(app: &App, session: &str) -> Res<String> {
    let all = app.overview()?.sessions;
    Ok(all.iter().find(|s| s.id.ends_with(session)).ok_or("no such session")?.id.clone())
}

/// Sends numbered follow-ups to every open session of every other computer at once, and each again until it is accepted,
/// as a person would who reads the error. Says how often it was told what.
fn flood(app: &Arc<App>, me: &str, numbers: RangeInclusive<u64>, limit: Duration) -> Res<String> {
    let open =
        |id: &str| id.contains('@') && (id.ends_with("-8000-000000000000") || id.ends_with("-9000-000000000000"));
    let sessions: Vec<String> = app.overview()?.sessions.iter().filter(|s| open(&s.id)).map(|s| s.id.clone()).collect();
    let told: Arc<Mutex<BTreeMap<String, u64>>> = Arc::default();
    let begun = Instant::now();
    let senders: Vec<_> = sessions
        .iter()
        .map(|session| {
            let (app, told, me, session, numbers) =
                (app.clone(), told.clone(), me.to_string(), session.clone(), numbers.clone());
            spawn(move || {
                for i in numbers {
                    loop {
                        let told_now = match app.send(&session, &format!("{me} number {i}"), &Choice::default()) {
                            Ok(_) => "accepted".to_string(),
                            Err(e) => e,
                        };
                        *told.lock().unwrap().entry(told_now.clone()).or_default() += 1;
                        if told_now == "accepted" {
                            break;
                        }
                        if begun.elapsed() > limit {
                            return;
                        }
                        sleep(Duration::from_secs(1));
                    }
                }
            })
        })
        .collect();
    senders.into_iter().for_each(|s| drop(s.join()));
    let told = told.lock().unwrap();
    let told: Vec<_> = told.iter().map(|(what, times)| format!("{times} x {what}")).collect();
    Ok(format!("{} sessions, {:.1} s: {}", sessions.len(), begun.elapsed().as_secs_f32(), told.join(" | ")))
}

// Looking at all graphs from outside. They are opened to read only, while their engines run.

#[derive(Default)]
struct Seen {
    id: String,
    /// The others in the team by key.
    team: BTreeSet<String>,
    /// By the key of the owner: how many rows, and the sum of their hashes.
    rows: HashMap<String, (u64, u64)>,
    /// It has read its own newest messages.
    current: bool,
}

fn look(name: &str) -> Res<Seen> {
    let data = home(name).join("data");
    let key: [u8; 32] = fs::read(data.join("machine.key"))?.try_into().map_err(|_| "no key yet")?;
    let mut seen = Seen { id: SecretKey::from_bytes(&key).public().to_string(), ..Seen::default() };
    let mut db = Connection::open_with_flags(data.join("graph.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let db = db.transaction()?;
    let mut owners = HashMap::from([(String::new(), seen.id.clone())]);
    let mut all = db.prepare("SELECT n, id, removed FROM computer")?;
    let mut all = all.query([])?;
    while let Some(r) = all.next()? {
        owners.insert(r.get::<_, i64>(0)?.to_string(), r.get(1)?);
        if !r.get::<_, bool>(2)? {
            seen.team.insert(r.get(1)?);
        }
    }
    let mut add = |id: &str, row: &[&str]| {
        let (n, id) = plain(id);
        let kind = id.split(':').next().unwrap_or_default();
        if !(["session", "message", "commit", "subagent", "submessage"].contains(&kind)
            || id.starts_with("project:local/"))
        {
            return;
        }
        let mut hash = DefaultHasher::new();
        (&id, row).hash(&mut hash);
        let sum = seen.rows.entry(owners.get(&n).cloned().unwrap_or(n)).or_default();
        *sum = (sum.0 + 1, sum.1.wrapping_add(hash.finish()));
    };
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    let mut nodes = db.prepare("SELECT id, label, body, at FROM node")?;
    let mut nodes = nodes.query([])?;
    let newest = fs::read_to_string(home(name).join("newest")).unwrap_or_default();
    let mut unread: Vec<&str> = newest.lines().collect();
    while let Some(r) = nodes.next()? {
        let (id, body) = (text(r, 0)?, text(r, 2)?);
        if !id.contains(":@") {
            unread.retain(|text| !body.starts_with(text));
        }
        add(&id, &[&text(r, 1)?, &body, &text(r, 3)?]);
    }
    let mut edges = db.prepare("SELECT src, rel, dst, at FROM edge WHERE rel <> 'from'")?;
    let mut edges = edges.query([])?;
    while let Some(r) = edges.next()? {
        add(&text(r, 0)?, &[&text(r, 1)?, &plain(&text(r, 2)?).1, &text(r, 3)?]);
    }
    seen.current = unread.is_empty();
    Ok(seen)
}

/// `session:@2/<id>` is session `<id>` of the computer with number 2 here.
fn plain(id: &str) -> (String, String) {
    match id.split_once(":@").and_then(|(kind, rest)| Some((kind, rest.split_once('/')?))) {
        Some((kind, (n, rest))) => (n.into(), format!("{kind}:{rest}")),
        None => (String::new(), id.into()),
    }
}

/// Waits until every computer knows exactly the others named here, and until all hold the same rows. `since` is when the
/// clock starts, in seconds since 1970. One with a ~ before its name only has to be known: it is not running.
fn compare(since: &str, limit: u64, names: &[&str]) -> Res<()> {
    let since = UNIX_EPOCH + Duration::from_secs_f64(since.parse()?);
    let passed = || since.elapsed().unwrap_or_default().as_secs_f64();
    let mut known = None;
    loop {
        let all: Vec<_> = names.iter().map(|name| look(name.trim_start_matches('~'))).collect();
        let (mut strangers, mut missing) = (Vec::new(), Vec::new());
        let ids: Vec<Option<&str>> = all.iter().map(|seen| Some(seen.as_ref().ok()?.id.as_str())).collect();
        for (i, seen) in all.iter().enumerate().filter(|(i, _)| !names[*i].starts_with('~')) {
            let seen = match seen {
                Ok(seen) => seen,
                Err(e) => {
                    strangers.push(format!("{} cannot be read: {e}", names[i]));
                    continue;
                }
            };
            for (j, id) in ids.iter().enumerate().filter(|(j, _)| *j != i) {
                // Without a key it never had a team.
                let Some(id) = id else { continue };
                if !seen.team.contains(*id) {
                    strangers.push(format!("{} does not know {}", names[i], names[j]));
                    continue;
                }
                if names[j].starts_with('~') {
                    continue;
                }
                let (has, right) =
                    (seen.rows.get(*id).copied(), all[j].as_ref().ok().and_then(|o| o.rows.get(*id).copied()));
                if has != right {
                    let count = |rows: Option<(u64, u64)>| rows.unwrap_or_default().0;
                    missing.push(format!("{} has {} of {} rows of {}", names[i], count(has), count(right), names[j]));
                }
            }
            if !seen.current {
                missing.push(format!("{} has not read its own newest messages", names[i]));
            }
            let extra = seen.team.iter().filter(|id| !ids.contains(&Some(id.as_str()))).count();
            if extra > 0 {
                strangers.push(format!("{} still has {extra} others in its team", names[i]));
            }
        }
        if strangers.is_empty() && known.is_none() {
            known = Some(passed());
        }
        if strangers.is_empty() && missing.is_empty() {
            let rows: u64 = all[0].as_ref().map(|s| s.rows.values().map(|r| r.0).sum()).unwrap_or_default();
            println!(
                "everyone knows everyone after {:.1} s, all in step after {:.1} s ({} computers, {rows} rows each)",
                known.unwrap_or_default(),
                passed(),
                names.len()
            );
            return Ok(());
        }
        if passed() > limit as f64 {
            let known = known
                .map_or("not everyone knows everyone".into(), |at| format!("everyone knew everyone after {at:.1} s"));
            strangers.append(&mut missing);
            let more = strangers.len().saturating_sub(8);
            strangers.truncate(8);
            let more = if more > 0 { format!("; and {more} more") } else { String::new() };
            return Err(format!("NOT IN STEP after {:.0} s, {known}: {}{more}", passed(), strangers.join("; ")).into());
        }
        sleep(BLINK);
    }
}

/// How many rows of `owner` the computer `reader` has.
fn held(reader: &str, owner: &str) -> Res<u64> {
    let owner = look(owner)?.id;
    Ok(look(reader)?.rows.get(&owner).map_or(0, |rows| rows.0))
}

fn until_held(reader: &str, owner: &str, rows: u64, limit: u64) -> Res<()> {
    let begun = Instant::now();
    while held(reader, owner).unwrap_or(0) < rows {
        if begun.elapsed().as_secs() > limit {
            return Err(format!("{reader} never had {rows} rows of {owner}").into());
        }
        sleep(Duration::from_millis(50));
    }
    println!(
        "{reader} has {} rows of {owner} at {:.1}",
        held(reader, owner)?,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64()
    );
    Ok(())
}

fn until_received(count: u64, limit: u64, names: &[&str]) -> Res<()> {
    let begun = Instant::now();
    loop {
        match received(count, names) {
            Ok(total) => {
                println!(
                    "all {total} follow-ups arrived once and in order, the last {:.1} s after all were written",
                    begun.elapsed().as_secs_f32()
                );
                return Ok(());
            }
            Err(e) if begun.elapsed().as_secs() > limit => return Err(e),
            Err(_) => sleep(BLINK),
        }
    }
}

/// How many follow-ups of one computer the agents of the others were given.
fn arrived(from: &str, names: &[&str]) -> Res<()> {
    let all: String =
        names.iter().map(|name| fs::read_to_string(home(name).join("received")).unwrap_or_default()).collect();
    println!("{}", all.matches(&format!("{from} number ")).count());
    Ok(())
}

fn read_only(name: &str) -> Res<Connection> {
    Ok(Connection::open_with_flags(home(name).join("data/graph.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?)
}

fn queued(name: &str) -> Res<()> {
    let db = read_only(name)?;
    let mut all = db.prepare("SELECT status || ' ' || count(*) FROM follow_up GROUP BY status")?;
    let all: Vec<String> = all.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    println!("{}", all.join(", "));
    Ok(())
}

/// Fails unless `to` took and answered a follow-up of which `from` does not know that it arrived.
fn answer_lost(from: &str, to: &str) -> Res<()> {
    let sql = "SELECT request FROM follow_up WHERE status = 'sending' AND computer = ?1";
    let sending: Option<String> = read_only(from)?.query_row(sql, [look(to)?.id], |r| r.get(0)).optional()?;
    let sql = "SELECT EXISTS (SELECT 1 FROM request WHERE peer = ?1 AND id = ?2 AND reply IS NOT NULL)";
    let taken: bool = read_only(to)?.query_row(sql, [Some(look(from)?.id), sending], |r| r.get(0))?;
    if taken { Ok(()) } else { Err("no answer was lost".into()) }
}

fn check(name: &str) -> Res<()> {
    let said: String = read_only(name)?.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if said == "ok" { Ok(()) } else { Err(said.into()) }
}

/// Every line the programs printed, without the numbers and names that make equal ones differ.
fn logs(names: &[&str]) -> Res<()> {
    let mut lines: BTreeMap<String, u64> = BTreeMap::new();
    for name in names {
        for line in fs::read_to_string(home(name).join("log")).unwrap_or_default().lines() {
            let words = line
                .split(' ')
                .map(|w| if w.starts_with('c') && w[1..].starts_with(|c: char| c.is_ascii_digit()) { "cN" } else { w });
            *lines.entry(words.collect::<Vec<_>>().join(" ")).or_default() += 1;
        }
    }
    lines.iter().for_each(|(line, times)| println!("{times} x {line}"));
    Ok(())
}

/// Checks what the stand-in agents wrote down: from every other computer 1 to `count`, each once and in order.
fn received(count: u64, names: &[&str]) -> Res<u64> {
    let (mut wrong, mut total) = (Vec::new(), 0);
    for name in names {
        let mut got: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
        for line in fs::read_to_string(home(name).join("received")).unwrap_or_default().lines() {
            let (session, text): (String, String) = serde_json::from_str(line)?;
            let last = text.lines().last().unwrap_or_default();
            if let Some((from, i)) = last.split_once(" number ") {
                got.entry((from.into(), session)).or_default().push(i.parse()?);
                total += 1;
            }
        }
        for from in names.iter().filter(|from| *from != name) {
            let kinds: Vec<_> = got.iter().filter(|((sender, _), _)| sender == from).collect();
            if kinds.len() != 2 {
                wrong.push(format!("{name} got follow-ups of {from} in {} of 2 sessions", kinds.len()));
            }
            for ((_, session), numbers) in kinds {
                if **numbers != (1..=count).collect::<Vec<_>>() {
                    wrong.push(format!("{name} got from {from} in {}: {numbers:?}", &session[14..18]));
                }
            }
        }
    }
    let expected = names.len() * (names.len() - 1) * 2 * count as usize;
    if wrong.is_empty() {
        Ok(total)
    } else {
        Err(format!("{total} of {expected} follow-ups arrived: {}", wrong.join("; ")).into())
    }
}
