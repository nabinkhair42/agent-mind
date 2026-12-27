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
use std::time::{SystemTime, UNIX_EPOCH};

/// A larger file is not shown.
const LARGEST: u64 = 4 << 20;

/// The path below the folder, by its words alone. Nothing outside may even be looked at: on Windows a path can name
/// another computer, and looking connects to it.
pub fn below(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let real = || folder.canonicalize().ok();
    let inner = path.strip_prefix(folder).map(Path::to_path_buf).ok();
    let inner = inner
        .or_else(|| path.has_root().then(real)?.and_then(|real| Some(path.strip_prefix(real).ok()?.to_path_buf())));
    let inner = inner.unwrap_or_else(|| path.to_path_buf());
    let plain: PathBuf = inner.components().filter(|part| *part != Component::CurDir).collect();
    (plain.file_name().is_some() && plain.components().all(|part| matches!(part, Component::Normal(_))))
        .then_some(plain)
}

/// The file, when it is there and may be read. Reads the disk.
pub fn find(folder: &Path, path: &str) -> Option<PathBuf> {
    let Some(inner) = below(folder, path) else { return outside(folder, path).filter(|real| is_open(folder, real)) };
    let place = folder.join(inner);
    let real = place.canonicalize().ok()?;
    // Its links lead nowhere outside the folder.
    (folder.is_absolute() && real.starts_with(folder.canonicalize().ok()?) && real.is_file()).then_some(place)
}

/// A file that is not below the folder by its words.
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

/// `~/a.rs`, and `/c/a.rs` as Git Bash writes `C:\a.rs`, which Claude Code uses on Windows.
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
fn plain(real: PathBuf) -> PathBuf {
    match real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|text| !text.starts_with("UNC")) {
        Some(text) => text.into(),
        None => real,
    }
}

/// Whether a file is one for keys, by its name.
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
    ) || name.starts_with(".env")
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"].iter().any(|key| name.starts_with(key))
        || matches!(end, "" | "json" | "yaml" | "yml" | "toml" | "ini" | "conf" | "txt" | "env" | "xml")
            && ["credential", "secret", "token", "password", "auth"].iter().any(|word| stem.contains(word))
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

/// The folder of the person here, as `plain` writes it.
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

/// The top of the repository that a folder is in.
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

/// Where a text in the file `from` can mean a path, the nearest first. It says nothing about whether a file is there.
fn places<'a>(folder: &'a Path, from: &str, path: &'a str) -> impl Iterator<Item = String> + 'a {
    let beside = folder.join(from).parent().filter(|_| !from.is_empty()).map(Path::to_path_buf);
    let path = spelled(path);
    let alone = !Path::new(&*path).has_root() && !path.contains(':');
    let places =
        [beside, Some(folder.to_path_buf())].into_iter().chain([top(folder)].into_iter().filter(move |_| alone));
    places.flatten().map(move |at| if alone { tidy(&at.join(&*path)) } else { path.clone().into_owned() })
}

/// Why a teammate does not get a file or a folder. It does not say which of these it is.
const NOT_SHARED: &str = "Not shared with the team: ignored by git, outside of the project, gone, or can hold keys.";

/// The files of a session's folder that a teammate may open, or only the one with this name in the list: what git keeps or
/// would keep, and none that holds keys. Without git nothing hidden, and never the whole home of the person here.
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

/// The same as `find_from` for a teammate, for whom nothing outside of the folder is even looked at.
pub(crate) fn find_shared(folder: &Path, from: &str, path: &str) -> Option<String> {
    places(folder, from, path).find_map(|place| share(folder, &place))
}

/// The same as `opened` for a teammate.
pub(crate) fn opened_shared(folder: &Path, path: &str, known: Option<(SystemTime, u64)>) -> Opened {
    match share(folder, path) {
        Some(path) => opened(folder, &path, known),
        None => Opened { stamp: None, what: What::Nothing(NOT_SHARED.into()), bytes: Vec::new() },
    }
}

fn with_slashes(path: &Path) -> Option<String> {
    Some(path.components().map(|part| part.as_os_str().to_str()).collect::<Option<Vec<_>>>()?.join("/"))
}

/// Without `.` and `..`, by its words alone.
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

/// By this one knows whether a file changed since it was read.
pub fn stamp(folder: &Path, path: &str) -> Option<(SystemTime, u64)> {
    let about = find(folder, path)?.metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// The text of a file, or why there is nothing to see. Reads the disk, and the filter for secrets takes its time.
pub fn text(folder: &Path, path: &str) -> Result<Diff, &'static str> {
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
        Err(_) => return Err("This file cannot be read."),
        Ok(0) => return Err("This file is empty."),
        Ok(_) if heic::is(&bytes) => return Err(heic::CANNOT),
        Ok(_) if bytes.len() as u64 > LARGEST => return Err("This file is too large to show."),
        Ok(_) => {}
    }
    // Only its ending says something here, and a diff cannot name every file.
    let name = path.rsplit('/').next().unwrap_or_default();
    let plain: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    app::whole(&plain, &bytes).ok_or("This file is binary.")
}

/// A file for another computer of the same person. `known` is what that one has of it.
pub(crate) fn opened(folder: &Path, path: &str, known: Option<(SystemTime, u64)>) -> Opened {
    // A time before 1970 has no form on the way.
    let stamp = stamp(folder, path).filter(|(at, _)| at.duration_since(UNIX_EPOCH).is_ok());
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
