//! The files that an agent names in its text. A text is not to be trusted, so `agentmind_engine::files` says which of them open.

use crate::app::{self, App, Diff, What};
use crate::pictures::{self, Sent};
pub use agentmind_engine::files::{find, find_from};
use agentmind_engine::files::{stamp, text};
use gpui_kit::RenderImage;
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

/// The address of a Markdown link or picture, in which other signs are written as `%20`.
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

fn decoded(text: &str) -> String {
    let (mut bytes, mut rest) = (Vec::with_capacity(text.len()), text.as_bytes());
    while let Some((first, more)) = rest.split_first() {
        let sign =
            (*first == b'%').then(|| u8::from_str_radix(std::str::from_utf8(more.get(..2)?).ok()?, 16).ok()).flatten();
        bytes.push(sign.unwrap_or(*first));
        rest = if sign.is_some() { &more[2..] } else { more };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.into())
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
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" => Kind::Picture,
        _ => return None,
    };
    (!stem.is_empty()).then_some(kind)
}

/// What the side panel shows of a file.
pub enum Shown {
    Text(Diff),
    Picture(Arc<RenderImage>),
    /// Why there is nothing to see.
    Nothing(String),
}

/// Where the files of a session are.
#[derive(Clone)]
pub enum Root {
    Here(PathBuf),
    /// On another computer, which gives them only to the same person. With the session.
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

    /// See `App::files`.
    pub fn list(&self, app: &App) -> Result<Vec<String>, String> {
        match self {
            Self::Here(folder) if !folder.is_dir() => Err(app::GONE.into()),
            Self::Here(folder) => app.files(app::HERE, &folder.to_string_lossy()),
            Self::There(app, session) => app.session_files(session),
        }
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
            What::Nothing(why) => Shown::Nothing(why),
            What::Picture => pictures::decode(&file.bytes, LONGEST)
                .map_or(Shown::Nothing("This file cannot be shown.".into()), Shown::Picture),
            What::Text { cut } => Shown::Text(Diff { text: String::from_utf8_lossy(&file.bytes).into_owned(), cut }),
        };
        Some((file.stamp, shown))
    }

    /// A picture that a text in the file `from` names.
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

fn read(folder: &Path, path: &str) -> Shown {
    let named = kind(path.rsplit('/').next().unwrap_or_default()) == Some(Kind::Picture);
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
            "main",
            "feature/cart",
            "release/1.2",
            "1a2b3c4",
            "cart.total()",
            "process.env",
            "console.log",
            "cat src/cart.rs",
            "https://a.example/cart.rs",
            "*.rs",
            ".rs",
            "$HOME/a.rs",
            "std::fs",
            "a.rs:0:",
            r"\\evil.example\share\a.png",
            "//evil.example/a.png",
            "",
        ];
        for text in code {
            assert_eq!(read(text), None, "{text}");
        }
        let spaced = linked("My%20shop/cart.rs#L4").unwrap();
        assert_eq!((spaced.parts(), spaced.line), (("My shop/", "cart.rs"), Some(4)));
        assert_eq!(linked("https://a.example/a.png"), None);
        let linked = |url: &str| linked(url).map(|n| (n.path, n.line));
        assert_eq!(linked("file:///C:/My%20shop/k%C3%A4se.rs#L4"), file("C:/My shop/käse.rs", Some(4)));
        assert_eq!(
            [linked("/C:/shop/cart.rs:7"), linked("file:///work/a%2Cb.png"), linked("100%.rs")],
            [file("C:/shop/cart.rs", Some(7)), file("/work/a,b.png", None), file("100%.rs", None)]
        );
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
        put("large.txt", &vec![b'a'; (4 << 20) + 1]);
        put("logo.svg", b"<svg/>");
        put("bad.png", b"\x89PNG\0");
        image::RgbaImage::new(40, 20).save(folder.join("logo.png")).unwrap();
        std::fs::write(root.join("out.rs"), "out").unwrap();
        let text = |path: &str| match read(&folder, path) {
            Shown::Text(diff) => diff.text,
            Shown::Picture(picture) => format!("{} wide", picture.size(0).width.0),
            Shown::Nothing(why) => why,
        };
        assert_eq!(
            text("docs/a b.rs"),
            "--- a/a_b.rs\n+++ b/a_b.rs\n@@ -1,3 +1,3 @@\n let a = 1;\n password = [secret removed: password]\n <U+202E>b\n"
        );
        assert_eq!(text("logo.svg"), "--- a/logo.svg\n+++ b/logo.svg\n@@ -1,1 +1,1 @@\n <svg/>\n");
        assert_eq!(
            [text("logo.png"), text("a.bin"), text("bad.png")],
            ["40 wide", "This file is binary.", "This file is binary."]
        );
        assert_eq!([text("none.txt"), text("large.txt")], ["This file is empty.", "This file is too large to show."]);
        assert_eq!([text("gone.rs"), text("docs")], ["This file is no longer there.", "This file cannot be shown."]);
        // A document names files beside itself, or from the top.
        let named = |path: &str| find_from(&folder, "docs/guide.md", path);
        assert_eq!(
            [named("a b.rs"), named("../a.bin"), named("a.bin")],
            [Some("docs/a b.rs".into()), Some("a.bin".into()), Some("a.bin".into())]
        );
        assert_eq!([named("none.rs"), named("/a.bin")], [None, None]);
        assert!(named("../../out.rs").unwrap().ends_with("/out.rs"));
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
        let there = |path: &str| super::among(&changed, None, path).map(String::as_str);
        assert_eq!(
            [there(r"C:\work\shop\src\cart.rs"), there("/work/shop/src/money.rs"), there("/work/shop/other.rs")],
            [Some("src/cart.rs"), Some("src/money.rs"), None]
        );
    }

    #[test]
    fn the_site_is_where_the_address_really_leads() {
        assert_eq!(site("https://github.com/acme/shop"), "github.com");
        assert_eq!(site("https://github.com@evil.example/acme"), "evil.example");
        assert_eq!(site(r"https://evil.example\@github.com"), "evil.example");
        assert_eq!(site("http://localhost:3000?x=@a"), "localhost:3000");
        assert_eq!(
            pictures("a ![x](docs/a.png \"t\") ![](https://a.example/b.png) ![y](c.png)").collect::<Vec<_>>(),
            ["docs/a.png", "c.png"]
        );
    }
}
