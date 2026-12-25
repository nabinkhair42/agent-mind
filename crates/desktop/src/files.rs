//! The files that an agent names in its text. A text is not to be trusted, so a path counts only below the session's folder.

use crate::app::{self, Diff};
use crate::pictures;
use gpui_kit::RenderImage;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// A larger file is not shown.
const LARGEST: u64 = 4 << 20;
/// The longest side of a picture in memory.
pub const LONGEST: u32 = 1600;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Code,
    Data,
    Text,
    Picture,
}

/// A file as a text names it.
#[derive(Clone, PartialEq, Debug)]
pub struct Named {
    pub path: String,
    pub line: Option<u32>,
    pub kind: Kind,
}

impl Named {
    /// The folder with its last separator, and the name.
    pub fn parts(&self) -> (&str, &str) {
        self.path.split_at(self.path.rfind(['/', '\\']).map_or(0, |at| at + 1))
    }
}

/// None for what is no file by its name, such as a branch, a commit or a piece of code. It says nothing about whether the
/// file exists, so the look of a text never changes.
pub fn named(text: &str) -> Option<Named> {
    let text = text.strip_prefix("file://").unwrap_or(text);
    let (path, line) = without_line(text);
    let odd = |c: char| c.is_control() || " <>|*?\"'`$={},;".contains(c);
    if path.contains(odd) || path.contains("://") || path.starts_with("//") || path.starts_with("\\\\") {
        return None;
    }
    let name = path.rsplit(['/', '\\']).next()?;
    // `process.env` and `console.log` are code.
    let alone = name.len() == path.len();
    let kind = kind(name).filter(|_| !(alone && [".env", ".log"].iter().any(|end| name.len() > end.len() && name.ends_with(end))))?;
    Some(Named { path: path.into(), line, kind })
}

/// The address of a Markdown link or picture, in which other signs are written as `%20`.
pub fn linked(url: &str) -> Option<Named> {
    let mut named = named(&url.replace("%20", "_").replace(' ', "_"))?;
    let (path, _) = without_line(url.strip_prefix("file://").unwrap_or(url));
    named.path = path.replace("%20", " ");
    Some(named)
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
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "rb" | "java" | "kt" | "kts" | "swift" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "php" | "sh" | "bash" | "zsh" | "ps1" | "lua" | "dart"
        | "scala" | "ex" | "exs" | "sql" | "html" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" | "astro" | "graphql" | "proto" | "tf" | "nix" | "zig" => Kind::Code,
        "json" | "jsonc" | "jsonl" | "yaml" | "yml" | "toml" | "ini" | "env" | "lock" | "xml" | "plist" | "csv" | "conf" => Kind::Data,
        "md" | "mdx" | "txt" | "log" | "pdf" => Kind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" => Kind::Picture,
        _ => return None,
    };
    (!stem.is_empty()).then_some(kind)
}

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

/// What the side panel shows of a file.
pub enum Shown {
    Text(Diff),
    Picture(Arc<RenderImage>),
    /// Why there is nothing to see.
    Nothing(&'static str),
}

/// By this one knows whether a file changed since it was read.
pub fn stamp(folder: &Path, path: &str) -> Option<(SystemTime, u64)> {
    let about = find(folder, path)?.metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// Reads the disk, and the filter for secrets takes its time.
pub fn read(folder: &Path, path: &str) -> Shown {
    let Some(file) = find(folder, path) else {
        let there = below(folder, path).is_some_and(|path| folder.join(path).symlink_metadata().is_ok());
        return Shown::Nothing(if there { "This file cannot be shown." } else { "This file is no longer there." });
    };
    let name = path.rsplit('/').next().unwrap_or_default();
    if kind(name) == Some(Kind::Picture)
        && let Some(picture) = pictures::read(&file, LONGEST)
    {
        return Shown::Picture(picture);
    }
    let mut bytes = Vec::new();
    match std::fs::File::open(file).and_then(|file| file.take(LARGEST + 1).read_to_end(&mut bytes)) {
        Err(_) => return Shown::Nothing("This file cannot be read."),
        Ok(0) => return Shown::Nothing("This file is empty."),
        Ok(_) if bytes.len() as u64 > LARGEST => return Shown::Nothing("This file is too large to show."),
        Ok(_) => {}
    }
    // Only its ending says something here, and a diff cannot name every file.
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    app::whole(&plain, &bytes).map_or(Shown::Nothing("This file is binary."), Shown::Text)
}

/// The changed file that a text means. A name alone counts when only one file has it.
pub fn among<'a>(changed: &'a [String], folder: Option<&Path>, path: &str) -> Option<&'a String> {
    let path = folder.and_then(|folder| Path::new(path).strip_prefix(folder).ok()).map_or(path.into(), |inner| inner.to_string_lossy());
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    let same = |file: &&String| file.replace('\\', "/").strip_suffix(path).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
    let mut found = changed.iter().filter(same);
    let first = found.next()?;
    let whole = changed.iter().find(|file| file.replace('\\', "/") == path);
    whole.or_else(|| found.next().is_none().then_some(first))
}

/// The files of pictures in a Markdown text, to read them before they come into view.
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
mod tests {
    use super::*;

    #[test]
    fn files_are_told_from_code_branches_and_commits() {
        let read = |text: &str| named(text).map(|n| (n.path, n.line));
        let file = |path: &str, line| Some((path.to_string(), line));
        assert_eq!(read("src/cart.rs"), file("src/cart.rs", None));
        assert_eq!(read("cart.rs:42"), file("cart.rs", Some(42)));
        assert_eq!(read("src/cart.rs:42:7"), file("src/cart.rs", Some(42)));
        assert_eq!(read("src/cart.rs:42-50"), file("src/cart.rs", Some(42)));
        assert_eq!(read("app/[id]/(shop)/page.tsx#L3-L9"), file("app/[id]/(shop)/page.tsx", Some(3)));
        assert_eq!(read(r"C:\shop\cart.rs:42"), file(r"C:\shop\cart.rs", Some(42)));
        assert_eq!(read(".env.local"), file(".env.local", None));
        let code = [
            "main", "feature/cart", "release/1.2", "1a2b3c4", "cart.total()", "process.env", "console.log", "cat src/cart.rs", "https://a.example/cart.rs", "*.rs", ".rs", "$HOME/a.rs", "std::fs", "a.rs:0:",
            r"\\evil.example\share\a.png", "//evil.example/a.png", "",
        ];
        for text in code {
            assert_eq!(read(text), None, "{text}");
        }
        let spaced = linked("My%20shop/cart.rs#L4").unwrap();
        assert_eq!((spaced.parts(), spaced.line), (("My shop/", "cart.rs"), Some(4)));
        assert_eq!(linked("https://a.example/a.png"), None);
    }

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

    #[test]
    fn a_file_is_read_with_limits_and_without_its_secrets() {
        let root = std::env::temp_dir().join(format!("agentmind-read-{}", std::process::id()));
        let folder = root.join("shop");
        std::fs::create_dir_all(folder.join("docs")).unwrap();
        let put = |path: &str, bytes: &[u8]| std::fs::write(folder.join(path), bytes).unwrap();
        put("docs/a b.rs", b"let a = 1;\r\npassword = abcdefgh\r\n\xe2\x80\xaeb");
        put("a.bin", b"a\0b");
        put("none.txt", b"");
        put("large.txt", &vec![b'a'; LARGEST as usize + 1]);
        put("logo.svg", b"<svg/>");
        put("bad.png", b"\x89PNG\0");
        image::RgbaImage::new(40, 20).save(folder.join("logo.png")).unwrap();
        std::fs::write(root.join("out.rs"), "out").unwrap();
        let text = |path: &str| match read(&folder, path) {
            Shown::Text(diff) => diff.text,
            Shown::Picture(picture) => format!("{} wide", picture.size(0).width.0),
            Shown::Nothing(why) => why.into(),
        };
        assert_eq!(text("docs/a b.rs"), "--- a/a_b.rs\n+++ b/a_b.rs\n@@ -1,3 +1,3 @@\n let a = 1;\n password = [secret removed: password]\n <U+202E>b\n");
        assert_eq!(text("logo.svg"), "--- a/logo.svg\n+++ b/logo.svg\n@@ -1,1 +1,1 @@\n <svg/>\n");
        assert_eq!([text("logo.png"), text("a.bin"), text("bad.png")], ["40 wide", "This file is binary.", "This file is binary."]);
        assert_eq!([text("none.txt"), text("large.txt")], ["This file is empty.", "This file is too large to show."]);
        assert_eq!([text("gone.rs"), text("../out.rs"), text("docs")], ["This file is no longer there.", "This file is no longer there.", "This file cannot be shown."]);
        // A document names files beside itself, or from the top.
        let named = |path: &str| find_from(&folder, "docs/guide.md", path);
        assert_eq!([named("a b.rs"), named("../a.bin"), named("a.bin")], [Some("docs/a b.rs".into()), Some("a.bin".into()), Some("a.bin".into())]);
        assert_eq!([named("../../out.rs"), named("none.rs"), named("/a.bin")], [None, None, None]);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("out.rs"), folder.join("link.rs")).unwrap();
            assert_eq!(text("link.rs"), "This file cannot be shown.", "a link leads out of the folder");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_changed_file_is_known_by_its_name_when_only_one_has_it() {
        let changed = ["src/cart.rs", "tests/cart.rs", "src/money.rs", "money.rs"].map(String::from);
        let among = |path: &str| among(&changed, Some(Path::new("/work/shop")), path).map(String::as_str);
        assert_eq!(among("src/cart.rs"), Some("src/cart.rs"));
        assert_eq!(among("/work/shop/tests/cart.rs"), Some("tests/cart.rs"));
        assert_eq!(among("cart.rs"), None);
        assert_eq!(among("money.rs"), Some("money.rs"));
        assert_eq!(among("rt.rs"), None);
    }

    #[test]
    fn the_site_is_where_the_address_really_leads() {
        assert_eq!(site("https://github.com/acme/shop"), "github.com");
        assert_eq!(site("https://github.com@evil.example/acme"), "evil.example");
        assert_eq!(site(r"https://evil.example\@github.com"), "evil.example");
        assert_eq!(site("http://localhost:3000?x=@a"), "localhost:3000");
        assert_eq!(pictures("a ![x](docs/a.png \"t\") ![](https://a.example/b.png) ![y](c.png)").collect::<Vec<_>>(), ["docs/a.png", "c.png"]);
    }
}
