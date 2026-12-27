//! The files that a session names, to read and never to change. A path comes from the text of an agent or from another
//! device of the same person. Outside of the project it counts only when the file is none that holds keys.

use crate::app::{self, Diff};
use agentmind::attached;
use agentmind::pictures::{Picture, heic};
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
    let home = std::env::home_dir().and_then(|home| home.canonicalize().ok()).map(plain);
    if top(folder).is_some_and(|top| Some(&top) != home.as_ref() && real.starts_with(top)) {
        return true;
    }
    // Programs keep what they sign in with in hidden folders and in these. A text or a picture there is a plan or a screenshot.
    let harmless = matches!(end.as_str(), "md" | "png" | "jpg" | "jpeg" | "gif" | "webp");
    let within = |parts: &[&str]| {
        home.as_ref().is_some_and(|home| real.starts_with(parts.iter().fold(home.clone(), |at, part| at.join(part))))
    };
    let kept = within(&["Library"]) || within(&["AppData"]) && !within(&["AppData", "Local", "Temp"]);
    harmless || !kept && !real.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

/// The top of the repository that a folder is in.
pub(crate) fn top(folder: &Path) -> Option<PathBuf> {
    let real = plain(folder.canonicalize().ok()?);
    real.ancestors().find(|at| at.join(".git").exists()).map(Path::to_path_buf)
}

/// What a text in the file `from` names: beside that file, in the folder, or in the repository around it. Below the folder it
/// is a path from there with `/`, and otherwise the whole path.
pub fn find_from(folder: &Path, from: &str, path: &str) -> Option<String> {
    let beside = folder.join(from).parent().filter(|_| !from.is_empty()).map(Path::to_path_buf);
    let path = spelled(path);
    let alone = !Path::new(&*path).has_root() && !path.contains(':');
    let places = [beside, Some(folder.to_path_buf())].into_iter().chain([top(folder)].into_iter().filter(|_| alone));
    let found = places
        .flatten()
        .find_map(|at| find(folder, if alone { tidy(&at.join(&*path)) } else { path.clone().into_owned() }.as_str()))?;
    let Some(inner) = below(folder, found.to_str()?) else {
        return Some(found.to_str()?.replace('\\', if cfg!(windows) { "/" } else { "\\" }));
    };
    Some(inner.components().map(|part| part.as_os_str().to_str()).collect::<Option<Vec<_>>>()?.join("/"))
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
mod tests {
    use super::*;

    #[test]
    fn a_file_is_found_as_a_text_names_it_and_one_with_keys_only_in_the_project() {
        let root = std::env::temp_dir().join(format!("agentmind-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (shop, folder) = (root.join("shop"), root.join("shop").join("web"));
        for path in [
            "shop/.git/HEAD",
            "shop/web/src/cart.rs",
            "shop/web/docs/guide.md",
            "shop/money.rs",
            "shop/web/key.pem",
            "notes.rs",
            "key.pem",
            "auth.json",
            ".tool/plan.md",
            ".tool/login.json",
        ] {
            std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            std::fs::write(root.join(path), "made up").unwrap();
        }
        let whole = |path: &str| root.join(path).to_string_lossy().into_owned();
        let real =
            |path: &str| Some(plain(root.join(path).canonicalize().unwrap()).to_string_lossy().replace('\\', "/"));
        let named = |from: &str, path: &str| find_from(&folder, from, path);
        let cart = Some("src/cart.rs".to_string());
        for path in [
            "src/cart.rs",
            "./src/cart.rs",
            "src/../src/cart.rs",
            &whole("shop/web/src/cart.rs"),
            &shop.canonicalize().unwrap().join("web/src/cart.rs").to_string_lossy(),
            "web/src/cart.rs",
        ] {
            assert_eq!(named("", path), cart, "{path}");
        }
        assert_eq!(
            [named("docs/guide.md", "../src/cart.rs"), named("docs/guide.md", "src/cart.rs")],
            [cart.clone(), cart]
        );
        // Outside of the folder it has its whole path.
        assert_eq!([named("", "money.rs"), named("", "../money.rs")], [real("shop/money.rs"), real("shop/money.rs")]);
        assert_eq!(
            [named("", "../../notes.rs"), named("", &whole("notes.rs")), named("", &whole(".tool/plan.md"))],
            [real("notes.rs"), real("notes.rs"), real(".tool/plan.md")]
        );
        assert_eq!(named("", "key.pem").as_deref(), Some("key.pem"), "the person's own project");
        for bad in [
            "../../key.pem",
            "../../auth.json",
            &whole(".tool/login.json"),
            "src",
            "none.rs",
            "",
            "//evil.example/a.rs",
            r"\\evil.example\a.rs",
        ] {
            assert_eq!(named("", bad), None, "{bad}");
        }
        assert!(
            text(&folder, &whole("key.pem")).unwrap_err().contains("can hold keys")
                && text(&folder, &whole("gone.rs")).unwrap_err().contains("no longer there")
        );
        assert!(text(&folder, &whole("notes.rs")).unwrap().text.contains("made up"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("notes.rs"), folder.join("link.rs")).unwrap();
            std::os::unix::fs::symlink(root.join("key.pem"), root.join("shown.rs")).unwrap();
            assert_eq!(
                [named("", "link.rs"), named("", &whole("shown.rs"))],
                [None, None],
                "a link does not say where it leads"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
