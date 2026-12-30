//! The files that a session names, to read and never to change. A path comes from the text of an agent or from another
//! device. Outside of the project it counts only for the person's own devices, and when the file is none that holds keys.

use crate::app::{self, Diff};
use agentmind::attached;
use agentmind::pictures::{Picture, heic};
use agentmind_changes as changes;
use agentmind_sync::{Opened, What};
use std::borrow::Cow;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LARGEST: u64 = 4 << 20;

pub const TOO_LARGE: &str = "This file is too large to show.";
pub const BINARY: &str = "This file is binary.";

/// The path below the folder, by its words alone. Nothing outside may even be looked at: on Windows a path can name
/// another computer, and looking connects to it.
pub fn below(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let real = || Some(plain(folder.canonicalize().ok()?));
    let inner = path.strip_prefix(folder).map(Path::to_path_buf).ok();
    let inner =
        inner.or_else(|| Some(plain(path.into()).strip_prefix(path.has_root().then(real)??).ok()?.to_path_buf()));
    let inner = inner.unwrap_or_else(|| path.to_path_buf());
    let plain: PathBuf = inner.components().filter(|part| *part != Component::CurDir).collect();
    (plain.file_name().is_some() && plain.components().all(|part| matches!(part, Component::Normal(_))))
        .then_some(plain)
}

pub fn find(folder: &Path, path: &str) -> Option<PathBuf> {
    let Some(inner) = below(folder, path) else { return outside(folder, path).filter(|real| is_open(folder, real)) };
    let place = folder.join(inner);
    let real = place.canonicalize().ok()?;
    // Its links lead nowhere outside the folder.
    (folder.is_absolute() && real.starts_with(folder.canonicalize().ok()?) && real.is_file()).then_some(place)
}

fn outside(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = spelled(path);
    // On Windows such a path names another computer, and looking connects to it.
    if path.len() > 1 && path.bytes().take(2).all(|c| matches!(c, b'/' | b'\\')) {
        return None;
    }
    let place = folder.join(&*path);
    let real = place.is_absolute().then(|| place.canonicalize().ok())??;
    real.is_file().then(|| plain(real))
}

/// `/c/a.rs` is how Git Bash writes `C:\a.rs`, which Claude Code uses on Windows.
fn spelled(path: &str) -> Cow<'_, str> {
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        return std::env::home_dir().map_or(path.into(), |home| home.join(rest).to_string_lossy().into_owned().into());
    }
    match path.as_bytes() {
        [b'/', drive, b'/', ..] if cfg!(windows) && drive.is_ascii_alphabetic() => {
            format!("{}:{}", &path[1..2], &path[2..]).into()
        }
        _ => path.into(),
    }
}

/// Windows writes `\\?\` before a path that it looked up, which no person does.
pub fn plain(real: PathBuf) -> PathBuf {
    match real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| !text.starts_with("UNC")) {
        Some(text) => text.into(),
        None => real,
    }
}

pub(crate) fn has_keys(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let (stem, end) = name.rsplit_once('.').unwrap_or((&name, ""));
    matches!(
        end,
        "pem"
            | "key"
            | "p8"
            | "p12"
            | "pfx"
            | "ppk"
            | "kdb"
            | "kdbx"
            | "jks"
            | "keystore"
            | "asc"
            | "gpg"
            | "age"
            | "ovpn"
            | "keychain"
            | "keychain-db"
            | "env"
    ) || name.starts_with(".env")
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"].iter().any(|key| name.starts_with(key))
        || matches!(end, "" | "json" | "yaml" | "yml" | "toml" | "ini" | "conf" | "txt" | "xml")
            && ["credential", "secret", "token", "password", "auth"].iter().any(|word| stem.contains(word))
}

/// The name that says that a file can hold keys: its own, or that of the file to which it links.
pub fn of_keys(folder: &Path, path: &str) -> Option<String> {
    let real = || Some(find(folder, path)?.canonicalize().ok()?.to_string_lossy().into_owned());
    Some(path.to_string()).filter(|path| has_keys(path)).or_else(|| real().filter(|real| has_keys(real)))
}

/// In a file whose name says that it can hold keys every value is covered, because the filter knows only some secrets.
pub fn covered(path: &str, diff: Diff) -> Diff {
    if !has_keys(path) {
        return diff;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    let named = name.starts_with(".env") || matches!(end, "json" | "yaml" | "yml" | "toml" | "ini" | "conf" | "env");
    let line = |(ix, line): (usize, &str)| match line.strip_prefix(' ') {
        // Behind the three lines at the top of a diff.
        Some(line) if ix > 2 => format!(" {}\n", cover(line.trim_end_matches('\n'), named)),
        _ => line.into(),
    };
    Diff { text: diff.text.split_inclusive('\n').enumerate().map(line).collect(), ..diff }
}

/// Leaves the name before a value when lines have one, and signs such as brackets. All else goes.
fn cover(line: &str, named: bool) -> String {
    let signs = |text: &str| text.chars().all(|c| c.is_whitespace() || "{}[](),|>-".contains(c));
    let name = |text: &str| {
        let text = text.trim().trim_start_matches(['#', '-', ' ']);
        let text = text.strip_prefix("export ").unwrap_or(text).trim().trim_matches(['"', '\'']);
        let fits = !text.is_empty() && text.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c));
        fits.then(|| text.to_string())
    };
    let first = line.find(['=', ':']).filter(|_| named).and_then(|at| Some((at, name(&line[..at])?)));
    let from = match first {
        Some((at, name)) => {
            let (sign, value) = line[at..].split_at(1);
            // The last line of a key in Base64 looks like a name in small letters without a value.
            let part = sign == "="
                && name.contains(|c: char| c.is_ascii_lowercase())
                && value.trim().trim_matches('=').is_empty();
            if !part && signs(value) {
                return line.into();
            }
            if part { 0 } else { at + 1 }
        }
        None if signs(line) => return line.into(),
        None => 0,
    };
    let space = line[from..].len() - line[from..].trim_start().len();
    format!("{}[secret removed: value]", &line[..from + space])
}

/// Whether a file outside of the folder is none that holds keys. What else is in it goes through the filter for secrets.
fn is_open(folder: &Path, real: &Path) -> bool {
    if has_keys(&real.to_string_lossy()) {
        return false;
    }
    let end = real.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let home = home();
    if top(folder).is_some_and(|top| Some(&top) != home.as_ref() && real.starts_with(top)) {
        return true;
    }
    // A text or a picture there is a plan or a screenshot.
    matches!(end.as_str(), "md" | "png" | "jpg" | "jpeg" | "gif" | "webp") || !of_programs(real, home.as_deref())
}

fn home() -> Option<PathBuf> {
    std::env::home_dir().map(|home| plain(home.canonicalize().unwrap_or(home)))
}

/// Programs keep what they sign in with in hidden folders and in these.
fn of_programs(real: &Path, home: Option<&Path>) -> bool {
    let within = |parts: &[&str]| {
        home.is_some_and(|home| real.starts_with(parts.iter().fold(home.to_path_buf(), |at, part| at.join(part))))
    };
    within(&["Library"])
        || within(&["AppData"]) && !within(&["AppData", "Local", "Temp"])
        || real.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

pub(crate) fn top(folder: &Path) -> Option<PathBuf> {
    let real = plain(folder.canonicalize().ok()?);
    real.ancestors().find(|at| at.join(".git").exists()).map(Path::to_path_buf)
}

/// What a text in the file `from` names: beside that file, in the folder, or in the repository around it. Below the folder it
/// is a path from there with `/`, and otherwise the whole path.
pub fn find_from(folder: &Path, from: &str, path: &str) -> Option<String> {
    let found = places(folder, from, path).find_map(|place| find(folder, &place))?;
    let Some(inner) = below(folder, found.to_str()?) else {
        return Some(found.to_str()?.replace('\\', if cfg!(windows) { "/" } else { "\\" }));
    };
    with_slashes(&inner)
}

/// The nearest first, also where no file is.
fn places<'a>(folder: &'a Path, from: &str, path: &'a str) -> impl Iterator<Item = String> + 'a {
    let beside = folder.join(from).parent().filter(|_| !from.is_empty()).map(Path::to_path_buf);
    let path = spelled(path);
    let alone = !Path::new(&*path).has_root() && !path.contains(':');
    let places =
        [beside, Some(folder.to_path_buf())].into_iter().chain([top(folder)].into_iter().filter(move |_| alone));
    places.flatten().map(move |at| if alone { tidy(&at.join(&*path)) } else { path.clone().into_owned() })
}

/// It does not say which of these it is.
const NOT_SHARED: &str = "Not shared with the team: ignored by git, outside of the project, gone, or can hold keys.";

/// What git keeps or would keep, and none that holds keys. Without git nothing hidden, and never the whole home of the
/// person here. `only` names one of them.
pub(crate) fn shared(folder: &Path, only: Option<&str>) -> Result<Vec<String>, String> {
    let (real, home) = (plain(folder.canonicalize().map_err(|_| app::GONE)?), home());
    let top = top(folder);
    let git = top.is_some();
    // Some keep their settings in a repository that is their whole home.
    let project = git && top != home;
    if home.as_ref().is_none_or(|home| home.starts_with(&real)) || !project && of_programs(&real, home.as_deref()) {
        return Err(NOT_SHARED.into());
    }
    let mut files = match only {
        _ if git => changes::git_files(folder, only).map_err(app::text)?,
        Some(path) => vec![path.into()],
        None => changes::files(folder).map_err(app::text)?,
    };
    let hidden = |path: &str| path.split('/').any(|part| part.starts_with('.'));
    files.retain(|path| !has_keys(path) && (git || !hidden(path)));
    Ok(files)
}

/// The place in the folder where a file really is, when a teammate may open it. A link can lead to one that git ignores.
fn share(folder: &Path, path: &str) -> Option<String> {
    let inner = below(folder, path)?;
    let real = find(folder, inner.to_str()?)?.canonicalize().ok()?;
    let real = with_slashes(real.strip_prefix(folder.canonicalize().ok()?).ok()?)?;
    (!has_keys(inner.to_str()?) && shared(folder, Some(&real)).is_ok_and(|files| files == [real.as_str()]))
        .then_some(real)
}

/// For a teammate nothing outside of the folder is even looked at.
pub(crate) fn find_shared(folder: &Path, from: &str, path: &str) -> Option<String> {
    places(folder, from, path).find_map(|place| share(folder, &place))
}

pub(crate) fn opened_shared(folder: &Path, path: &str, known: Option<(SystemTime, u64)>) -> Opened {
    match share(folder, path) {
        Some(path) => opened(folder, &path, known),
        None => Opened { stamp: None, what: What::Nothing(NOT_SHARED.into()), bytes: Vec::new() },
    }
}

fn with_slashes(path: &Path) -> Option<String> {
    Some(path.components().map(|part| part.as_os_str().to_str()).collect::<Option<Vec<_>>>()?.join("/"))
}

/// By its words alone.
fn tidy(path: &Path) -> String {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(tidy.pop()),
            part => tidy.push(part),
        }
    }
    tidy.to_string_lossy().into_owned()
}

pub fn stamp(folder: &Path, path: &str) -> Option<(SystemTime, u64)> {
    let about = find(folder, path)?.metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// Reads the disk, and the filter for secrets takes its time.
pub fn text(folder: &Path, path: &str) -> Result<Diff, &'static str> {
    let diff = app::whole(&plain_name(path), &bytes(folder, path)?).ok_or(BINARY)?;
    Ok(covered(&of_keys(folder, path).unwrap_or_default(), diff))
}

/// Like `text`, with all secrets in it. Only for the window of this computer, after a click of the person, and never to keep
/// or to send.
pub fn uncovered(folder: &Path, path: &str) -> Result<Diff, &'static str> {
    let whole = changes::whole(&bytes(folder, path)?).ok_or(BINARY)?;
    let name = plain_name(path);
    let mut text = format!("--- a/{name}\n+++ b/{name}\n");
    for hunk in &whole.hunks {
        text += &format!("{}\n", hunk.heading);
        hunk.lines.iter().for_each(|line| text += &format!(" {}\n", line.text));
    }
    Ok(Diff { text, cut: whole.cut })
}

/// Only its ending says something in a diff, which cannot name every file.
fn plain_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

fn bytes(folder: &Path, path: &str) -> Result<Vec<u8>, &'static str> {
    let Some(file) = find(folder, path) else {
        let there = below(folder, path).is_some_and(|path| folder.join(path).symlink_metadata().is_ok());
        return Err(match () {
            _ if there => "This file cannot be shown.",
            _ if outside(folder, path).is_some() => {
                "This file is outside of the project and can hold keys, so it does not open here."
            }
            _ => "This file is no longer there.",
        });
    };
    let mut bytes = Vec::new();
    match std::fs::File::open(file).and_then(|file| file.take(LARGEST + 1).read_to_end(&mut bytes)) {
        Err(_) => Err("This file cannot be read."),
        Ok(0) => Err("This file is empty."),
        Ok(_) if heic::is(&bytes) => Err(heic::CANNOT),
        Ok(_) if bytes.len() as u64 > LARGEST => Err(TOO_LARGE),
        Ok(_) => Ok(bytes),
    }
}

/// `known` is what the other computer has of it.
pub(crate) fn opened(folder: &Path, path: &str, known: Option<(SystemTime, u64)>) -> Opened {
    // A time before 1970 has no form on the way. Windows keeps steps of 100 ns, and sends back only those as `known`.
    let stamp = stamp(folder, path).and_then(|(at, size)| {
        let since = at.duration_since(UNIX_EPOCH).ok()?;
        Some((at - Duration::from_nanos(u64::from(since.subsec_nanos() % 100)), size))
    });
    if stamp.is_some() && stamp == known {
        return Opened { stamp, what: What::Same, bytes: Vec::new() };
    }
    let picture = find(folder, path).and_then(|file| attached::sendable(vec![Picture::File(file)]).pop()?);
    let (what, bytes) = match (picture, || text(folder, path)) {
        (Some(bytes), _) => (What::Picture, bytes),
        (None, read) => match read() {
            Ok(diff) => (What::Text { cut: diff.cut }, diff.text.into_bytes()),
            Err(why) => (What::Nothing(why.into()), Vec::new()),
        },
    };
    Opened { stamp, what, bytes }
}

#[cfg(test)]
mod tests;
