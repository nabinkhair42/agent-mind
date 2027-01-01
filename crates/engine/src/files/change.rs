//! Writing in a person's folder, after a click or a key of theirs and never by itself (ADR 0053). `below` beside this is the
//! border: nothing here ever reaches out of the folder of the session, and never into `.git`.

use super::{below, has_keys, plain, stamp};
use agentmind::secrets::clean;
pub use agentmind_sync::{Counted, Edit, LARGEST_EDIT_THERE, MOST_COUNTED, Saved, Stamp};
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const OUTSIDE: &str = "This is outside of the folder of this session.";
pub const GIT: &str = "This is git's own folder.";
pub const OVER: &str = "There is already something with that name.";
pub const NOTHING: &str = "This is no longer there.";
pub const CANNOT: &str = "This cannot be changed here.";
pub const INTO_ITSELF: &str = "A folder cannot go into itself.";
/// On this device the text only lies in memory. A file of another device travels in one question, so that one is smaller.
pub const LARGEST_EDIT: u64 = 1024 * 1024;

/// Says the limit, because a person can only shorten a file when they know it.
fn too_large(most: u64) -> String {
    let size = if most >= 1 << 20 { format!("{} MB", most >> 20) } else { format!("{} KB", most >> 10) };
    format!("A file to edit can have {size} at most.")
}
pub const NOT_TEXT: &str = "This file is not text that can be edited.";
/// What each system calls the place that `trash` moves into.
pub const TRASH: &str = if cfg!(target_os = "windows") { "Recycle Bin" } else { "Trash" };

/// What `agentmind::secrets::clean` writes in place of a secret (`MARKER` in `crates/graph/src/secrets.rs`). The text of a
/// reading view must never be saved over the true one, and this is what gives it away.
const COVERED_MARK: &str = "[secret removed: ";
pub const COVERED: &str = "A covered value is in this text, and it must never be saved over the true one.";
/// On another device the click for "Show the values" would send the secrets over the connection (ADR 0044 and 0045).
pub const KEYS_THERE: &str = "A file that can hold keys can only be edited on the device that has it.";

/// Where a write may go: below the folder, never in `.git`, and with no link on the way that leads out of the folder. The
/// place itself need not be there yet.
pub fn place(folder: &Path, path: &str) -> Result<PathBuf, String> {
    let inner = below(folder, path).ok_or(OUTSIDE)?;
    if inner.components().any(|part| is_git(part.as_os_str())) {
        return Err(GIT.into());
    }
    let root = plain(folder.canonicalize().map_err(|_| NOTHING)?);
    // Each folder on the way that is there already may be a link, and a link can lead out.
    let mut at = root.clone();
    for part in inner.components() {
        at = at.join(part);
        if let Ok(real) = at.canonicalize() {
            at = plain(real);
            let Ok(inner) = at.strip_prefix(&root) else { return Err(OUTSIDE.into()) };
            // A link can lead into git's own folder under a name of its own, which the words of the path do not show.
            if inner.components().any(|part| is_git(part.as_os_str())) {
                return Err(GIT.into());
            }
        }
    }
    Ok(folder.join(inner))
}

/// Windows takes a name with dots or spaces at its end for the one without them, knows `.git` as `GIT~1` as well, and all
/// three systems can be blind to upper and lower case. So a folder of a person that is really called `git~1` is refused too.
fn is_git(part: &OsStr) -> bool {
    let name = part.to_string_lossy();
    let name = name.trim_end_matches(['.', ' ']);
    name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case("git~1")
}

pub fn make_file(folder: &Path, path: &str) -> Result<(), String> {
    let place = place(folder, path)?;
    parents(&place)?;
    // Never over anything, also where the file system is blind to upper and lower case.
    std::fs::File::create_new(&place).map(drop).map_err(why)
}

pub fn make_folder(folder: &Path, path: &str) -> Result<(), String> {
    let place = place(folder, path)?;
    parents(&place)?;
    std::fs::create_dir(&place).map_err(why)
}

/// Rename and move, files and folders. The folders on the way to `to` are made, as for a new file.
pub fn move_file(folder: &Path, from: &str, to: &str) -> Result<(), String> {
    let (from, to) = (place(folder, from)?, place(folder, to)?);
    if from.symlink_metadata().is_err() {
        return Err(NOTHING.into());
    }
    // Before the folders on the way are made, which would otherwise be left behind.
    if to.starts_with(&from) && to != from {
        return Err(INTO_ITSELF.into());
    }
    // A rename writes over what is in the way without a word, so it is asked for first. Only the same name in the same
    // folder, spelled with other upper and lower case, is let through: on such a file system it is the file itself. Where
    // both paths only lead to the same file — a link and what it points to — a rename would put the link over the file.
    if to.symlink_metadata().is_ok() && !only_case(&from, &to) {
        return Err(OVER.into());
    }
    parents(&to)?;
    std::fs::rename(&from, &to).map_err(why)
}

fn only_case(from: &Path, to: &Path) -> bool {
    let named = |at: &Path| Some(at.file_name()?.to_string_lossy().to_lowercase());
    from.parent() == to.parent() && from.file_name() != to.file_name() && named(from) == named(to)
}

/// Into the trash of the system, never deleted for good. Gives what that system calls the place.
pub fn trash(folder: &Path, path: &str) -> Result<&'static str, String> {
    let place = place(folder, path)?;
    if place.symlink_metadata().is_err() {
        return Err(NOTHING.into());
    }
    // Only the words of the system itself, because the other ones of `trash` name the whole path, which the device that
    // asks may not see. A file system of its own, a network share or a folder on Linux without a trash beside it ends here.
    into_trash(&place).map_err(|e| match e {
        trash::Error::Os { description, .. } => format!("It could not go to the {TRASH}: {description}."),
        _ => format!("There is no {TRASH} for this place, so it is still where it was."),
    })?;
    Ok(TRASH)
}

/// On a Mac the crate asks Finder through `osascript` by default, and macOS would ask the person for the right to
/// control Finder for it. `NSFileManager` needs no right of its own; in Finder "Put Back" can be missing then (ADR 0053).
#[cfg(target_os = "macos")]
fn into_trash(place: &Path) -> Result<(), trash::Error> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos as _};
    let mut how = trash::TrashContext::default();
    how.set_delete_method(DeleteMethod::NsFileManager);
    how.delete(place)
}

#[cfg(not(target_os = "macos"))]
fn into_trash(place: &Path) -> Result<(), trash::Error> {
    trash::delete(place)
}

pub fn edit(folder: &Path, path: &str) -> Result<Edit, String> {
    opened(folder, path, LARGEST_EDIT)
}

fn opened(folder: &Path, path: &str, most: u64) -> Result<Edit, String> {
    let place = place(folder, path)?;
    // Before the text, so that a change in between makes the stamp older than what was read, never newer: a save then says
    // `Changed` instead of writing over that change.
    let stamp = stamp(folder, path).ok_or(NOTHING)?;
    if stamp.1 > most {
        return Err(too_large(most));
    }
    let bytes = std::fs::read(&place).map_err(why)?;
    if bytes.len() as u64 > most {
        return Err(too_large(most));
    }
    let (text, _) = shown(&bytes).ok_or(NOT_TEXT)?;
    Ok(Edit { text, stamp })
}

pub fn save(folder: &Path, path: &str, text: &str, stamp: Stamp) -> Result<Saved, String> {
    written(folder, path, text, stamp, LARGEST_EDIT)
}

fn written(folder: &Path, path: &str, text: &str, opened: Stamp, most: u64) -> Result<Saved, String> {
    let place = place(folder, path)?;
    let now = stamp(folder, path).ok_or(NOTHING)?;
    if now != opened {
        return Ok(Saved::Changed);
    }
    let was = std::fs::read(&place).map_err(why)?;
    let (_, form) = shown(&was).ok_or(NOT_TEXT)?;
    if text.contains(COVERED_MARK) && !String::from_utf8_lossy(&was).contains(COVERED_MARK) {
        return Err(COVERED.into());
    }
    let bytes = form.bytes(text);
    if bytes.len() as u64 > most {
        return Err(too_large(most));
    }
    // A link that stays below the folder keeps its place; the file it names is written.
    let real = place.canonicalize().map_err(why)?;
    whole(&real, &bytes)?;
    stamp(folder, path).map(Saved::Done).ok_or_else(|| NOTHING.into())
}

/// `edit` for another device, which never gets a file that can hold keys or in which the filter covers something: the click
/// for "Show the values" would send the secrets over the connection (ADR 0044 and 0045).
pub fn edit_there(folder: &Path, path: &str) -> Result<Edit, String> {
    let edit = opened(folder, path, LARGEST_EDIT_THERE)?;
    let real = || Some(place(folder, path).ok()?.canonicalize().ok()?.to_string_lossy().into_owned());
    let keys = has_keys(path) || real().is_some_and(|real| has_keys(&real));
    if keys || clean(&edit.text) != edit.text { Err(KEYS_THERE.into()) } else { Ok(edit) }
}

pub fn save_there(folder: &Path, path: &str, text: &str, opened: Stamp) -> Result<Saved, String> {
    edit_there(folder, path)?;
    written(folder, path, text, opened, LARGEST_EDIT_THERE)
}

/// Everything below that folder, what git ignores as well, so that the question before the trash says a true number. A link
/// counts as one and is not followed: it leads to files that stay where they are. Stops at `MOST_COUNTED`.
pub fn count(folder: &Path, path: &str) -> Result<Counted, String> {
    let place = place(folder, path)?;
    let mut counted = Counted::default();
    let mut todo = vec![place];
    while let Some(at) = todo.pop() {
        for entry in std::fs::read_dir(&at).map_err(why)?.flatten() {
            if counted.files >= MOST_COUNTED {
                return Ok(Counted { more: true, ..counted });
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !is_git(&entry.file_name()) => todo.push(entry.path()),
                Ok(kind) if kind.is_dir() => {}
                _ => counted.files += 1,
            }
        }
    }
    Ok(counted)
}

/// Whole or not at all: a file beside it, then a rename, with the rights of the file that was there.
fn whole(real: &Path, bytes: &[u8]) -> Result<(), String> {
    // A rename asks only the folder, so a file that nobody may write would go without a word.
    if real.metadata().is_ok_and(|about| about.permissions().readonly()) {
        return Err(CANNOT.into());
    }
    let name = real.file_name().unwrap_or(OsStr::new("file")).to_string_lossy().into_owned();
    let beside = real.with_file_name(format!(".{name}.agentmind-{}", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create_new(&beside)?;
        // Before the text, so that the values of a file with keys are never there for anybody to read.
        if let Ok(about) = real.metadata() {
            let _ = std::fs::set_permissions(&beside, about.permissions());
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&beside, real)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        why(e)
    })
}

fn parents(place: &Path) -> Result<(), String> {
    match place.parent() {
        Some(up) => std::fs::create_dir_all(up).map_err(why),
        None => Ok(()),
    }
}

fn why(e: std::io::Error) -> String {
    use std::io::ErrorKind::{AlreadyExists, NotFound, PermissionDenied};
    match e.kind() {
        AlreadyExists => OVER.into(),
        NotFound => NOTHING.into(),
        PermissionDenied => CANNOT.into(),
        // The words of the system name no path of the person, only the kind of what went wrong.
        _ => format!("This did not work: {}.", e.kind()),
    }
}

/// How the text of a file is written back: a BOM, and CRLF where every line of it ends that way.
struct Form {
    bom: bool,
    crlf: bool,
}

impl Form {
    fn bytes(&self, text: &str) -> Vec<u8> {
        // Where the file had them all, each line gets its CR back, also a line that the person wrote with one already.
        let text = match self.crlf {
            true => text.replace("\r\n", "\n").replace('\n', "\r\n"),
            false => text.to_string(),
        };
        let mut bytes = if self.bom { vec![0xEF, 0xBB, 0xBF] } else { Vec::new() };
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }
}

/// The text as the editor shows it, and how to write it back. None for what is no text. A file whose line ends are not all
/// the same keeps its `\r` in the text, so that no line changes that the person did not change. The end of the file needs
/// nothing: what was read ends as the file does.
fn shown(bytes: &[u8]) -> Option<(String, Form)> {
    let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let text = std::str::from_utf8(&bytes[usize::from(bom) * 3..]).ok()?;
    if text.contains('\0') {
        return None;
    }
    let crlf = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
    Some((if crlf { text.replace("\r\n", "\n") } else { text.into() }, Form { bom, crlf }))
}

#[cfg(test)]
mod tests;
