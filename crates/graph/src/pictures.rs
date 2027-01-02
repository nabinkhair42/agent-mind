//! The secret filter cannot read a picture, so the graph only knows how many a person sent, as signs before the words.
//! The picture stays in the agent's transcript and is read there when somebody looks at it.
//!
//! A picture that the person puts into the prompt box here is first copied into our data folder, and the text for the
//! agent names the copy on a line of its own, see [`with`]. The path never leaves this computer: [`noted`] makes such a
//! line a sign. How a copy gets to another computer is in [`crate::attached`].

pub mod heic;

use crate::attached::{self, THEIRS};
use crate::error::Res;
use crate::ingest::{Agent, open};
use crate::{opencode, steps};
use regex::bytes::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::borrow::Cow;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

const SIGN: &str = "[Picture]";
/// Longest row that is read, in bytes. An agent takes a few MB at most.
const ROW: u64 = 200_000_000;
pub(crate) const LINE: &str = "Picture: ";
pub(crate) const OURS: &str = r"agentmind-[0-9a-f]{32}\.(?:png|jpg|gif|webp)";
pub const LARGEST: u64 = 20_000_000;
pub const MOST: usize = 10;
pub(crate) const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

pub fn split(body: &str) -> (usize, &str) {
    let (mut count, mut words) = (0, body);
    while let Some(rest) = words.strip_prefix(SIGN).filter(|rest| rest.is_empty() || rest.starts_with('\n')) {
        (count, words) = (count + 1, rest.trim_start_matches('\n'));
    }
    (count, words)
}

pub fn words(body: &str) -> &str {
    match split(body) {
        (count, "") if count > 0 => "Picture",
        (_, words) => words,
    }
}

/// Words that only name the pictures, such as `[Image #1]`, are left out.
pub(crate) fn signed(count: usize, words: &str) -> String {
    let mut rest = words.trim();
    while let Some((_, more)) = rest
        .strip_prefix("[Image #")
        .and_then(|rest| rest.split_once(']'))
        .filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit()))
    {
        rest = more.trim_start();
    }
    let words = if count > 0 && rest.is_empty() { "" } else { words };
    (format!("{SIGN}\n").repeat(count) + words).trim_end().into()
}

/// The end of a file name, for the pictures that every agent reads.
pub(crate) fn end(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("pictures")
}

/// Gives the path of the copy. None when it is no picture that agents read.
pub fn keep(data: &Path, mut from: impl Read) -> Res<Option<String>> {
    let mut bytes = Vec::new();
    from.by_ref().take(16).read_to_end(&mut bytes)?;
    let Some(end) = end(&bytes) else { return Ok(None) };
    from.take(LARGEST).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        return Err("Pictures can have 20 MB at most".into());
    }
    Ok(Some(save(&folder(data), &format!("agentmind-{}.{end}", random()), &bytes)?))
}

pub(crate) fn random() -> String {
    let half = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", half(), half())
}

/// Only this person can read it and nobody can run it. Never leaves half of one under its name.
pub(crate) fn save(folder: &Path, name: &str, bytes: &[u8]) -> Res<String> {
    let (mut dir, mut file) = (std::fs::DirBuilder::new(), std::fs::OpenOptions::new());
    #[cfg(unix)]
    {
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    }
    dir.recursive(true).create(folder)?;
    let (path, part) = (folder.join(name), folder.join(format!("agentmind-{}-part", random())));
    let written = file.write(true).create_new(true).open(&part).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(e) = written.and_then(|()| std::fs::rename(&part, &path)) {
        let _ = std::fs::remove_file(part);
        return Err(e.into());
    }
    Ok(path.to_str().ok_or("the data folder has a name that is no text")?.into())
}

fn given(name: &str) -> bool {
    static NAME: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!("^{OURS}$")).expect("a valid pattern"));
    NAME.is_match(name)
}

/// Only the names that we give count, so that no text can lead to another file.
pub fn copy(data: &Path, path: &str) -> Option<PathBuf> {
    // In a row of JSON a backslash is written twice.
    let mut parts = path.rsplit(['/', '\\']).filter(|part| !part.is_empty());
    let name = parts.next()?;
    let mut place = match attached::shown(name) {
        Some(_) => attached::folder(data),
        None if given(name) => folder(data),
        None => return None,
    };
    place.extend(parts.next().filter(|from| attached::is_theirs(from)));
    Some(place.join(name)).filter(|path| path.is_file())
}

/// The kind and the bytes in base64, for an agent that takes the picture itself.
pub fn encoded(data: &Path, path: &str) -> Res<(&'static str, String)> {
    let bytes = std::fs::read(copy(data, path).ok_or("A picture of this message is gone. Add it again")?)?;
    let mime = match end(&bytes) {
        Some("jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    Ok((mime, data_encoding::BASE64.encode(&bytes)))
}

/// Deletes old copies, and nothing else in their folders.
pub fn clean_up(data: &Path) {
    let list = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let named = |file: &std::fs::DirEntry, ours: fn(&str) -> bool| file.file_name().to_str().is_some_and(ours);
    for file in [folder(data), attached::folder(data)].into_iter().flat_map(list) {
        let theirs = named(&file, attached::is_theirs) && file.file_type().is_ok_and(|kind| kind.is_dir());
        let inside = theirs.then(|| list(file.path())).into_iter().flatten();
        for file in inside.chain([file]) {
            // Not `file.metadata()`: on Windows that can still have the time from before `keep_files_of_wishes`.
            let old = file.path().symlink_metadata().is_ok_and(|about| {
                about.is_file() && about.modified().is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT))
            });
            if old && named(&file, |name| given(name) || attached::shown(name).is_some()) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

pub fn copies_of(conn: &Connection, session: &str) -> Res<Vec<PathBuf>> {
    let sql = "SELECT n.rowid FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND n.body LIKE ?2";
    let sent = conn
        .prepare(sql)?
        .query_map([session, &format!("{SIGN}%")], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let mut all = Vec::new();
    for message in sent {
        let Some(place) = place(conn, message)? else { continue };
        let read = place.read().unwrap_or_default().into_iter();
        // Never a file of the person's own.
        all.extend(
            read.filter_map(|one| if let Picture::File(path) = one { copy(&place.data, path.to_str()?) } else { None }),
        );
    }
    Ok(all)
}

/// The text for the agent: the words, and below them the path of each copy. A text that begins with `/` is a command.
/// The note about skills stays at the very end, or nobody would cut it off again.
pub fn with(words: &str, copies: &[String]) -> String {
    let (words, note) = words.split_at(crate::skill_note::cut(words).len());
    let lines: Vec<String> = copies.iter().map(|path| format!("{LINE}{path}")).collect();
    let gap = if words.is_empty() || copies.is_empty() { "" } else { "\n\n" };
    format!("{words}{gap}{}{note}", lines.join("\n"))
}

pub fn taken(text: &str) -> (String, Vec<String>) {
    apart(text, |line| {
        let path = line.strip_prefix(LINE)?;
        path.rsplit_once(['/', '\\']).filter(|(_, name)| given(name)).map(|_| path.into())
    })
}

/// The words without the lines that `ours` knows, and those.
pub(crate) fn apart<T>(text: &str, ours: impl Fn(&str) -> Option<T>) -> (String, Vec<T>) {
    let (mut words, mut copies, mut before) = (Vec::new(), Vec::new(), false);
    for line in text.split('\n') {
        let copy = ours(line.trim_end());
        let found = copy.is_some();
        if let Some(copy) = copy {
            if !before && words.last().is_some_and(|line: &&str| line.trim().is_empty()) {
                words.pop();
            }
            copies.push(copy);
        } else if !(words.is_empty() && before && line.trim().is_empty()) {
            words.push(line);
        }
        before = found || before && words.is_empty();
    }
    (words.join("\n"), copies)
}

/// With signs instead of the lines that name our copies, and only the names of other files.
pub fn noted(text: &str) -> Cow<'_, str> {
    let (words, copies) = if text.contains(LINE) { taken(text) } else { Default::default() };
    if copies.is_empty() {
        return attached::told(text);
    }
    let (count, words) = split(&words);
    signed(count + copies.len(), &attached::told(words)).into()
}

/// A text through the secret filter with the paths of its copies, for the person who wrote it.
pub fn cleaned(text: &str) -> String {
    let (words, copies) = taken(text);
    let clean = crate::secrets::clean_secrets(&words);
    if clean == words { text.into() } else { with(&clean, &copies) }
}

/// Whether the filter would take something out of a text, or did already. The person cannot change such a text or send it
/// once more, because they would lose the secret in it.
pub fn hides(text: &str) -> bool {
    crate::secrets::removed(text) || cleaned(text) != text
}

/// Leaves out where our copies are, wherever a text names one, such as the step that reads it.
// shortcut: a home folder with a space stays up to the space, look for the data folder itself if that matters.
pub(crate) fn unnamed(text: &str) -> Cow<'_, str> {
    static PATH: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(&format!(r#"[^\s"'`(<=]*{OURS}"#)).expect("a valid pattern"));
    if !text.contains("agentmind-") {
        return text.into();
    }
    let text = attached::told(text);
    match PATH.replace_all(&text, "a picture") {
        Cow::Owned(text) => text.into(),
        Cow::Borrowed(_) => text,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Named<'a> {
    /// Base64, also with `data:image/png;base64,` before it.
    Here(&'a str),
    File(&'a str),
    Asset(&'a str),
    Away,
}

/// For OpenCode `row` is the list of the files of a message.
fn named(agent: Agent, row: &Value) -> Vec<Named<'_>> {
    fn list(value: &Value) -> impl Iterator<Item = &Value> {
        value.as_array().into_iter().flatten()
    }
    fn at(url: Option<&str>) -> Named<'_> {
        match url {
            Some(url) if url.starts_with("data:") => Named::Here(url),
            Some(url) => url.strip_prefix("file://").map_or(Named::Away, Named::File),
            None => Named::Away,
        }
    }
    let is_picture = |mime: &Value| mime.as_str().is_some_and(|mime| mime.starts_with("image/"));
    match agent {
        Agent::Claude | Agent::Cline => {
            // The second is a message that was sent while the agent worked.
            let content =
                if row["type"] == "attachment" { &row["attachment"]["prompt"] } else { &row["message"]["content"] };
            list(content)
                .filter(|part| part["type"] == "image")
                .map(|part| part["source"]["data"].as_str().map_or(Named::Away, Named::Here))
                .collect()
        }
        Agent::Codex => list(&row["payload"]["content"])
            .filter(|part| part["type"] == "input_image")
            .map(|part| at(part["image_url"].as_str()))
            .collect(),
        Agent::Copilot => {
            let ends = |path: &str| {
                let end = path.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase());
                matches!(end.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
            };
            let one = |part: &Value| {
                is_picture(&part["mimeType"]) || part["type"] == "file" && part["path"].as_str().is_some_and(ends)
            };
            fn place(part: &Value) -> Named<'_> {
                let field = |name| part.get(name).and_then(Value::as_str);
                field("data")
                    .map(Named::Here)
                    .or(field("assetId").map(Named::Asset))
                    .or(field("path").map(Named::File))
                    .unwrap_or(Named::Away)
            }
            list(&row["data"]["attachments"]).filter(|part| one(part)).map(place).collect()
        }
        // Version 2 has the bytes in `data`, version 1 an address.
        Agent::OpenCode => list(row)
            .filter(|file| is_picture(&file["mime"]))
            .map(|file| file["data"].as_str().map_or_else(|| at(file["url"].as_str()), Named::Here))
            .collect(),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => Vec::new(),
    }
}

/// As base64. A tool can name any file and any address, and none is opened: such a picture is an empty text.
pub(crate) fn returned(content: &Value) -> impl Iterator<Item = &str> {
    content.as_array().into_iter().flatten().filter_map(|part| {
        let mime = part["mime"].as_str().is_some_and(|mime| mime.starts_with("image/"));
        let data = match part["type"].as_str() {
            // That of Claude Code, and that of an MCP server as Codex has it.
            Some("image") => part["source"]["data"].as_str().or(part["data"].as_str()),
            Some("input_image") => part["image_url"].as_str(),
            Some("file") if mime => part["uri"].as_str().or(part["url"].as_str()),
            _ => return None,
        };
        Some(data.filter(|data| !data.contains("://")).unwrap_or_default())
    })
}

/// Base64, also with `data:image/png;base64,` before it. None when it is longer than a picture may be.
pub(crate) fn decoded(text: &str) -> Option<Vec<u8>> {
    let data = text.split_once(";base64,").map_or(text, |(_, data)| data);
    if data.len() as u64 > LARGEST.div_ceil(3) * 4 {
        return None;
    }
    data_encoding::BASE64.decode(data.as_bytes()).ok()
}

pub(crate) fn count(agent: Agent, row: &Value) -> usize {
    named(agent, row).len()
}

#[derive(Clone)]
pub enum Picture {
    Bytes(Vec<u8>),
    File(PathBuf),
    Gone,
}

pub struct Place {
    agent: Agent,
    /// The newest first. Which of them has the message is only known by a look.
    paths: Vec<String>,
    key: String,
    count: usize,
    data: PathBuf,
}

/// By the row number of a message. None when it was not read on this computer.
pub fn place(conn: &Connection, message: i64) -> rusqlite::Result<Option<Place>> {
    let found: Option<(String, String, usize)> = conn
        .prepare_cached("SELECT n.id, e.dst, n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.rowid = ?1")?
        .query_row(params![message], |r| Ok((r.get(0)?, r.get(1)?, split(&r.get::<_, String>(2)?).0)))
        .optional()?;
    let Some((id, owner, count)) = found else { return Ok(None) };
    let key = id.rsplit(':').next().unwrap_or_default().to_string();
    let data = conn.path().and_then(|graph| Path::new(graph).parent()).unwrap_or(Path::new("")).to_path_buf();
    let paths = steps::transcripts(conn, &owner)?.0;
    Ok(paths.first().map(|path| Agent::of_source(path)).map(|agent| Place { agent, paths, key, count, data }))
}

impl Place {
    /// Can take a while. One row can hold many MB, and nothing of it is kept.
    pub fn read(&self) -> Res<Vec<Picture>> {
        let mut best = Ok(Vec::new());
        for path in &self.paths {
            let found = self.read_from(path);
            if found.as_ref().is_ok_and(|found| found.len() == self.count) {
                return found;
            }
            if best.as_ref().is_ok_and(Vec::is_empty) {
                best = found;
            }
        }
        best
    }

    fn read_from(&self, path: &str) -> Res<Vec<Picture>> {
        if self.agent == Agent::OpenCode {
            let Some((db, _)) = path.rsplit_once('#') else { return Ok(Vec::new()) };
            let (files, row) = opencode::files(Path::new(db), &self.key)?;
            return Ok(named(self.agent, &files)
                .into_iter()
                .map(|one| self.picture(one, Path::new(db), 0))
                .chain(self.copies(row.as_bytes()))
                .collect());
        }
        let (Some(path), Some(start)) =
            (steps::file(path), self.key.split_once('.').and_then(|(row, _)| row.parse().ok()))
        else {
            return Ok(Vec::new());
        };
        let mut line = Vec::new();
        open(&path, start)?.take(ROW).read_until(b'\n', &mut line)?;
        let (row, copies): (Value, _) = (serde_json::from_slice(&line)?, self.copies(&line));
        drop(line);
        Ok(named(self.agent, &row).into_iter().map(|one| self.picture(one, &path, start)).chain(copies).collect())
    }

    /// Copilot has the text of a message twice in its row.
    fn copies(&self, row: &[u8]) -> Vec<Picture> {
        static LINES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(&format!(r#"{LINE}[^"]*?((?:{THEIRS}[/\\]{{1,2}})?{OURS})"#)).expect("a valid pattern")
        });
        let mut names: Vec<String> = Vec::new();
        for found in LINES.captures_iter(row) {
            let name = String::from_utf8_lossy(&found[1]);
            if !names.iter().any(|known| *known == name) {
                names.push(name.into());
            }
        }
        names.iter().map(|name| copy(&self.data, name).map_or(Picture::Gone, Picture::File)).collect()
    }

    fn picture(&self, one: Named, transcript: &Path, start: u64) -> Picture {
        let found = match one {
            Named::Here(text) => decoded(text).map(Picture::Bytes),
            Named::File(path) => local(path).map(Picture::File),
            Named::Asset(id) => asset(transcript, id, start)
                .ok()
                .flatten()
                .and_then(|row| decoded(row["data"]["data"].as_str()?))
                .map(Picture::Bytes),
            Named::Away => None,
        };
        found.unwrap_or(Picture::Gone)
    }
}

/// Copilot writes the bytes once, before the first message that has them.
fn asset(transcript: &Path, id: &str, before: u64) -> Res<Option<Value>> {
    let asset = Regex::new(r#""type":"session\.binary_asset""#).expect("a valid pattern");
    let (mut rows, mut line) = (open(transcript, 0)?.take(before), Vec::new());
    while rows.read_until(b'\n', &mut line)? > 0 {
        if asset.is_match(&line) {
            let row: Value = serde_json::from_slice(&line).unwrap_or_default();
            if row["data"]["assetId"] == id {
                return Ok(Some(row));
            }
        }
        line.clear();
    }
    Ok(None)
}

fn local(path: &str) -> Option<PathBuf> {
    here(path).filter(|path| path.is_file())
}

/// The name of another computer would have Windows log in there.
pub(crate) fn here(path: &str) -> Option<PathBuf> {
    // `file:///C:/a.png` begins with the drive after one more slash.
    let path = path.strip_prefix('/').filter(|path| path.as_bytes().get(1) == Some(&b':')).unwrap_or(path);
    let away = path.len() > 1 && path.bytes().take(2).all(|c| matches!(c, b'/' | b'\\'));
    let path = PathBuf::from(path);
    (!away && path.is_absolute()).then_some(path)
}

#[cfg(test)]
mod tests;
