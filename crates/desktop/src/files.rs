//! The files that an agent names in its text. A text is not to be trusted, so a path counts only below the session's folder.

use std::path::{Component, Path, PathBuf};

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

fn kind(name: &str) -> Option<Kind> {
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
