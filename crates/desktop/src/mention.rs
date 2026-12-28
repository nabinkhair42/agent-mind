//! What `@`, `#` and `/` in a text ask for, and which files of a project and which sessions fit.

use crate::app::{Command, QUOTED};
use crate::graph::Session;
use crate::{files, words};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

const OPENS: [char; 9] = ['(', '[', '{', '"', '\'', '“', '‘', '„', '«'];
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
/// the list decides. A `/` counts only up to the next space, and not in a path or an address.
pub fn asks(text: &str, caret: usize) -> Option<(Asks, Range<usize>)> {
    let before = text.get(..caret)?;
    let line = before.rfind('\n').map_or(0, |ix| ix + 1);
    // Only the letters of a mail address, because some languages have no spaces between their words.
    let begins = |at: usize| match before[at..].strip_prefix('/') {
        // What stands before the bracket or the quote tells `(/review` from `[the docs](/api` and `"$HOME"/bin`.
        Some(typed) => {
            let word = before[..at].trim_end_matches(OPENS);
            !typed.contains(|c: char| c == '/' || c.is_whitespace())
                && (word.is_empty() || word.ends_with(char::is_whitespace))
        }
        None => !before[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || "/._-+\"#".contains(c)),
    };
    // The nearest one, but the first of its word: a path can have an `@` in it too.
    let (mut at, mut end) = (None, before.len());
    while at.is_none() && end > line {
        let word = before[line..end]
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(line, |(ix, c)| line + ix + c.len_utf8());
        at = before[word..end].match_indices(['@', '#', '/']).map(|(ix, _)| word + ix).find(|at| begins(*at));
        end = before[..word].trim_end_matches(|c: char| c != '\n' && c.is_whitespace()).len();
    }
    let at = at?;
    let typed = &before[at + 1..];
    // The second quote ends a name in quotes.
    if typed.starts_with(char::is_whitespace) || typed.strip_prefix('"').is_some_and(|typed| typed.contains('"')) {
        return None;
    }
    let what = match before.as_bytes()[at] {
        b'@' => Asks::File,
        b'#' => Asks::Session,
        _ => Asks::Command,
    };
    (what != Asks::Session || !ordinary(typed)).then_some((what, at..caret))
}

/// The name of a command with one sign between its parts, because nobody remembers which one it has. As long as before.
pub fn alike(name: &str) -> String {
    name.replace([':', '_'], "-")
}

/// The commands with these words in their name: first where the name begins with them, then where a part of it does.
pub fn commands<'a>(query: &str, all: impl Iterator<Item = &'a Command>) -> Vec<&'a Command> {
    let words = alike(query).to_lowercase();
    let part = format!("-{words}");
    let fits = |command: &Command| {
        let name = alike(&command.name).to_lowercase();
        Some(match () {
            _ if name.starts_with(&words) => 0,
            _ if name.contains(&part) => 1,
            _ => name.contains(&words).then_some(2)?,
        })
    };
    let mut found: Vec<_> = all.filter_map(|command| Some((fits(command)?, command))).collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, command)| command).collect()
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

/// What follows each `@` of a text, as a path or a title could stand there.
pub fn names(text: &str) -> Vec<&str> {
    let name = |(at, _): (usize, _)| {
        let rest = &text[at + 1..];
        match rest.strip_prefix('"') {
            Some(quoted) => quoted.split(['"', '\n']).next(),
            None => rest
                .split(char::is_whitespace)
                .next()
                .map(|name| name.trim_end_matches(['.', ',', ':', ';', '!', '?', ')'])),
        }
    };
    text.match_indices('@').filter_map(name).filter(|name| !name.is_empty()).collect()
}

/// The address of a session in the Markdown of a message.
pub const SESSION: &str = "session:";
/// The same for a skill.
pub const SKILL: &str = "skill:";

/// The skill or command that begins at `at`, with its sign: `/ship`, or `$ship` for Codex.
fn skill<'a>(text: &'a str, at: usize, known: &HashSet<String>) -> Option<&'a str> {
    // Asked first: the word of each sign in pasted data can be as long as all of it.
    if text[..at].trim_end_matches(OPENS).chars().next_back().is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let word = text[at..].split(char::is_whitespace).next()?;
    let whole = word.trim_end_matches(|c: char| ".,;:!?)]}\"'”’»".contains(c));
    let name = whole.strip_prefix(['/', '$'])?;
    known.contains(name).then_some(whole)
}

pub fn skills<'a>(text: &'a str, known: &HashSet<String>) -> Vec<(Range<usize>, &'a str)> {
    let signs = text.match_indices(['/', '$']);
    signs.filter_map(|(at, _)| skill(text, at, known).map(|name| (at..at + name.len(), name))).collect()
}

/// The sessions in the quotes below a sent text: the id of each, and its words in the sentence.
pub fn quoted(text: &str) -> Vec<(&str, &str)> {
    let session = |(at, _)| {
        let start = text[..at].rfind("\n\n").unwrap_or(at);
        let id = text[at + 1..].lines().find_map(|line| line.trim_start_matches(['>', ' ']).strip_prefix(SESSION))?;
        Some((id.trim(), text.get(start + 2..at)?))
    };
    text.match_indices(&format!("\n{QUOTED}")).filter_map(session).collect()
}

/// A sent text without the quotes below it, which tell the agent about the sessions that it names.
pub fn sentence(text: &str) -> &str {
    let end = text.find(&format!("\n{QUOTED}")).map(|at| text[..at].rfind("\n\n").unwrap_or(at));
    &text[..end.unwrap_or(text.len())]
}

/// The same in Markdown, as the window shows it: the files, sessions and skills that it names stand out as in the box.
pub fn told(text: &str, skills: &HashSet<String>) -> String {
    let mut sessions = quoted(text);
    sessions.retain(|(id, _)| !id.contains(|c: char| c.is_whitespace() || "<>".contains(c)));
    let text = sentence(text);
    let (mut out, mut fenced) = (String::with_capacity(text.len()), false);
    for (ix, line) in text.split('\n').enumerate() {
        let fence = line.trim_start().starts_with("```");
        if ix > 0 {
            // A person expects their own line breaks to stay; Markdown would join the lines.
            out += if fenced || fence { "\n" } else { "  \n" };
        }
        fenced ^= fence;
        if fenced || fence { out += line } else { named(line, &sessions, skills, &mut out) }
    }
    out
}

/// One line of it, outside of blocks of code.
fn named(line: &str, sessions: &[(&str, &str)], skills: &HashSet<String>, out: &mut String) {
    let link = |title: &str, scheme: &str, id: &str| {
        let sign = |c: char| ['\\', c].into_iter().skip(!c.is_ascii_punctuation() as usize);
        format!("[{}](<{scheme}{id}>)", title.chars().flat_map(sign).collect::<String>())
    };
    let mut from = 0;
    while let Some(at) = line[from..].find(['@', '/', '$']).map(|ix| from + ix) {
        out.push_str(&line[from..at]);
        let rest = &line[at..];
        if !rest.starts_with('@') {
            let name = skill(line, at, skills).filter(|_| line[..at].matches('`').count().is_multiple_of(2));
            *out += &name.map_or(rest[..1].into(), |name| link(name, SKILL, &name[1..]));
            from = at + name.map_or(1, str::len);
            continue;
        }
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
                    *out += &link(name.trim_start_matches('@').trim_matches('"'), SESSION, id);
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

fn in_order(query: &str, text: &str) -> bool {
    let mut left = text.bytes();
    query.bytes().all(|wanted| left.any(|b| b == wanted))
}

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
mod tests;
