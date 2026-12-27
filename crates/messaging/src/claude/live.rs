//! What a Claude Code session does at this moment. Claude Code tells the mod, the mod tells its child, and the child passes
//! it on to a page of AgentMind that is open. It holds the conversation, so it never gets into a file: a file only says
//! where the page listens on this computer, and holds a word from each side by which they know one another.

use super::asked::wants;
use crate::local::{LIMIT, Timed, Until, connect, wait};
use crate::{Res, Tell, plugin_alive, signal};
use agentmind::live::{Did, now, uses};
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
    // The one before it can end only now, and must not take the file from its successor.
    if !tell(None) {
        return Ok(true);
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
        let row = serde_json::from_str::<Value>(&line(&mut stream)?);
        // The child of an older AgentMind says a little more in the beginning when several pages listen.
        let row = if told.is_none() { row.unwrap_or_default() } else { row? };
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
    /// Its line in the file.
    line: String,
    ours: String,
    theirs: String,
}

/// The lines of all pages, the newest first. The same session can be open here and on another device, whose page is followed from here too.
static DOORS: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Writes the lines for one session, and nothing that a killed AgentMind left there. The child never sees half of them.
fn write(file: &Path, doors: &[(PathBuf, String)]) -> Res<()> {
    let lines: Vec<&str> = doors.iter().filter(|(of, _)| of == file).map(|(_, line)| line.as_str()).collect();
    if lines.is_empty() {
        return Ok(std::fs::remove_file(file)?);
    }
    let new = file.with_extension("live-new");
    let _ = std::fs::remove_file(&new);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(lines.join("\n").as_bytes())?;
    Ok(std::fs::rename(new, file)?)
}

impl Door {
    fn open(file: PathBuf) -> Res<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let words = "SELECT lower(hex(randomblob(16))), lower(hex(randomblob(16)))";
        let (ours, theirs): (String, String) =
            Connection::open_in_memory()?.query_row(words, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let line = format!("{} {ours} {theirs}", listener.local_addr()?);
        let mut doors = held(&DOORS);
        doors.insert(0, (file.clone(), line.clone()));
        let written = write(&file, &doors);
        drop(doors);
        let door = Self { file, listener, line, ours, theirs };
        written.map(|()| door)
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
        let mut doors = held(&DOORS);
        doors.retain(|(_, line)| *line != self.line);
        let _ = write(&self.file, &doors);
    }
}

/// The side of the child: the pages that follow its session, if there are any.
#[derive(Clone)]
pub struct Page {
    file: PathBuf,
    now: Arc<Mutex<Now>>,
}

#[derive(Default)]
struct Now {
    /// What the file said when it was last looked at.
    said: String,
    /// Each with its line in the file.
    streams: Vec<(String, Stream)>,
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
            now.streams.retain(|(door, _)| said.lines().any(|line| line == door));
            let before = now.streams.len();
            for door in said.lines() {
                if now.streams.iter().all(|(known, _)| known != door) {
                    now.streams.extend(greet(door).map(|stream| (door.to_string(), stream)));
                }
            }
            now.said = said;
            // Then the mod tells all again, and each page begins anew.
            if now.streams.len() > before {
                now.live = true;
                return Some("live");
            }
        }
        let over = now.live && now.streams.is_empty();
        now.live &= !over;
        over.then_some("quiet")
    }

    pub fn pass(&self, told: &[u8]) {
        held(&self.now).streams.retain_mut(|(_, stream)| {
            stream.get_mut().until(Instant::now() + LIMIT);
            stream.get_mut().write_all(&[told, b"\n"].concat()).is_ok()
        });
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
pub(super) struct Told {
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
    pub(super) fn row(&mut self, row: &Value) -> Vec<Did> {
        let text = |name: &str| row[name].as_str().unwrap_or_default().to_string();
        let mut out = Vec::new();
        match row["kind"].as_str().unwrap_or_default() {
            "rested" => out.push(Did::Rested),
            "began" => {
                out.push(Did::Began);
                // Without a name this Claude Code cannot stop a turn from a mod.
                out.extend(row["turn"].as_str().map(|turn| Did::Turn(turn.into())));
            }
            "asks" => out.push(Did::Wants(wants(&text("id"), row))),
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
mod tests;
