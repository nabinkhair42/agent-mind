//! What a Claude Code session does at this moment. Claude Code tells the mod, the mod tells its child, and the child passes
//! it on to a page of AgentMind that is open. It holds the conversation, so it never gets into a file: a file only says
//! where the page listens on this computer, and holds a word from each side by which they know one another.

use crate::local::{LIMIT, Timed, Until, connect, wait};
use crate::{Res, Tell, plugin_alive, signal};
use agentmind::live::{Did, now, permission, uses};
use agentmind::store::held;
use rusqlite::Connection;
use serde_json::Value;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One line can hold a whole piece of an answer.
const LARGEST: u64 = 1 << 20;
/// For the first words of both sides.
const GREETING: Duration = Duration::from_secs(1);

type Stream = BufReader<Timed<TcpStream>>;

/// Follows an open session. It has no stream without the mod, and neither has a sub-agent.
pub fn listen(data: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    let ends = Instant::now() + LIMIT;
    // A session that was just started is open before its mod is there.
    while !plugin_alive(data, session) {
        if !tell(None) {
            return Ok(true);
        }
        if Instant::now() > ends {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let door = Door::open(signal(data, session, "live"))?;
    let ends = Instant::now() + LIMIT;
    let mut stream = loop {
        if let Some(stream) = door.answer()? {
            break stream;
        }
        if !tell(None) {
            return Ok(true);
        }
        // An older Claude Code, where the mod has no child.
        if Instant::now() > ends {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut told: Option<Told> = None;
    while wait(&mut stream, Duration::MAX, || tell(None))? {
        let row: Value = serde_json::from_str(&line(&mut stream)?)?;
        if row["kind"] == "rested" {
            told = Some(Told::default());
        }
        // What comes before belongs to another page.
        let Some(told) = &mut told else { continue };
        let at = row["at"].as_f64().map_or_else(now, |ms| (ms / 1000.) as i64);
        if !told.row(&row).into_iter().all(|did| tell(Some((did, at)))) {
            return Ok(true);
        }
    }
    Ok(true)
}

fn line(stream: &mut Stream) -> Res<String> {
    let mut line = String::new();
    stream.by_ref().take(LARGEST).read_line(&mut line)?;
    line.pop().filter(|end| *end == '\n').ok_or("the session ended, or said too much at once")?;
    Ok(line)
}

/// Where a page listens, for as long as it does.
struct Door {
    file: PathBuf,
    listener: TcpListener,
    ours: String,
    theirs: String,
}

impl Door {
    fn open(file: PathBuf) -> Res<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let words = "SELECT lower(hex(randomblob(16))), lower(hex(randomblob(16)))";
        let (ours, theirs): (String, String) =
            Connection::open_in_memory()?.query_row(words, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let _ = std::fs::remove_file(&file); // Left behind by one that was killed.
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let text = format!("{} {ours} {theirs}", listener.local_addr()?);
        let door = Self { file, listener, ours, theirs };
        options.open(&door.file)?.write_all(text.as_bytes())?;
        Ok(door)
    }

    /// The child of the mod, once it is there. Any program here can knock.
    fn answer(&self) -> Res<Option<Stream>> {
        let stream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        stream.set_nonblocking(false)?;
        let mut stream = BufReader::new(Timed::new(stream, Instant::now() + GREETING)?);
        let greeted = writeln!(stream.get_mut(), "{}", self.ours).is_ok()
            && line(&mut stream).is_ok_and(|word| word == self.theirs);
        Ok(greeted.then_some(stream))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The side of the child: the page that follows its session, if there is one.
#[derive(Clone)]
pub struct Page {
    file: PathBuf,
    now: Arc<Mutex<Now>>,
}

#[derive(Default)]
struct Now {
    /// What the file said when it was last looked at.
    said: String,
    stream: Option<Stream>,
    /// The mod tells what the session does.
    live: bool,
}

impl Page {
    pub fn new(file: PathBuf) -> Self {
        Self { file, now: Arc::default() }
    }

    /// What to say to the mod, when that is new: `live` when a page wants to hear all, and `quiet` when none does any more.
    pub fn look(&self) -> Option<&'static str> {
        let said = std::fs::read_to_string(&self.file).unwrap_or_default();
        let mut now = held(&self.now);
        if said != now.said {
            now.stream = greet(&said);
            now.said = said;
            now.live |= now.stream.is_some();
            if now.stream.is_some() {
                return Some("live");
            }
        }
        let over = now.live && now.stream.is_none();
        now.live &= !over;
        over.then_some("quiet")
    }

    pub fn pass(&self, told: &[u8]) {
        let mut now = held(&self.now);
        let Some(stream) = &mut now.stream else { return };
        stream.get_mut().until(Instant::now() + LIMIT);
        if stream.get_mut().write_all(&[told, b"\n"].concat()).is_err() {
            now.stream = None;
        }
    }
}

/// Another program can listen there when AgentMind was killed, so the other side has to know its word first.
fn greet(said: &str) -> Option<Stream> {
    let mut words = said.split(' ');
    let (address, theirs, ours) = (words.next()?, words.next()?, words.next()?);
    let mut stream = BufReader::new(connect(address, Instant::now() + GREETING).ok()?);
    (line(&mut stream).ok()? == theirs).then_some(())?;
    writeln!(stream.get_mut(), "{ours}").ok()?;
    Some(stream)
}

/// Makes one picture of the pieces of an answer.
#[derive(Default)]
struct Told {
    /// Which answer of the turn it is.
    step: u64,
    /// The part that is being written. The next one ends it.
    open: Option<Part>,
    /// The tools of this answer. The next answer comes when all of them are done.
    tools: Vec<String>,
}

enum Part {
    Text(String),
    /// With its input, which comes in pieces of JSON.
    Tool {
        id: String,
        name: String,
        input: String,
    },
}

impl Told {
    fn row(&mut self, row: &Value) -> Vec<Did> {
        let text = |name: &str| row[name].as_str().unwrap_or_default().to_string();
        let mut out = Vec::new();
        match row["kind"].as_str().unwrap_or_default() {
            "rested" => out.push(Did::Rested),
            "began" => {
                out.push(Did::Began);
                // Without a name this Claude Code cannot stop a turn from a mod.
                out.extend(row["turn"].as_str().map(|turn| Did::Turn(turn.into())));
            }
            "asks" => out.push(Did::Wants(permission(&text("id"), &text("name"), &row["input"]))),
            "answered" => out.push(Did::Ends(text("id"))),
            "word" => out.push(Did::Word(text("text"))),
            "step" => {
                self.end(&mut out);
                out.extend(self.tools.drain(..).map(Did::Ends));
                self.step = row["step"].as_u64().unwrap_or_default();
            }
            kind @ ("thinking" | "text") => {
                let (id, text) = (format!("{}/{}", self.step, row["index"]), text("text"));
                let more = matches!(&self.open, Some(Part::Text(open)) if *open == id);
                if !more {
                    self.end(&mut out);
                    self.open = Some(Part::Text(id.clone()));
                }
                out.push(if kind == "text" { Did::Says { id, text, more } } else { Did::Thinks { id, text, more } });
            }
            "tool" => {
                self.end(&mut out);
                let (id, name) = (text("id"), text("name"));
                out.push(uses(&id, &name, &Value::Null));
                self.tools.push(id.clone());
                self.open = Some(Part::Tool { id, name, input: String::new() });
            }
            "input" => {
                if let Some(Part::Tool { input, .. }) = &mut self.open {
                    *input += &text("json");
                }
            }
            "stop" => self.end(&mut out),
            "over" => {
                *self = Self::default();
                out.push(Did::Over);
            }
            _ => {}
        }
        out
    }

    fn end(&mut self, out: &mut Vec<Did>) {
        out.extend(self.open.take().map(|part| match part {
            Part::Text(id) => Did::Ends(id),
            Part::Tool { id, name, input } => uses(&id, &name, &serde_json::from_str(&input).unwrap_or_default()),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::live::{Doing, Turn};
    use agentmind::steps::Kind;
    use serde_json::json;

    #[test]
    fn an_answer_in_pieces_makes_one_picture() {
        let (mut told, mut turn) = (Told::default(), Turn::default());
        assert_eq!(told.row(&json!({ "kind": "word", "text": "Calculating…" })), [Did::Word("Calculating…".into())]);
        let mut take = |row: Value| {
            told.row(&row).into_iter().for_each(|did| turn.take(did, 100));
            let live = turn.live(100);
            (live.doing, live.thought, live.words)
        };
        take(json!({ "kind": "rested" }));
        assert_eq!(take(json!({ "kind": "began", "turn": "t1" })).0, Some(Doing::Works));
        take(json!({ "kind": "step", "step": 0 }));
        take(json!({ "kind": "thinking", "index": 0, "text": "I look " }));
        assert_eq!(
            take(json!({ "kind": "thinking", "index": 0, "text": "first.\n" })),
            (Some(Doing::Thinks(String::new())), "I look first.".into(), vec![])
        );
        take(json!({ "kind": "text", "index": 1, "text": "One\n" }));
        assert_eq!(take(json!({ "kind": "text", "index": 1, "text": "Two\n" })).2, ["One\nTwo"]);
        assert_eq!(
            take(json!({ "kind": "tool", "index": 2, "id": "t", "name": "Read" })).0,
            Some(Doing::Uses(Kind::Read, String::new()))
        );
        take(json!({ "kind": "input", "index": 2, "json": r#"{"file_path":"/shop/"# }));
        take(json!({ "kind": "input", "index": 2, "json": r#"cart.rs"}"# }));
        assert_eq!(take(json!({ "kind": "stop" })).0, Some(Doing::Uses(Kind::Read, "cart.rs".into())));
        assert_eq!(take(json!({ "kind": "step", "step": 1 })).0, Some(Doing::Works));
        // The same place in the next answer is another text.
        assert_eq!(take(json!({ "kind": "text", "index": 1, "text": "Three\n" })).2, ["One\nTwo", "Three"]);
        assert_eq!(take(json!({ "kind": "over" })).0, None);
    }

    #[test]
    fn a_page_hears_the_child_while_it_is_open_and_nobody_else() {
        let data = std::env::temp_dir().join(format!("agentmind-claude-live-{}", std::process::id()));
        std::fs::create_dir_all(data.join("claude")).unwrap();
        assert!(!listen(&data, "s1", &mut |_| true).unwrap(), "without the mod there is no stream");
        // The session was just started again, and its mod comes a moment after the page began to listen.
        let alive = signal(&data, "s1", "alive");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            std::fs::write(alive, "").unwrap();
        });
        let page = Page::new(signal(&data, "s1", "live"));
        // One that was killed left its file, and somebody else listens there now.
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        std::fs::write(&page.file, format!("{} a b", other.local_addr().unwrap())).unwrap();
        let stranger = std::thread::spawn(move || {
            let mut stream = other.accept().unwrap().0;
            stream.write_all(b"hello\n").unwrap();
            let mut heard = Vec::new();
            let _ = stream.read_to_end(&mut heard);
            heard
        });
        assert_eq!(page.look(), None);
        assert_eq!(stranger.join().unwrap(), b"");

        let child = page.clone();
        let (said, says) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while said.send(child.look()).is_ok() {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let mut heard = Vec::new();
        let went = listen(&data, "s1", &mut |did| {
            if says.try_iter().any(|word| word == Some("live")) {
                for row in [
                    json!({ "kind": "text", "index": 0, "text": "of another page" }),
                    json!({ "kind": "rested" }),
                    json!({ "kind": "began", "at": 5000 }),
                ] {
                    page.pass(row.to_string().as_bytes());
                }
            }
            heard.extend(did);
            heard.len() < 2
        });
        assert!(went.unwrap());
        assert_eq!((heard.remove(0).0, heard.remove(0)), (Did::Rested, (Did::Began, 5)));
        assert!(!page.file.exists());
        assert!(std::iter::from_fn(|| says.recv_timeout(LIMIT).ok()).take(500).any(|word| word == Some("quiet")));
        drop(says);
        std::fs::remove_dir_all(data).unwrap();
    }
}
