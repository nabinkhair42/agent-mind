//! Pictures and other files that go with a message to another computer of the team.
//!
//! Here each one is a copy in our data folder, which the text names: a picture on a line of its own, see
//! [`crate::pictures::with`], and any other file with `@` in the sentence. On its way a text has a mark in place of each
//! path, see [`pack`]. The other computer writes the files into folders for this sender and puts its own paths there.
//! Everything that comes from another computer is checked here, and nothing of it is ever a path.

use crate::error::Res;
use crate::pictures::{self, LARGEST, LINE, MOST, OURS, Picture, copy, end, heic, random, save};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// How large a file that is no picture can be, and all that go with one message.
pub const LARGEST_FILE: u64 = 50_000_000;
pub const LARGEST_ALL: u64 = 100_000_000;
/// So much of one teammate's is kept here. Old copies make room after 30 days.
const FROM_ONE: u64 = 1_000_000_000;
/// The most letters of a file's own name that are kept. With four bytes each, it still is a name on every system.
const LONGEST: usize = 50;
/// A file as we name it, with its own name at the end as the group.
const FILE: &str = r"agentmind-[0-9a-f]{32}-([\w.-]*\w)";
/// The folder of one sender, as a pattern.
pub(crate) const THEIRS: &str = "from-[0-9a-f]{32}";
/// Stands before the id of a file in a text on its way.
const MARK: &str = "attached:";

/// What one computer says about a file before it sends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    /// Random, and the same for each try, so that a file which arrived is not sent again.
    pub id: String,
    /// Empty for a picture: its first bytes say what it is.
    #[serde(default)]
    pub name: String,
    pub size: u64,
}

/// The folder of our copies of files that are no pictures.
pub fn folder(data: &Path) -> PathBuf {
    data.join("files")
}

/// The folder in ours for what one computer sent, so that a session which it starts can read that and nothing else.
pub fn theirs(folder: &Path, sender: &str) -> PathBuf {
    folder.join(format!("from-{}", sender.chars().take(32).collect::<String>()))
}

pub(crate) fn is_theirs(name: &str) -> bool {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^{THEIRS}$")).expect("a valid pattern"));
    NAME.is_match(name)
}

/// The file's own name, when a path is one of our copies of a file that is no picture.
pub fn shown(path: &str) -> Option<&str> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^{FILE}$")).expect("a valid pattern"));
    let name = path.rsplit(['/', '\\']).next()?;
    NAME.captures(name).map(|found| found.get(1).expect("a match has the name").as_str())
}

/// A text in which our copies of files have only their own names.
pub(crate) fn told(text: &str) -> Cow<'_, str> {
    static PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r#"@"[^"\n]*?{FILE}"|[^\s"'`(<=]*{FILE}"#)).expect("a valid pattern"));
    if !text.contains("agentmind-") {
        return text.into();
    }
    let name =
        |found: &Captures| found.get(1).or(found.get(2)).expect("a match has one of the two").as_str().to_string();
    PATH.replace_all(
        text,
        |found: &Captures| if found[0].starts_with('@') { format!("@{}", name(found)) } else { name(found) },
    )
}

/// The last part of a name with nothing in it that a file system, a shell or a rule of an agent reads as more than a letter.
/// Ours stands before it, so it cannot be hidden or be one of the names that Windows keeps for itself.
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

/// Copies a file that is no picture into the data folder, so that it can wait for another computer, and gives the path.
pub fn keep(data: &Path, path: &Path) -> Res<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(LARGEST_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(TOO_LARGE.into());
    }
    let name = plain_name(&path.file_name().unwrap_or_default().to_string_lossy());
    save(&folder(data), &format!("agentmind-{}-{name}", random()), &bytes)
}

const TOO_LARGE: &str = "Files can have 50 MB at most";

/// A text as another computer gets it, and the copies that it names, which have to be there first.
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

/// Where a file from another computer is here, once it arrived. None for one that says no proper id.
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

/// Whether a file that another computer offers still has to come, or why it is not taken.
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

/// Writes a file from another computer into the folder for that sender.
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

/// A text from another computer with the paths that its files have here.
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

/// As a person's own mention of a file: with quotes a space does not end it, and with `/` also on Windows.
fn mention(path: &str) -> String {
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.into() };
    if path.contains(char::is_whitespace) { format!("@\"{path}\"") } else { format!("@{path}") }
}

/// The pictures of a message for another computer: only what really is one, because an agent's record can name any file.
/// What is too much is None, like one that is gone.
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

/// Such pictures as they came, without what is none.
pub fn received(pictures: Vec<Option<Vec<u8>>>) -> Vec<Picture> {
    pictures
        .into_iter()
        .map(|bytes| bytes.filter(|bytes| end(bytes).is_some()).map_or(Picture::Gone, Picture::Bytes))
        .collect()
}

/// The most pictures of one message or one step that another computer tells about.
pub const MOST_SHOWN: usize = 100;

#[cfg(test)]
mod tests;
