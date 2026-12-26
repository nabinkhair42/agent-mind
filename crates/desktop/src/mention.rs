//! What `@`, `#` and `/` in a text ask for, and which files of a project and which sessions fit.

use crate::app::QUOTED;
use crate::graph::Session;
use crate::{files, words};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// More rows than anybody reads. Typing on is faster than scrolling.
pub const MOST: usize = 100;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Asks {
    /// A file or a folder.
    File,
    Session,
    Command,
}

/// What the text before the caret asks for, and where that stands. An `@` or a `#` counts where a word can begin, so not in
/// a mail address or in `C#`. A name can have spaces, so it goes on to the end of the line as long as something fits, which
/// the list decides. A `/` counts only as the very first letter, because agents read a command only there.
pub fn asks(text: &str, caret: usize) -> Option<(Asks, Range<usize>)> {
    let before = text.get(..caret)?;
    if before.starts_with('/') && !before.contains(char::is_whitespace) {
        return (!before[1..].contains('/')).then_some((Asks::Command, 0..caret));
    }
    let line = before.rfind('\n').map_or(0, |ix| ix + 1);
    // Only the letters of a mail address, because some languages have no spaces between their words.
    let begins = |at: usize| !before[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "/._-+\"#".contains(c));
    // The nearest one, but the first of its word: a path can have an `@` in it too.
    let (mut at, mut end) = (None, before.len());
    while at.is_none() && end > line {
        let word = before[line..end]
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(line, |(ix, c)| line + ix + c.len_utf8());
        at = before[word..end].match_indices(['@', '#']).map(|(ix, _)| word + ix).find(|at| begins(*at));
        end = before[..word].trim_end_matches(|c: char| c != '\n' && c.is_whitespace()).len();
    }
    let at = at?;
    let typed = &before[at + 1..];
    // The second quote ends a name in quotes.
    if typed.starts_with(char::is_whitespace) || typed.strip_prefix('"').is_some_and(|typed| typed.contains('"')) {
        return None;
    }
    let what = if before[at..].starts_with('@') { Asks::File } else { Asks::Session };
    (what == Asks::File || !ordinary(typed)).then_some((what, at..caret))
}

/// Whether a `#` before these letters is no name of a session: a heading, a number such as `#123`, a color or code.
fn ordinary(typed: &str) -> bool {
    let word = typed.trim_start_matches('"').split(char::is_whitespace).next().unwrap_or_default();
    let Some(first) = word.chars().next() else { return false };
    let color = matches!(word.len(), 3 | 4 | 6 | 8) && word.bytes().all(|b| b.is_ascii_hexdigit());
    !first.is_alphanumeric()
        || !word.contains(char::is_alphabetic)
        || (color && (word.contains(|c: char| c.is_ascii_digit()) || !word.to_ascii_lowercase().contains(['a', 'e'])))
}

/// The words of a query, in small letters.
fn wanted(query: &str) -> Vec<String> {
    query.to_lowercase().split_whitespace().map(String::from).collect()
}

/// The sessions with every word of the query in their title, project, computer or agent, each once. The best title comes
/// first, then those where other words fit too. Of equal ones the order stays: the latest first.
pub fn sessions(query: &str, all: &[Arc<Session>]) -> Vec<Arc<Session>> {
    let (words, mut seen) = (wanted(query), HashSet::new());
    let whole = words.join(" ");
    let fits = |session: &Session| {
        let title = session.title.to_lowercase();
        let starts = |word: &String| {
            title.match_indices(word.as_str()).any(|(ix, _)| !title[..ix].ends_with(char::is_alphanumeric))
        };
        Some(match () {
            _ if title.starts_with(&whole) => 0,
            _ if words.iter().all(starts) => 1,
            _ if words.iter().all(|word| title.contains(word)) => 2,
            _ => {
                let about = format!("{title} {} {}", session.project, words::facts(session)).to_lowercase();
                words.iter().all(|word| about.contains(word)).then_some(3)?
            }
        })
    };
    // A session can be in two projects.
    let mut found: Vec<_> = all
        .iter()
        .filter_map(|session| Some((fits(session)?, session)))
        .filter(|(_, session)| seen.insert(&session.id))
        .collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, session)| session.clone()).collect()
}

/// Which letters of a name the query found: each word where it stands, at best where a word begins, or else its letters in
/// their order.
pub fn marks(name: &str, query: &str) -> Vec<Range<usize>> {
    /// Where a letter stands in the name, and what it is in lower case.
    struct Letter {
        from: usize,
        to: usize,
        lower: char,
    }
    let words = wanted(query);
    let letters: Vec<_> = name
        .char_indices()
        .map(|(ix, c)| Letter { from: ix, to: ix + c.len_utf8(), lower: c.to_lowercase().next().unwrap_or(c) })
        .collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    for word in &words {
        let word: Vec<char> = word.chars().collect();
        let at = |ix: &usize| letters[*ix..].iter().map(|letter| &letter.lower).take(word.len()).eq(&word);
        let mut places = (0..letters.len()).filter(at);
        let first = places.next();
        let begins = first.into_iter().chain(places).find(|ix| *ix == 0 || !letters[ix - 1].lower.is_alphanumeric());
        found.extend(begins.or(first).map(|ix| letters[ix].from..letters[ix + word.len() - 1].to));
    }
    if let ([], [word]) = (&found[..], &words[..]) {
        let mut left = letters.iter();
        found = word
            .chars()
            .map_while(|wanted| left.find(|letter| letter.lower == wanted))
            .map(|letter| letter.from..letter.to)
            .collect();
        found.truncate(if found.len() == word.chars().count() { found.len() } else { 0 });
    }
    found.sort_by_key(|range| range.start);
    found.into_iter().fold(Vec::new(), |mut all, next| {
        match all.last_mut() {
            Some(last) if next.start <= last.end => last.end = last.end.max(next.end),
            _ => all.push(next),
        }
        all
    })
}

/// How the path of a file or the title of a session stands in the text that the agent gets. With quotes a space does not
/// end it.
pub fn mention(name: &str) -> String {
    if name.contains(char::is_whitespace) { format!("@\"{name}\"") } else { format!("@{name}") }
}

/// Any file or folder of this computer as an agent that works in `folder` names it. None for a name that would end the
/// quotes around it.
pub fn place(path: &Path, folder: Option<&Path>) -> Option<String> {
    let inside = folder.and_then(|folder| path.strip_prefix(folder).ok()).filter(|rest| !rest.as_os_str().is_empty());
    let mut name = inside.unwrap_or(path).to_str()?.to_string();
    if cfg!(windows) {
        name = name.replace('\\', "/");
    }
    if path.is_dir() && !name.ends_with('/') {
        name.push('/');
    }
    (!name.contains(|c: char| c == '"' || c.is_control())).then_some(name)
}

/// The title of a session for a sentence: one line, and not longer than one reads there.
pub fn title(title: &str) -> String {
    const LONG: usize = 48;
    let title = title
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "'");
    if title.chars().count() <= LONG {
        title
    } else {
        format!("{}…", title.chars().take(LONG - 1).collect::<String>().trim_end())
    }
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

/// The address of a session in the Markdown of a message.
pub const SESSION: &str = "session:";

/// A sent text without the quotes below it, which tell the agent about the sessions that it names.
pub fn sentence(text: &str) -> &str {
    let end = text.find(&format!("\n{QUOTED}")).map(|at| text[..at].rfind("\n\n").unwrap_or(at));
    &text[..end.unwrap_or(text.len())]
}

/// A sent text as the window shows it, in Markdown: the files and sessions that it names stand out as in the box, and the
/// quotes below it, which tell the agent about those sessions, are left out.
pub fn told(text: &str) -> String {
    let mut end = text.len();
    let mut from = 0;
    let mut sessions = Vec::new();
    while let Some(at) = text[from..].find(&format!("\n{QUOTED}")).map(|ix| from + ix) {
        let start = text[..at].rfind("\n\n").unwrap_or(at);
        (end, from) = (end.min(start), at + 1);
        let id = text[from..].lines().find_map(|line| line.trim_start_matches(['>', ' ']).strip_prefix(SESSION));
        sessions.extend(
            id.map(str::trim)
                .zip(text.get(start + 2..at))
                .filter(|(id, _)| !id.contains(|c: char| c.is_whitespace() || "<>".contains(c))),
        );
    }
    let (mut out, mut fenced) = (String::with_capacity(end), false);
    for (ix, line) in text[..end].split('\n').enumerate() {
        let fence = line.trim_start().starts_with("```");
        if ix > 0 {
            // A person expects their own line breaks to stay; Markdown would join the lines.
            out += if fenced || fence { "\n" } else { "  \n" };
        }
        fenced ^= fence;
        if fenced || fence { out += line } else { named(line, &sessions, &mut out) }
    }
    out
}

/// One line of it, outside of blocks of code.
fn named(line: &str, sessions: &[(&str, &str)], out: &mut String) {
    let mut from = 0;
    while let Some(at) = line[from..].find('@').map(|ix| from + ix) {
        out.push_str(&line[from..at]);
        let rest = &line[at..];
        let begins = !line[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "/._-+\"`".contains(c))
            && line[..at].matches('`').count().is_multiple_of(2);
        let session = sessions.iter().filter(|(_, name)| rest.starts_with(name)).max_by_key(|(_, name)| name.len());
        let path = match rest[1..].strip_prefix('"').and_then(|rest| rest.split_once('"')) {
            Some((path, _)) => Some((path, path.len() + 3)),
            None => rest[1..]
                .split(char::is_whitespace)
                .next()
                .map(|path| path.trim_end_matches(|c: char| ".,;:!?)".contains(c)))
                .map(|path| (path, path.len() + 1)),
        };
        let file = path.filter(|(path, _)| files::linked(path).is_some() && !path.contains(['<', '>', '`']));
        from = at
            + match (session, file) {
                (Some((id, name)), _) if begins => {
                    let title: String = name
                        .trim_start_matches('@')
                        .trim_matches('"')
                        .chars()
                        .flat_map(|c| ['\\', c].into_iter().skip(!c.is_ascii_punctuation() as usize))
                        .collect();
                    *out += &format!("[{title}](<{SESSION}{id}>)");
                    name.len()
                }
                (None, Some((path, len))) if begins => {
                    *out += &if path.contains(' ') { format!("[](<{path}>)") } else { format!("`{path}`") };
                    len
                }
                _ => {
                    out.push('@');
                    1
                }
            };
    }
    out.push_str(&line[from..]);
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
        let folders: BTreeSet<&str> =
            paths.iter().flat_map(|path| path.match_indices('/').map(|(ix, _)| &path[..=ix])).collect();
        let folders: Vec<_> = folders.into_iter().map(|folder| File::new(folder.into())).collect();
        Self(paths.into_iter().map(File::new).chain(folders).collect())
    }

    /// The best ones for what was typed. Of two that fit equally well, the one with the shorter path.
    pub fn find(&self, query: &str) -> Vec<&File> {
        let query = query.trim_start_matches(['"', '/']).trim_start_matches("./").trim_end_matches('/').to_lowercase();
        let mut found: Vec<_> = self.0.iter().filter_map(|file| Some((file.fits(&query)?, file))).collect();
        let order = |(fits, a): &(u8, &File), (other, b): &(u8, &File)| {
            (fits, a.path.len(), &a.path).cmp(&(other, b.path.len(), &b.path))
        };
        if found.len() > MOST {
            found.select_nth_unstable_by(MOST, order);
            found.truncate(MOST);
        }
        found.sort_unstable_by(order);
        found.into_iter().map(|(_, file)| file).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Agent;

    #[test]
    fn a_file_or_a_session_is_asked_for_where_a_word_begins_and_a_command_only_at_the_start() {
        let at = |text: &str| asks(text, text.len()).map(|(what, range)| (what, text[range].to_string()));
        let file = |typed: &str| Some((Asks::File, typed.to_string()));
        assert_eq!(
            [at("The total in @car"), at("@"), at("Größe (@src/ca")],
            [file("@car"), file("@"), file("@src/ca")]
        );
        assert_eq!(at("@node_modules/@types/no"), file("@node_modules/@types/no"));
        assert_eq!([at("ana@example.com"), at("@car\nis wrong"), at("no"), at("@ car")], [None, None, None, None]);
        assert_eq!(at("/comp"), Some((Asks::Command, "/comp".into())));
        assert_eq!([at("Then /comp"), at("/etc/hosts"), at("/review now")], [None, None, None]);
        // A name can have spaces, with and without quotes, and some languages have none between their words.
        assert_eq!(at("See @src/a and @my no"), file("@my no"));
        assert_eq!(at("As in @\"fix the lo"), file("@\"fix the lo"));
        assert_eq!([at("As in @\"fix the login\" now"), at("a\"@\"b c")], [None, None]);
        assert_eq!([at("これは@ca"), at("यह@ca")], [file("@ca"), file("@ca")]);
        // Only what stands before the caret counts.
        assert_eq!(asks("@cart and more", 4), Some((Asks::File, 0..4)));
    }

    #[test]
    fn a_file_from_anywhere_is_named_as_the_agent_finds_it() {
        let home = std::env::temp_dir();
        let shop = home.join("made up shop");
        let name = |path: &Path| place(path, Some(&shop)).map(|name| mention(&name));
        assert_eq!(
            [name(&shop.join("docs").join("a.pdf")), name(&shop.join("my plan.pdf"))],
            [Some("@docs/a.pdf".into()), Some("@\"my plan.pdf\"".into())]
        );
        assert_eq!(
            place(&home, Some(&shop)).unwrap().trim_end_matches('/'),
            home.to_str().unwrap().replace('\\', "/").trim_end_matches('/')
        );
        assert!(place(&home, None).unwrap().ends_with('/'));
        assert_eq!([name(&shop.join("a\"b")), name(&shop.join("a\nb"))], [None, None]);
    }

    #[test]
    fn a_sent_text_shows_its_files_and_sessions_without_the_quotes() {
        assert_eq!(
            told("See @src/cart.rs, and\nwrite to ana@shop.rs @me"),
            "See `src/cart.rs`, and  \nwrite to ana@shop.rs @me"
        );
        assert_eq!(told("In @\"my notes/a b.md\" now"), "In [](<my notes/a b.md>) now");
        assert_eq!(told("```\n@src/a.rs\n\nx\n```\n`@b.rs`"), "```\n@src/a.rs\n\nx\n```  \n`@b.rs`");
        let quote = |id: &str| format!("{QUOTED} More:\n> session: session:{id}\n> title: a\n\nb");
        let sent = format!("As in @\"Fix *it*\" and @Cart\n\n@\"Fix *it*\"\n{}\n\n@Cart\n{}", quote("x"), quote("y"));
        let shown = "As in [Fix \\*it\\*](<session:session:x>) and [Cart](<session:session:y>)";
        assert_eq!(told(&sent), shown);
        let ask = |id: &str| {
            format!(
                "{}\nOnly if you need more than that, ask the session: `'/My Apps/agentmind' ask session:{id} \"<your question>\"`. Only when the person asks you to hand work over to it: `'/My Apps/agentmind' tell session:{id} \"<the work>\"`.",
                quote(id)
            )
        };
        assert_eq!(
            told(&format!("As in @\"Fix *it*\" and @Cart\n\n@\"Fix *it*\"\n{}\n\n@Cart\n{}", ask("x"), ask("y"))),
            shown
        );
        // The longer one, with which another agent goes on. It can hold such a quote itself.
        let all = format!(
            "Continue the work of @Cart now\n\n@Cart\n{QUOTED} More:\n> session: session:x\n> folder: /shop\nThe last messages there:\n> user: See @Old\n> \n> @Old\n> {QUOTED}\n> > session: session:y\nFor more"
        );
        assert_eq!(told(&all), "Continue the work of [Cart](<session:session:x>) now");
    }

    #[test]
    fn a_number_sign_asks_for_a_session_but_not_in_ordinary_writing() {
        fn at(text: &str) -> Option<(Asks, &str)> {
            asks(text, text.len()).map(|(what, range)| (what, &text[range]))
        }
        for asking in ["#", "#cart", "#fix the lo", "#\"fix the lo", "#add", "#これ", "#v2 of"] {
            assert_eq!(at(&format!("As in {asking}")), Some((Asks::Session, asking)));
            assert_eq!(at(asking), Some((Asks::Session, asking)));
        }
        for plain in [
            "# Title",
            "## Title",
            "##",
            "#123",
            "#123 is open",
            "C#",
            "F# code",
            "#fff",
            "#1a2b3c",
            "#ccc",
            "a/#top",
            "x.html#top",
            "#[derive",
            "#!/bin/sh",
            "#-",
            "#fix\nthe",
            "#\"a b\" c",
        ] {
            assert_eq!(at(plain), None, "{plain}");
        }
        // The nearest one counts.
        assert_eq!(
            [at("#cart and @src"), at("@src and #cart")],
            [Some((Asks::File, "@src")), Some((Asks::Session, "#cart"))]
        );
    }

    #[test]
    fn the_session_with_the_best_title_comes_first() {
        let session = |id: &str, title: &str, project: &str, agent, computer: Option<&str>| {
            let new = crate::kept::tests::session(id, 0, crate::graph::State::Finished);
            Arc::new(Session {
                title: title.into(),
                project: project.into(),
                agent,
                computer: computer.map(String::from),
                ..new
            })
        };
        let all = [
            session("a", "Smart cards", "acme/shop", Some(Agent::Codex), None),
            session("b", "Fix the login", "acme/cart", Some(Agent::Claude), Some("Studio")),
            session("c", "Empty cart", "acme/shop", None, None),
            session("d", "Cart total", "acme/shop", None, None),
            session("a", "Smart cards", "acme/other", Some(Agent::Codex), None),
        ];
        let find = |query: &str| sessions(query, &all).iter().map(|s| s.id.clone()).collect::<Vec<_>>().join("");
        assert_eq!([find("car"), find("cart"), find("ART")], ["dacb", "dcb", "acdb"]);
        assert_eq!([find(""), find("studio login"), find("codex"), find("shop card")], ["abcd", "b", "a", "a"]);
        assert_eq!(find("cart xyz"), "");
        assert_eq!(marks("Smart Cart total", "cart to"), [6..10, 11..13]);
        assert_eq!(marks("cart_total.rs", "ctot"), [0..1, 3..4, 6..8]);
        assert_eq!(marks("Größe", "GRÖ").first(), Some(&(0..4)));
        assert!(marks("abc", "abx").is_empty() && marks("abc", "").is_empty());
    }

    #[test]
    fn the_best_file_comes_first() {
        let paths = [
            "src/checkout/cart_total.rs",
            "tests/cart.rs",
            "src/cart.rs",
            "src/pages/cart/index.html",
            "docs/old cart.md",
            "README.md",
            "src/smart_card.rs",
            "bad\nname.rs",
        ];
        let files = Files::new(paths.map(String::from).to_vec());
        let find = |query: &str| files.find(query).into_iter().map(|f| f.path.as_str()).collect::<Vec<_>>();
        assert_eq!(
            find("cart")[..5],
            ["src/cart.rs", "tests/cart.rs", "src/pages/cart/", "src/checkout/cart_total.rs", "docs/old cart.md"]
        );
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
        assert_eq!(
            [title("Fix\n the \"coupon\" "), title(&"a b".repeat(40))],
            ["Fix the 'coupon'".to_string(), format!("{}…", "a b".repeat(16)[..47].trim_end())]
        );
    }

    /// Typing must not stutter in a large project. `cargo test --release` shows the real time; this also holds without.
    #[test]
    fn fifty_thousand_files_are_searched_at_once() {
        let files =
            Files::new((0..50_000).map(|n| format!("packages/part{}/src/components/view_{n}.rs", n % 500)).collect());
        for query in ["", "v", "view_49999", "pcv9", "zzz"] {
            // The best of three, because other tests can keep the computer busy.
            let tries = (0..3).map(|_| {
                let begun = std::time::Instant::now();
                files.find(query);
                begun.elapsed()
            });
            let quickest = tries.min().unwrap();
            println!("{query:?}: {quickest:?}");
            assert!(quickest.as_millis() < 1000);
        }
    }
}
