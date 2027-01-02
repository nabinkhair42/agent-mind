//! Pictures and other files that go with a message to another computer of the team.
//!
//! Here each one is a copy in our data folder, which the text names: a picture on a line of its own, see
//! [`crate::pictures::with`], and any other file with `@` in the sentence. On its way a text has a mark in place of
//! each path, see [`pack`]. The other computer writes the files into folders for this sender and puts its own paths
//! there. Everything that comes from another computer is checked here, and nothing of it is ever a path.

use crate::error::Res;
use crate::pictures::{self, LARGEST, LINE, MOST, OURS, Picture, copy, end, heic, random, save};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// For a file that is no picture, and for all that go with one message.
pub const LARGEST_FILE: u64 = 50_000_000;
pub const LARGEST_ALL: u64 = 100_000_000;
/// So much of one teammate's is kept here. Old copies make room after 30 days.
const FROM_ONE: u64 = 1_000_000_000;
/// The most letters of a file's own name that are kept. With four bytes each, it still is a name on every system.
const LONGEST: usize = 50;
/// With the file's own name at the end as the group.
const FILE: &str = r"agentmind-[0-9a-f]{32}-([\w.-]*\w)";
pub(crate) const THEIRS: &str = "from-[0-9a-f]{32}";
const MARK: &str = "attached:";
/// By this name every device knows the copy of a long text that somebody pasted.
const PASTED: &str = "Pasted_text.txt";
/// The most letters of its first words.
const FIRST: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    /// Random, and the same for each try, so that a file which arrived is not sent again.
    pub id: String,
    /// Empty for a picture: its first bytes say what it is.
    #[serde(default)]
    pub name: String,
    pub size: u64,
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("files")
}

/// A session that this computer starts can read this and nothing else.
pub fn theirs(folder: &Path, sender: &str) -> PathBuf {
    folder.join(format!("from-{}", sender.chars().take(32).collect::<String>()))
}

pub(crate) fn is_theirs(name: &str) -> bool {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^{THEIRS}$")).expect("a valid pattern"));
    NAME.is_match(name)
}

/// None for all but our copies of files that are no pictures.
pub fn shown(path: &str) -> Option<&str> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^{FILE}$")).expect("a valid pattern"));
    let name = path.rsplit(['/', '\\']).next()?;
    NAME.captures(name).map(|found| found.get(1).expect("a match has the name").as_str())
}

pub(crate) fn told(text: &str) -> Cow<'_, str> {
    static PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r#"@"[^"\n]*?{FILE}"|[^\s"'`(<=]*{FILE}"#)).expect("a valid pattern"));
    if !text.contains("agentmind-") {
        return text.into();
    }
    let name =
        |found: &Captures| found.get(1).or(found.get(2)).expect("a match has one of the two").as_str().to_string();
    PATH.replace_all(text, |found: &Captures| match (name(found), found[0].strip_prefix('@')) {
        // With its random number, so that the window finds the copy again.
        (name, Some(path)) if name == PASTED => {
            format!("@{}", path.trim_matches('"').rsplit(['/', '\\']).next().unwrap_or_default())
        }
        (name, Some(_)) => format!("@{name}"),
        (name, None) => name,
    })
}

/// A long text that somebody pasted. Its copy goes along like any file, and the message names it on a line of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Paste {
    /// Through the secret filter.
    pub first: String,
    /// Only the name of the copy where the message was read from the graph.
    pub path: String,
}

pub fn keep_paste(data: &Path, text: &str) -> Res<Paste> {
    let path = kept(data, PASTED, text.as_bytes())?;
    let start: String = text.trim_start().chars().take(2000).collect();
    let words = crate::secrets::clean(&start).split_whitespace().collect::<Vec<_>>().join(" ");
    let first: String = words.chars().take(FIRST).collect();
    Ok(Paste { first: if first == words { first } else { first + "…" }, path })
}

pub fn with_pastes(words: &str, pastes: &[Paste]) -> String {
    let lines: Vec<String> =
        pastes.iter().map(|paste| format!("Pasted text ({}): {}", paste.first, mention(&paste.path))).collect();
    let gap = if words.is_empty() || pastes.is_empty() { "" } else { "\n\n" };
    format!("{words}{gap}{}", lines.join("\n"))
}

/// The words without the lines that name pasted texts, and those.
pub fn pastes(text: &str) -> (String, Vec<Paste>) {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^Pasted text \((.*)\): @"?((?:[^"]*[/\\])?agentmind-[0-9a-f]{32}-Pasted_text\.txt)"?$"#)
            .expect("a valid pattern")
    });
    pictures::apart(text, |line| {
        NAMED.captures(line).map(|found| Paste { first: found[1].into(), path: found[2].into() })
    })
}

static BARE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(: )?@(agentmind-[0-9a-f]{32}-Pasted_text\.txt)").expect("a valid pattern"));

/// A text from the graph as an agent here can use it: with the path of each pasted text.
pub fn placed<'a>(data: &Path, text: &'a str) -> Cow<'a, str> {
    BARE.replace_all(text, |found: &Captures| {
        let colon = found.get(1).map_or("", |colon| colon.as_str());
        format!("{colon}{}", mention(&folder(data).join(&found[2]).to_string_lossy()))
    })
}

/// For one line in a list: only the first words of a pasted text.
pub fn brief(noted: &str) -> Cow<'_, str> {
    BARE.replace_all(noted, "")
}

/// So many bytes of a pasted text at `most`, also of one that came from another computer.
pub fn pasted(data: &Path, path: &str, most: u64) -> Res<String> {
    let name = path.rsplit(['/', '\\']).next().filter(|name| shown(name) == Some(PASTED));
    let theirs = |name: &str| {
        let folders = std::fs::read_dir(folder(data)).into_iter().flatten().flatten();
        let mut folders = folders.filter(|folder| folder.file_name().to_str().is_some_and(is_theirs));
        folders.find_map(|folder| Some(folder.path().join(name)).filter(|path| path.is_file()))
    };
    let copy = name.and_then(|name| copy(data, path).or_else(|| theirs(name)));
    let mut bytes = Vec::new();
    std::fs::File::open(copy.ok_or("This text is no longer here.")?)?.take(most).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The last part of a name with nothing in it that a file system, a shell or a rule of an agent reads as more than a
/// letter. Ours stands before it, so it cannot be hidden or be one of the names that Windows keeps for itself.
fn plain_name(name: &str) -> String {
    static ODD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w.-]").expect("a valid pattern"));
    let name = crate::secrets::clean(name.rsplit(['/', '\\']).next().unwrap_or_default());
    let name = ODD.replace_all(&name, "_");
    let ends = |c: char| matches!(c, '.' | '-');
    let (stem, end) = name
        .trim_matches(ends)
        .rsplit_once('.')
        .filter(|(_, end)| end.chars().count() <= 10)
        .unwrap_or((name.trim_matches(ends), ""));
    let stem: String = stem.chars().take(LONGEST - end.chars().count()).collect();
    let name = if end.is_empty() { stem } else { format!("{stem}.{end}") };
    if name.trim_matches(ends).is_empty() { "file".into() } else { name.trim_matches(ends).into() }
}

/// For a file that is no picture, so that it can wait for another computer. Gives the path of the copy.
pub fn keep(data: &Path, path: &Path) -> Res<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(LARGEST_FILE + 1).read_to_end(&mut bytes)?;
    kept(data, &plain_name(&path.file_name().unwrap_or_default().to_string_lossy()), &bytes)
}

fn kept(data: &Path, name: &str, bytes: &[u8]) -> Res<String> {
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(TOO_LARGE.into());
    }
    save(&folder(data), &format!("agentmind-{}-{name}", random()), bytes)
}

const TOO_LARGE: &str = "Files can have 50 MB at most";

pub fn pack(data: &Path, text: &str) -> Res<(String, Vec<(Attached, PathBuf)>)> {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r#"(?m)^{LINE}[^\n]*?{OURS}|@"[^"\n]*?{FILE}"|@[^\s"]*?{FILE}"#)).expect("a valid pattern")
    });
    let (mut out, mut from, mut files) = (String::new(), 0, Vec::<(Attached, PathBuf)>::new());
    for found in NAMED.find_iter(text) {
        let named = found.as_str();
        let (sign, path) = named.strip_prefix(LINE).map_or(("@", named[1..].trim_matches('"')), |path| (LINE, path));
        let copy = copy(data, path).ok_or("A picture or file of this message is gone. Add it again.")?;
        let name = shown(path).unwrap_or_default();
        let id: String = copy
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .trim_start_matches("agentmind-")
            .chars()
            .take(32)
            .collect();
        let dash = if name.is_empty() { "" } else { "-" };
        out += &format!("{}{sign}{MARK}{id}{dash}{name}", &text[from..found.start()]);
        from = found.end();
        if files.iter().all(|(known, _)| known.id != id) {
            files.push((Attached { id, name: name.into(), size: copy.metadata()?.len() }, copy));
        }
    }
    if files.len() > MOST {
        return Err(format!("{MOST} pictures and files at most").into());
    }
    if files.iter().map(|(file, _)| file.size).sum::<u64>() > LARGEST_ALL {
        return Err("All together can have 100 MB at most".into());
    }
    Ok((out + &text[from..], files))
}

/// None also for one that says no proper id.
fn arrived(data: &Path, sender: &str, id: &str, name: &str) -> Option<PathBuf> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9a-f]{32}$").expect("a valid pattern"));
    if !ID.is_match(id) {
        return None;
    }
    let mut names: Vec<PathBuf> = match name {
        "" => ["png", "jpg", "gif", "webp"]
            .map(|end| theirs(&pictures::folder(data), sender).join(format!("agentmind-{id}.{end}")))
            .into(),
        name => vec![theirs(&folder(data), sender).join(format!("agentmind-{id}-{}", plain_name(name)))],
    };
    names.retain(|path| path.is_file());
    names.pop()
}

/// An error says why it is not taken.
pub fn wants(data: &Path, sender: &str, file: &Attached) -> Res<bool> {
    let picture = file.name.is_empty();
    if file.size > if picture { LARGEST } else { LARGEST_FILE } {
        return Err(if picture { "Pictures can have 20 MB at most" } else { TOO_LARGE }.into());
    }
    if arrived(data, sender, &file.id, &file.name).is_some() {
        return Ok(false);
    }
    let sizes = |folder: PathBuf| {
        std::fs::read_dir(theirs(&folder, sender))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| Some(file.metadata().ok()?.len()))
    };
    if [pictures::folder(data), folder(data)].into_iter().flat_map(sizes).sum::<u64>() + file.size > FROM_ONE {
        return Err("There is no room there for more files from this device".into());
    }
    Ok(true)
}

pub fn take(data: &Path, sender: &str, file: &Attached, bytes: &[u8]) -> Res<()> {
    let id = &file.id;
    if id.len() != 32
        || !id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        || !is_theirs(&theirs(Path::new(""), sender).to_string_lossy())
        || bytes.len() as u64 != file.size
    {
        return Err("That is no file".into());
    }
    let (place, name) = match &*file.name {
        "" => (
            pictures::folder(data),
            format!("agentmind-{id}.{}", end(bytes).ok_or("Only PNG, JPEG, GIF and WebP pictures")?),
        ),
        name => (folder(data), format!("agentmind-{id}-{}", plain_name(name))),
    };
    save(&theirs(&place, sender), &name, bytes).map(drop)
}

pub fn unpack(data: &Path, sender: &str, text: &str) -> Res<String> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"(?m)^{LINE}{MARK}([0-9a-f]{{32}})$|@{MARK}([0-9a-f]{{32}})-([\w.-]*\w)"))
            .expect("a valid pattern")
    });
    let (mut out, mut from) = (String::new(), 0);
    for (nr, found) in MARKS.captures_iter(text).enumerate() {
        let (id, name) = found.get(1).map_or_else(
            || (found.get(2).expect("a match has one of the two").as_str(), &found[3]),
            |id| (id.as_str(), ""),
        );
        let path = arrived(data, sender, id, name)
            .filter(|_| nr < 2 * MOST)
            .ok_or("A picture or file of this message did not arrive")?;
        let path = path.to_str().ok_or("the data folder has a name that is no text")?;
        let whole = found.get(0).expect("the whole match");
        out += &text[from..whole.start()];
        out += &if name.is_empty() { format!("{LINE}{path}") } else { mention(path) };
        from = whole.end();
    }
    Ok(out + &text[from..])
}

/// With quotes a space does not end it, and with `/` also on Windows.
fn mention(path: &str) -> String {
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.into() };
    if path.contains(char::is_whitespace) { format!("@\"{path}\"") } else { format!("@{path}") }
}

/// The pictures of a message for another computer: only what really is one, because an agent's record can name any
/// file. What is too much is None, like one that is gone.
pub fn sendable(pictures: Vec<Picture>) -> Vec<Option<Vec<u8>>> {
    let mut room = LARGEST_ALL;
    let mut bytes = |picture| {
        let bytes = match picture {
            Picture::Bytes(bytes) => bytes,
            Picture::File(path) => {
                let mut bytes = Vec::new();
                std::fs::File::open(path).ok()?.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
                bytes
            }
            Picture::Gone => return None,
        };
        // The other computer may be no Mac.
        let bytes = if heic::is(&bytes) { heic::jpeg(&bytes).ok()? } else { bytes };
        let size = bytes.len() as u64;
        end(&bytes).filter(|_| size <= LARGEST.min(room))?;
        room -= size;
        Some(bytes)
    };
    pictures.into_iter().take(MOST_SHOWN).map(&mut bytes).collect()
}

pub fn received(pictures: Vec<Option<Vec<u8>>>) -> Vec<Picture> {
    pictures
        .into_iter()
        .map(|bytes| bytes.filter(|bytes| end(bytes).is_some()).map_or(Picture::Gone, Picture::Bytes))
        .collect()
}

/// Of one message or one step, from another computer.
pub const MOST_SHOWN: usize = 100;

#[cfg(test)]
mod tests;
