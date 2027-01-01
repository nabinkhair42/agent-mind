//! The files that an agent names in its text. A text is not to be trusted, so `agentmind_engine::files` says which of them open.

use crate::app::{self, App, Diff, What};
use crate::pictures::{self, Sent};
pub use agentmind_engine::files::change::TRASH;
use agentmind_engine::files::{BINARY, TOO_LARGE, covered, has_keys, of_keys, plain, stamp, text, uncovered};
pub use agentmind_engine::files::{find, find_from};
use agentmind_engine::folder::decoded;
use gpui_kit::RenderImage;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// When a file was changed last, and its size. None for one that cannot be read.
pub type Stamp = Option<(SystemTime, u64)>;

/// The longest side of a picture in memory.
pub const LONGEST: u32 = 1600;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Code,
    Data,
    Text,
    Picture,
    Video,
    Sound,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Named {
    pub path: String,
    pub line: Option<u32>,
    pub kind: Kind,
}

impl Named {
    pub fn parts(&self) -> (&str, &str) {
        self.path.split_at(self.path.rfind(['/', '\\']).map_or(0, |at| at + 1))
    }
}

/// None for what is no file by its name. It does not ask whether the file exists, so the look of a text never changes.
pub fn named(text: &str) -> Option<Named> {
    let text = without_scheme(text);
    let (path, line) = without_line(text);
    let odd = |c: char| c.is_control() || " <>|*?\"'`$={},;".contains(c);
    if path.contains(odd) || path.contains("://") || path.starts_with("//") || path.starts_with("\\\\") {
        return None;
    }
    let name = path.rsplit(['/', '\\']).next()?;
    // `process.env` and `console.log` are code.
    let alone = name.len() == path.len();
    let kind = kind(name)
        .filter(|_| !(alone && [".env", ".log"].iter().any(|end| name.len() > end.len() && name.ends_with(end))))?;
    Some(Named { path: path.into(), line, kind })
}

/// In the address of a Markdown link other signs are written as `%20`.
pub fn linked(url: &str) -> Option<Named> {
    let (path, line) = without_line(without_scheme(url));
    let path = decoded(path);
    let named = named(&path.replace(|c: char| c == ' ' || "'$={},;".contains(c), "_"))?;
    Some(Named { path, line, ..named })
}

/// `file:///C:/a.rs` begins with the drive after one more slash.
fn without_scheme(text: &str) -> &str {
    let path = text.strip_prefix("file://").unwrap_or(text);
    path.strip_prefix('/')
        .filter(|path| {
            path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path.as_bytes().get(1) == Some(&b':')
        })
        .unwrap_or(path)
}

/// `a.rs:42`, `a.rs:42:7`, `a.rs:42-50` and `a.rs#L42`.
fn without_line(text: &str) -> (&str, Option<u32>) {
    let first = |digits: &str| {
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        let rest_fits = digits[end..].chars().all(|c| c.is_ascii_digit() || "-:L".contains(c));
        digits[..end].parse::<u32>().ok().filter(|line| *line > 0 && rest_fits)
    };
    if let Some((path, line)) = text.split_once("#L").and_then(|(path, rest)| Some((path, first(rest)?))) {
        return (path, Some(line));
    }
    // The first colon that only numbers follow. That of a drive has a path behind it.
    let found = text.match_indices(':').find_map(|(at, _)| Some((&text[..at], first(&text[at + 1..])?)));
    found.map_or((text, None), |(path, line)| (path, Some(line)))
}

pub fn kind(name: &str) -> Option<Kind> {
    if matches!(name, "Dockerfile" | "Makefile" | ".gitignore" | ".npmrc") || name.starts_with(".env") {
        return Some(Kind::Data);
    }
    let (stem, end) = name.rsplit_once('.')?;
    let kind = match end.to_ascii_lowercase().as_str() {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "rb" | "java" | "kt" | "kts" | "swift"
        | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "php" | "sh" | "bash" | "zsh" | "ps1" | "lua" | "dart"
        | "scala" | "ex" | "exs" | "sql" | "html" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" | "astro"
        | "graphql" | "proto" | "tf" | "nix" | "zig" => Kind::Code,
        "json" | "jsonc" | "jsonl" | "yaml" | "yml" | "toml" | "ini" | "env" | "lock" | "xml" | "plist" | "csv"
        | "conf" => Kind::Data,
        "md" | "mdx" | "txt" | "log" | "pdf" => Kind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "svg" | "ico" => Kind::Picture,
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "mpg" | "mpeg" | "ogv" | "wmv" => Kind::Video,
        "mp3" | "m4a" | "aac" | "wav" | "flac" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "wma" => Kind::Sound,
        _ => return None,
    };
    (!stem.is_empty()).then_some(kind)
}

pub enum Shown {
    Text(Diff),
    Picture(Arc<RenderImage>),
    /// A video or a sound, with its whole path.
    Plays(PathBuf),
    Nothing(String),
}

#[derive(Clone)]
pub enum Root {
    Here(PathBuf),
    /// On another computer, which says what of it opens here. With the session.
    There(Arc<App>, String),
}

impl PartialEq for Root {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Here(folder), Self::Here(other)) => folder == other,
            (Self::There(_, session), Self::There(_, other)) => session == other,
            _ => false,
        }
    }
}

/// All of it reads the disk or asks the other computer.
impl Root {
    pub fn folder(&self) -> Option<&Path> {
        if let Self::Here(folder) = self { Some(folder) } else { None }
    }

    pub fn list(&self, app: &App) -> Result<Vec<String>, String> {
        match self {
            Self::Here(folder) if !folder.is_dir() => Err(app::GONE.into()),
            Self::Here(folder) => app.files(app::HERE, &folder.to_string_lossy()),
            Self::There(app, session) => app.session_files(session),
        }
    }

    /// What `list` leaves out. A folder ends with a slash, and only of those in `open` it says what lies directly in them.
    pub fn ignored(&self, app: &App, open: &[String]) -> Result<Vec<String>, String> {
        match self {
            Self::Here(folder) => app.ignored(folder, open),
            Self::There(app, session) => app.session_ignored(session, open),
        }
    }

    /// Whether the values in this file are covered until the person wants to see them. Another device never sends them.
    pub fn can_uncover(&self, path: &str) -> bool {
        self.folder().is_some() && self.can_hold_keys(path)
    }

    /// By its name, and here also by that of the file it links to.
    pub fn can_hold_keys(&self, path: &str) -> bool {
        self.folder().map_or_else(|| has_keys(path), |folder| of_keys(folder, path).is_some())
    }

    /// Like `read`, with every value to see.
    pub fn read_uncovered(&self, path: &str, known: Option<Stamp>) -> Option<(Stamp, Shown)> {
        let folder = self.folder()?;
        let stamp = stamp(folder, path);
        let read = || uncovered(folder, path).map_or_else(|why| Shown::Nothing(why.into()), Shown::Text);
        (known != Some(stamp)).then(|| (stamp, read()))
    }

    /// What a text in the file `from` names, as the path of a file below the folder. An error says why nobody can know.
    pub fn find(&self, from: &str, path: &str) -> Result<Option<String>, String> {
        match self {
            Self::Here(folder) => Ok(find_from(folder, from, path)),
            Self::There(app, session) => app.find_file(session, from, path),
        }
    }

    /// None when it is as it was.
    pub fn read(&self, path: &str, known: Option<Stamp>) -> Option<(Stamp, Shown)> {
        let (app, session) = match self {
            Self::Here(folder) => {
                let stamp = stamp(folder, path);
                return (known != Some(stamp)).then(|| (stamp, read(folder, path)));
            }
            Self::There(app, session) => (app, session),
        };
        let file = match app.open_file(session, path, known.flatten()) {
            Ok(file) => file,
            // What was read before stays while the other computer is away.
            Err(why) => return known.is_none().then(|| (None, Shown::Nothing(why))),
        };
        let shown = match file.what {
            What::Same => return None,
            What::Nothing(why) => Shown::Nothing(not_sent(path, why)),
            What::Picture => pictures::decode(&file.bytes, LONGEST)
                .map_or(Shown::Nothing("This file cannot be shown.".into()), Shown::Picture),
            // An older AgentMind there covers only what the filter knows.
            What::Text { cut } => {
                Shown::Text(covered(path, Diff { text: String::from_utf8_lossy(&file.bytes).into_owned(), cut }))
            }
        };
        Some((file.stamp, shown))
    }

    pub fn picture(&self, from: &str, path: &str) -> Result<Sent, String> {
        const NONE: &str = "It is not there.";
        let path = self.find(from, path)?.ok_or(NONE)?;
        match self {
            Self::Here(folder) => Ok(Sent::File(find(folder, &path).ok_or(NONE)?)),
            Self::There(app, session) => {
                let file = app.open_file(session, &path, None)?;
                match file.what {
                    What::Picture => Ok(Sent::Bytes(file.bytes)),
                    What::Nothing(why) => Err(why),
                    _ => Ok(Sent::Gone),
                }
            }
        }
    }
}

/// How a sound or a video starts when it starts with letters.
const LETTERS: [&[u8]; 5] = [b"RIFF", b"FORM", b"OggS", b"fLaC", b"ID3"];

/// Videos and sounds are not sent. The other device says about them only what it says about every such file.
fn not_sent(path: &str, why: String) -> String {
    let what = match kind_of(path) {
        Some(Kind::Video) => "video",
        Some(Kind::Sound) => "sound",
        _ => return why,
    };
    if ![BINARY, TOO_LARGE].contains(&&*why) {
        return why;
    }
    format!("This {what} plays only on the device where it is.")
}

fn kind_of(path: &str) -> Option<Kind> {
    kind(path.rsplit('/').next().unwrap_or_default())
}

/// Where a video or a sound really is. A link with such a name can lead to a program. And a text with such a name can be
/// a list of addresses, which the player of a system would ask the internet for.
pub fn playable(file: &Path) -> Option<PathBuf> {
    let real = file.canonicalize().ok()?;
    let plays = |file: &Path| matches!(kind_of(&file.to_string_lossy()), Some(Kind::Video | Kind::Sound));
    let mut start = Vec::new();
    std::fs::File::open(&real).ok()?.take(7).read_to_end(&mut start).ok()?;
    let start = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&start);
    let is_text = start.iter().take(4).all(|byte| byte.is_ascii_graphic() || byte.is_ascii_whitespace())
        && !LETTERS.iter().any(|letters| start.starts_with(letters));
    (plays(file) && plays(&real) && !is_text).then(|| plain(real))
}

fn read(folder: &Path, path: &str) -> Shown {
    if let Some(file) = find(folder, path).and_then(|file| playable(&file)) {
        return Shown::Plays(file);
    }
    let named = kind_of(path) == Some(Kind::Picture);
    let picture = find(folder, path).filter(|_| named).and_then(|file| pictures::read(&file, LONGEST));
    picture
        .map(Shown::Picture)
        .unwrap_or_else(|| text(folder, path).map_or_else(|why| Shown::Nothing(why.into()), Shown::Text))
}

/// The changed file that a text means. A name alone counts when only one file has it.
pub fn among<'a>(changed: &'a [String], folder: Option<&Path>, path: &str) -> Option<&'a String> {
    let path = folder
        .and_then(|folder| Path::new(path).strip_prefix(folder).ok())
        .map_or(path.into(), |inner| inner.to_string_lossy());
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    let ends =
        |long: &str, short: &str| long.strip_suffix(short).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
    // The folder of another device is not known, so there a whole path ends with that of the file.
    if folder.is_none() && (path.starts_with('/') || path.contains(':')) {
        return changed.iter().filter(|file| ends(path, &file.replace('\\', "/"))).max_by_key(|file| file.len());
    }
    let same = |file: &&String| ends(&file.replace('\\', "/"), path);
    let mut found = changed.iter().filter(same);
    let first = found.next()?;
    let whole = changed.iter().find(|file| file.replace('\\', "/") == path);
    whole.or_else(|| found.next().is_none().then_some(first))
}

pub fn pictures(text: &str) -> impl Iterator<Item = &str> {
    text.split("![").skip(1).filter_map(|rest| {
        let (_, rest) = rest.split_once("](")?;
        rest.split([')', ' ', '\n']).next().filter(|url| !url.contains("://"))
    })
}

/// Where an address really leads: `github.com` in `https://github.com/acme`, and `evil.example` in `https://github.com@evil.example`.
pub fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default()
}

#[cfg(test)]
mod tests;
