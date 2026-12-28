//! Where the agents keep their transcripts, and how one is opened.

use crate::{cline, cursor, grok, kiro, rollout};
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
    Copilot,
    Antigravity,
    Kiro,
    Cursor,
    /// Grok Build, the command line. Its app is Cursor's under a new name.
    Grok,
    Cline,
}

impl Agent {
    pub const ALL: [Self; 9] = [
        Self::Claude,
        Self::Codex,
        Self::OpenCode,
        Self::Copilot,
        Self::Antigravity,
        Self::Kiro,
        Self::Cursor,
        Self::Grok,
        Self::Cline,
    ];

    /// As other computers know it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Copilot => "copilot",
            Self::Antigravity => "antigravity",
            Self::Kiro => "kiro",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
            Self::Cline => "cline",
        }
    }

    /// As its maker calls it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Copilot => "GitHub Copilot",
            Self::Antigravity => "Antigravity",
            Self::Kiro => "Kiro",
            Self::Cursor => "Cursor",
            Self::Grok => "Grok Build",
            Self::Cline => "Cline",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.name() == name)
    }

    /// The agent whose transcript a `source` row names. Only Codex names its files `rollout-…`, Kiro, Grok Build and Cursor are
    /// known by their folders, the others have one file name each, and OpenCode's rows name its database.
    pub fn of_source(path: &str) -> Self {
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        match file {
            _ if file.starts_with("rollout-") => Self::Codex,
            _ if kiro::owns(path) => Self::Kiro,
            _ if grok::owns(path) => Self::Grok,
            _ if cline::owns(path) => Self::Cline,
            _ if cursor::owns(path) => Self::Cursor,
            "events.jsonl" => Self::Copilot,
            "transcript.jsonl" | "transcript_full.jsonl" => Self::Antigravity,
            _ if file.starts_with("opencode.db") => Self::OpenCode,
            _ => Self::Claude,
        }
    }
}

/// The folders Antigravity's programs have in Google's.
pub const ANTIGRAVITY: [&str; 3] = ["antigravity", "antigravity-cli", "antigravity-ide"];

/// In the agents' home folders, for Cline in its folder of sessions. A session comes before its subagents, which sit in
/// a folder named after it. A missing folder just means that agent is not installed.
pub fn transcripts(homes: &[(Agent, &Path)]) -> Vec<(Agent, PathBuf)> {
    let mut found = Vec::new();
    for &(agent, home) in homes {
        match agent {
            Agent::Claude => collect(&home.join("projects"), agent, 0, &mut found),
            Agent::Codex => collect(&home.join("sessions"), agent, 0, &mut found),
            Agent::Copilot => collect(&home.join("session-state"), agent, 0, &mut found),
            // The App, the command line and the editor each keep their own folder under `~/.gemini`.
            Agent::Antigravity => {
                for app in ANTIGRAVITY {
                    collect(&home.join(app).join("brain"), agent, 0, &mut found);
                }
            }
            Agent::Kiro => collect(&home.join("sessions"), agent, 0, &mut found),
            Agent::Cursor => cursor::logs(home).for_each(|logs| collect(&logs, agent, 0, &mut found)),
            Agent::Grok => std::iter::once(grok::sessions(home))
                .chain(grok::logs(home))
                .for_each(|logs| collect(&logs, agent, 0, &mut found)),
            Agent::Cline => collect(home, agent, 0, &mut found),
            Agent::OpenCode => {} // A database, read by `crate::opencode`.
        }
    }
    found.sort_by(|a, b| a.1.as_os_str().cmp(b.1.as_os_str()));
    found
}

fn collect(dir: &Path, agent: Agent, depth: u8, out: &mut Vec<(Agent, PathBuf)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if wanted_folder(agent, &entry.file_name(), depth) {
                collect(&path, agent, depth + 1, out);
            }
        } else if wanted_file(agent, &path, depth) && (entry.file_type().is_ok_and(|t| t.is_file()) || path.exists()) {
            // A link can point at a transcript that is gone.
            out.push((agent, path));
        }
    }
}

/// Whether a transcript can lie in a folder or below it. The agents keep thousands of others there, such as copies of files
/// and long outputs, and all of this is looked through every second or so.
fn wanted_folder(agent: Agent, name: &OsStr, depth: u8) -> bool {
    match (agent, depth) {
        (Agent::Claude, 2) => name == "subagents",
        (Agent::Claude, _) => depth < 8,
        (Agent::Antigravity, 1) => name == ".system_generated",
        (Agent::Antigravity, 2) => name == "logs",
        (Agent::Copilot | Agent::Cline, _) => depth < 1,
        (Agent::Cursor, _) => depth < 2,
        // The folder of a sub-agent has its id. Version 1 has others there, with what commands printed.
        (Agent::Grok, 2) => name.len() == 36,
        (Agent::Grok, _) => depth < 2,
        (Agent::Codex | Agent::Kiro | Agent::Antigravity, _) => depth < 3,
        (Agent::OpenCode, _) => false,
    }
}

/// Where each agent keeps a session's transcript, counted in folders below its sessions folder.
fn wanted_file(agent: Agent, path: &Path, depth: u8) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let jsonl = name.ends_with(".jsonl");
    match agent {
        Agent::Claude => jsonl && (depth == 1 || parent_session(path).is_some()),
        Agent::Codex => depth == 3 && (jsonl || (packed(path) && !plain(path).exists())),
        // `session-state/<id>/events.jsonl`. Archives an unusual setting makes, `events.N.jsonl`, are left out.
        Agent::Copilot => depth == 1 && name == "events.jsonl",
        // `brain/<id>/.system_generated/logs/transcript.jsonl`. The file beside it holds the same rows, uncut.
        Agent::Antigravity => {
            depth == 3
                && (name == "transcript_full.jsonl"
                    || (name == "transcript.jsonl" && !path.with_file_name("transcript_full.jsonl").exists()))
        }
        Agent::Kiro => kiro::wanted_file(path, depth),
        Agent::Cursor => cursor::wanted_file(path, depth),
        Agent::Grok => grok::wanted_file(path, depth),
        Agent::Cline => cline::wanted_file(path, depth),
        Agent::OpenCode => false,
    }
}

/// A file beside a transcript is written anew each time, so it can be caught half written. Then what is known stays.
pub(crate) fn read_json(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Codex compresses a transcript after a week without use, and unpacks it again when its session goes on.
pub(crate) fn packed(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".jsonl.zst")
}

/// The name a transcript has when it is not compressed. The graph knows it by this one.
pub(crate) fn plain(path: &Path) -> PathBuf {
    if packed(path) { path.with_extension("") } else { path.to_path_buf() }
}

/// The text of a transcript, compressed or not, from `offset` on. One of Codex comes with the part of another transcript
/// that it goes on from, and one of Cline as rows.
pub fn open(path: &Path, offset: u64) -> io::Result<Box<dyn BufRead>> {
    if let Some(rows) = cline::open(path, offset)? {
        return Ok(rows);
    }
    rollout::open(path, offset)?.map_or_else(|| open_alone(path, offset), Ok)
}

/// The text of one file.
pub(crate) fn open_alone(path: &Path, offset: u64) -> io::Result<Box<dyn BufRead>> {
    let mut file = File::open(path)?;
    if !packed(path) {
        file.seek(SeekFrom::Start(offset))?;
        return Ok(Box::new(BufReader::with_capacity(1 << 16, file)));
    }
    let frame = StreamingDecoder::new(BufReader::new(file)).map_err(damaged)?;
    let mut text = BufReader::with_capacity(1 << 16, Unpacked { frame, left: UNPACKED });
    io::copy(&mut text.by_ref().take(offset), &mut io::sink())?;
    Ok(Box::new(text))
}

/// Most bytes one compressed transcript may unpack to, because a tiny file can claim terabytes.
pub(super) const UNPACKED: u64 = 1 << 30;

pub(super) struct Unpacked<R: Read> {
    pub(super) frame: StreamingDecoder<R, FrameDecoder>,
    pub(super) left: u64,
}

impl<R: BufRead> Read for Unpacked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.frame.read(buf).map_err(damaged)?;
        self.left = self.left.checked_sub(n as u64).ok_or_else(|| damaged("it unpacks to too much text"))?;
        if n == 0 && !buf.is_empty() && !self.frame.get_mut().fill_buf()?.is_empty() {
            return Err(damaged("it goes on after its end")); // Codex writes one frame.
        }
        Ok(n)
    }
}

fn damaged(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// For a subagent's transcript, `…/<session>/subagents/…/agent-x.jsonl`, the session that started it.
pub(crate) fn parent_session(path: &Path) -> Option<String> {
    let folder = path.ancestors().find(|a| a.file_name().is_some_and(|n| n == "subagents"))?.parent()?;
    Some(folder.file_name()?.to_string_lossy().into_owned())
}

pub(crate) fn session_id(agent: Agent, plain: &Path) -> String {
    let folder = |n: usize| {
        plain.ancestors().nth(n).and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
    };
    match agent {
        // `session-state/<id>/events.jsonl`
        Agent::Copilot => folder(1),
        // `brain/<id>/.system_generated/logs/transcript.jsonl`
        Agent::Antigravity => folder(3),
        Agent::Kiro => kiro::session_id(plain),
        Agent::Grok => grok::session_id(plain),
        Agent::Cline => cline::session_id(plain),
        Agent::Codex if let Some(session) = rollout::edited(plain) => session,
        _ => {
            let stem = plain.file_stem().unwrap_or_default().to_string_lossy();
            // Codex names files rollout-<time>-<uuid>; Claude uses the bare uuid.
            stem.get(stem.len().saturating_sub(36)..).unwrap_or(&stem).to_string()
        }
    }
}
