//! What `@` and `/` in a text ask for, and which files of a project fit.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// More rows than anybody reads. Typing on is faster than scrolling.
pub const MOST: usize = 100;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Asks {
    /// A file, a folder or another session.
    File,
    Command,
}

/// What the word before the caret asks for, and where it stands. An `@` counts where a word can begin, so not in a mail
/// address. A `/` counts only as the very first letter, because agents read a command only there.
pub fn asks(text: &str, caret: usize) -> Option<(Asks, Range<usize>)> {
    let before = text.get(..caret)?;
    let word = before.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(ix, c)| ix + c.len_utf8());
    if word == 0 && before.starts_with('/') {
        return (!before[1..].contains('/')).then_some((Asks::Command, 0..caret));
    }
    // Only the letters of a mail address, because some languages have no spaces between their words.
    let begins = |at: usize| !before[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "/._-+\"".contains(c));
    // A quote lets the name have spaces, until the next one.
    if let Some(at) = before.rfind("@\"").filter(|at| begins(*at) && !before[at + 2..].contains(['"', '\n'])) {
        return Some((Asks::File, at..caret));
    }
    let at = before[word..].match_indices('@').map(|(ix, _)| word + ix).find(|at| begins(*at))?;
    Some((Asks::File, at..caret))
}

/// How the path of a file or the title of a session stands in the text that the agent gets. With quotes a space does not
/// end it.
pub fn mention(name: &str) -> String {
    if name.contains(char::is_whitespace) { format!("@\"{name}\"") } else { format!("@{name}") }
}

/// The title of a session for a sentence: one line, and not longer than one reads there.
pub fn title(title: &str) -> String {
    const LONG: usize = 48;
    let title = title.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ").replace('"', "'");
    if title.chars().count() <= LONG { title } else { format!("{}…", title.chars().take(LONG - 1).collect::<String>().trim_end()) }
}

/// Where the text names one of these, so that a draft that comes back shows them as before. The keys are what `mention`
/// made.
pub fn mentions<'a, T>(text: &str, known: &'a BTreeMap<String, T>) -> Vec<(Range<usize>, &'a str)> {
    let (mut found, mut from) = (Vec::new(), 0);
    while let Some(at) = text[from..].find('@').map(|ix| from + ix) {
        let ends = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || "/_-".contains(c));
        let here = |name: &&String| text[at..].strip_prefix(name.as_str()).is_some_and(ends);
        let longest = known.keys().filter(here).max_by_key(|name| name.len());
        let end = longest.map_or(at + 1, |name| at + name.len());
        found.extend(longest.map(|name| (at..end, name.as_str())));
        from = end;
    }
    found
}

/// A file or a folder of a project. The path of a folder ends with `/`.
#[derive(Clone, PartialEq, Debug)]
pub struct File {
    pub path: String,
    low: String,
    /// Where its name begins in `low`.
    name: usize,
}

impl File {
    fn new(path: String) -> Self {
        let low = path.trim_end_matches('/').to_lowercase();
        Self { name: low.rfind('/').map_or(0, |ix| ix + 1), low, path }
    }

    pub fn folder(&self) -> bool {
        self.path.ends_with('/')
    }

    /// Its name, and the folder it is in.
    pub fn parts(&self) -> (&str, &str) {
        let path = self.path.trim_end_matches('/');
        path.rsplit_once('/').map_or((path, ""), |(folder, name)| (name, folder))
    }

    /// How well it fits, the smallest is the best. What stands in the name counts more than what stands in the path.
    fn fits(&self, query: &str) -> Option<u8> {
        let name = &self.low[self.name..];
        let part = |ix: usize| name[..ix].ends_with(|c: char| !c.is_alphanumeric());
        Some(match name.find(query) {
            _ if query.is_empty() => self.low.matches('/').count().min(9) as u8,
            Some(0) if name.len() == query.len() || name.as_bytes()[query.len()] == b'.' => 0,
            Some(0) => 1,
            Some(ix) if part(ix) => 2,
            Some(_) => 3,
            None if self.low.contains(query) => 4,
            None if in_order(query, name) => 5,
            None if in_order(query, &self.low) => 6,
            None => return None,
        })
    }
}

/// Whether all letters come in this order, with others between them.
fn in_order(query: &str, text: &str) -> bool {
    let mut left = text.bytes();
    query.bytes().all(|wanted| left.any(|b| b == wanted))
}

/// The files of a project and the folders they are in.
#[derive(PartialEq, Debug, Default)]
pub struct Files(Vec<File>);

impl Files {
    pub fn new(mut paths: Vec<String>) -> Self {
        // A line break in a name could hide what is sent.
        paths.retain(|path| !path.is_empty() && !path.contains(char::is_control));
        let folders: BTreeSet<&str> = paths.iter().flat_map(|path| path.match_indices('/').map(|(ix, _)| &path[..=ix])).collect();
        let folders: Vec<_> = folders.into_iter().map(|folder| File::new(folder.into())).collect();
        Self(paths.into_iter().map(File::new).chain(folders).collect())
    }

    /// The best ones for what was typed. Of two that fit equally well, the one with the shorter path.
    pub fn find(&self, query: &str) -> Vec<&File> {
        let query = query.trim_start_matches(['"', '/']).trim_start_matches("./").trim_end_matches('/').to_lowercase();
        let mut found: Vec<_> = self.0.iter().filter_map(|file| Some((file.fits(&query)?, file.path.len(), file.path.as_str(), file))).collect();
        let order = |a: &(u8, usize, &str, &File), b: &(u8, usize, &str, &File)| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2));
        if found.len() > MOST {
            found.select_nth_unstable_by(MOST, order);
            found.truncate(MOST);
        }
        found.sort_unstable_by(order);
        found.into_iter().map(|found| found.3).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_asked_for_where_a_word_begins_and_a_command_only_at_the_start() {
        let at = |text: &str| asks(text, text.len()).map(|(what, range)| (what, text[range].to_string()));
        let file = |typed: &str| Some((Asks::File, typed.to_string()));
        assert_eq!([at("The total in @car"), at("@"), at("Größe (@src/ca")], [file("@car"), file("@"), file("@src/ca")]);
        assert_eq!(at("@node_modules/@types/no"), file("@node_modules/@types/no"));
        assert_eq!([at("ana@example.com"), at("@car is wrong"), at("no")], [None, None, None]);
        assert_eq!(at("/comp"), Some((Asks::Command, "/comp".into())));
        assert_eq!([at("Then /comp"), at("/etc/hosts"), at("/review now")], [None, None, None]);
        // In quotes a name can have spaces, and some languages have none between their words.
        assert_eq!(at("As in @\"fix the lo"), file("@\"fix the lo"));
        assert_eq!([at("As in @\"fix the login\" now"), at("a\"@\"b c")], [None, None]);
        assert_eq!([at("これは@ca"), at("यह@ca")], [file("@ca"), file("@ca")]);
        // Only what stands before the caret counts.
        assert_eq!(asks("@cart and more", 4), Some((Asks::File, 0..4)));
    }

    #[test]
    fn the_best_file_comes_first() {
        let paths = ["src/checkout/cart_total.rs", "tests/cart.rs", "src/cart.rs", "src/pages/cart/index.html", "docs/old cart.md", "README.md", "src/smart_card.rs", "bad\nname.rs"];
        let files = Files::new(paths.map(String::from).to_vec());
        let find = |query: &str| files.find(query).into_iter().map(|f| f.path.as_str()).collect::<Vec<_>>();
        assert_eq!(find("cart")[..5], ["src/cart.rs", "tests/cart.rs", "src/pages/cart/", "src/checkout/cart_total.rs", "docs/old cart.md"]);
        assert_eq!(find("CARD")[0], "src/smart_card.rs");
        assert_eq!(find("checkout/ca"), ["src/checkout/cart_total.rs"]);
        assert_eq!(find("ctot"), ["src/checkout/cart_total.rs"]);
        assert_eq!(find("")[..2], ["src/", "docs/"]);
        assert!(find("xyz").is_empty() && !find("").iter().any(|path| path.contains("bad")));
        assert_eq!(files.find("pages")[0].parts(), ("pages", "src"));
    }

    #[test]
    fn a_draft_knows_what_it_names_again() {
        let known = ["src/cart", "src/cart.rs", "my notes.md"].map(|path| (mention(path), ())).into();
        let text = "Is @src/cart.rs, @\"my notes.md\" or @src/cart right? Not @src/carts, a@src/x";
        let found: Vec<_> = mentions(text, &known).into_iter().map(|(range, name)| (&text[range], name)).collect();
        assert_eq!(found, ["@src/cart.rs", "@\"my notes.md\"", "@src/cart"].map(|name| (name, name)));
        assert_eq!([title("Fix\n the \"coupon\" "), title(&"a b".repeat(40))], ["Fix the 'coupon'".to_string(), format!("{}…", "a b".repeat(16)[..47].trim_end())]);
    }

    /// Typing must not stutter in a large project. `cargo test --release` shows the real time; this also holds without.
    #[test]
    fn fifty_thousand_files_are_searched_at_once() {
        let files = Files::new((0..50_000).map(|n| format!("packages/part{}/src/components/view_{n}.rs", n % 500)).collect());
        for query in ["", "v", "view_49999", "pcv9", "zzz"] {
            let begun = std::time::Instant::now();
            let found = files.find(query).len();
            println!("{query:?}: {found} in {:?}", begun.elapsed());
            assert!(begun.elapsed().as_millis() < 1000);
        }
    }
}
