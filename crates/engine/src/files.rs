//! The files below a session's folder, to read and never to change. A path comes from the text of an agent or from another
//! computer, so it counts only below that folder.

use crate::app::{self, Diff};
use agentmind::attached;
use agentmind::pictures::Picture;
use agentmind_sync::{Opened, What};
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
    let inner = inner.or_else(|| path.has_root().then(real)?.and_then(|real| Some(path.strip_prefix(real).ok()?.to_path_buf())));
    let inner = inner.unwrap_or_else(|| path.to_path_buf());
    let plain: PathBuf = inner.components().filter(|part| *part != Component::CurDir).collect();
    (plain.file_name().is_some() && plain.components().all(|part| matches!(part, Component::Normal(_)))).then_some(plain)
}

/// The file, when it is there and also its links lead nowhere outside the folder. Reads the disk.
pub fn find(folder: &Path, path: &str) -> Option<PathBuf> {
    let place = folder.join(below(folder, path)?);
    let real = place.canonicalize().ok()?;
    (folder.is_absolute() && real.starts_with(folder.canonicalize().ok()?) && real.is_file()).then_some(place)
}

/// What a file below the folder names, as the path of a file below the folder. That is beside itself, or else at the top.
pub fn find_from(folder: &Path, from: &str, path: &str) -> Option<String> {
    let mut near: Vec<&str> = from.split('/').collect();
    near.pop();
    let stays = path.split('/').all(|part| match part {
        "" | "." => true,
        ".." => near.pop().is_some(),
        part => {
            near.push(part);
            true
        }
    });
    let near = (stays && !Path::new(path).has_root()).then(|| near.join("/"));
    let found = near.iter().map(String::as_str).chain([path]).find_map(|path| find(folder, path))?;
    let parts = below(folder, found.to_str()?)?;
    Some(parts.components().map(|part| part.as_os_str().to_str()).collect::<Option<Vec<_>>>()?.join("/"))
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
        return Err(if there { "This file cannot be shown." } else { "This file is no longer there." });
    };
    let mut bytes = Vec::new();
    match std::fs::File::open(file).and_then(|file| file.take(LARGEST + 1).read_to_end(&mut bytes)) {
        Err(_) => return Err("This file cannot be read."),
        Ok(0) => return Err("This file is empty."),
        Ok(_) if bytes.len() as u64 > LARGEST => return Err("This file is too large to show."),
        Ok(_) => {}
    }
    // Only its ending says something here, and a diff cannot name every file.
    let name = path.rsplit('/').next().unwrap_or_default();
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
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
mod tests {
    use super::*;

    #[test]
    fn only_files_below_the_folder_are_found() {
        let root = std::env::temp_dir().join(format!("agentmind-files-{}", std::process::id()));
        let folder = root.join("shop");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src/cart.rs"), "").unwrap();
        std::fs::write(root.join("secret.rs"), "").unwrap();
        let found = Some(folder.join("src").join("cart.rs"));
        assert_eq!(find(&folder, "src/cart.rs"), found);
        assert_eq!(find(&folder, "./src/cart.rs"), found);
        assert_eq!(find(&folder, &folder.join("src/cart.rs").to_string_lossy()), found);
        assert_eq!(find(&folder, &folder.canonicalize().unwrap().join("src/cart.rs").to_string_lossy()), found);
        for bad in ["src", "src/none.rs", "../secret.rs", "src/../../secret.rs", &root.join("secret.rs").to_string_lossy(), ""] {
            assert_eq!(find(&folder, bad), None, "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("secret.rs"), folder.join("link.rs")).unwrap();
            assert_eq!(find(&folder, "link.rs"), None, "a link leads out of the folder");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
