//! What sessions say to each other: the commands with which an agent asks, tells or looks for another session, and the
//! message that comes from one.

use crate::app::{ANSWERS, COPY, FILLERS, QUOTES};
use crate::graph::{Kind, Session};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verb {
    Ask,
    Tell,
    Find,
    /// Looks at a session, or at what became of its work for one, for free.
    Read,
}

/// One such command, or the tool of our MCP server that does the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Talk {
    pub verb: Verb,
    /// The session as the command names it: by its id, by a name, or by the number of the work it got. For `Find` the words
    /// that it looks for.
    pub to: String,
    /// The question or the work.
    pub says: String,
}

/// The whole of a short command that runs `agentmind`, as agents write it. None for every other shape, so that nothing else
/// that a command does is hidden. One that was cut ends with "…".
pub fn talk(kind: Kind, command: &str) -> Option<Talk> {
    if !matches!(kind, Kind::Ran | Kind::Used) {
        return None;
    }
    let words = words(command)?;
    let mut words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let ["cd", _, "\0&&", ..] = words[..] {
        words.drain(..3);
    }
    // PowerShell runs a program in quotes this way.
    if words.first() == Some(&"\0&") {
        words.remove(0);
    }
    if words.last() == Some(&"\x002>&1") {
        words.pop();
    }
    if words.iter().any(|word| word.starts_with('\0')) {
        return None;
    }
    let (program, words) = words.split_first()?;
    if !matches!(program.rsplit(['/', '\\']).next(), Some("agentmind" | "agentmind.exe")) {
        return None;
    }
    let talk = |verb, to: &str, says: &str| Some(Talk { verb, to: to.into(), says: says.into() });
    let named = |to: &str| !to.trim().is_empty() && to.chars().count() <= 200;
    // Two words may be two commands, because a step has no line breaks.
    match words {
        ["ask", to, says] if named(to) => talk(Verb::Ask, to, says),
        ["tell", to, says] if named(to) => talk(Verb::Tell, to, says),
        ["sessions"] => talk(Verb::Find, "", ""),
        ["sessions", words] => talk(Verb::Find, words, ""),
        ["read", to] if named(to) => talk(Verb::Read, to, ""),
        ["read", to, messages] if named(to) && messages.parse::<u32>().is_ok() => talk(Verb::Read, to, ""),
        _ => None,
    }
}

/// The words of a command without their quotes. What is no word begins with a zero byte. None when the shell would run or
/// put in something else, or when a quote does not end.
fn words(command: &str) -> Option<Vec<String>> {
    let cut = command.ends_with('…');
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut rest = command.trim();
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\'' => {
                let (text, after) = rest.split_once('\'').or(cut.then_some((rest, "")))?;
                word.get_or_insert_default().push_str(text);
                rest = after;
            }
            '"' if rest.starts_with("$(cat <<") => {
                let (text, after) = document(rest, cut)?;
                word.get_or_insert_default().push_str(text);
                rest = after;
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    let Some(c) = rest.chars().next() else { if cut { break } else { return None } };
                    rest = &rest[c.len_utf8()..];
                    match c {
                        '"' => break,
                        '`' => return None,
                        '$' if rest.starts_with('(') => return None,
                        '\\' if rest.starts_with(['"', '\\', '$', '`']) => {
                            word.push_str(&rest[..1]);
                            rest = &rest[1..];
                        }
                        c => word.push(c),
                    }
                }
            }
            '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '`' => {
                words.extend(word.take());
                let more = rest.len() - rest.trim_start_matches(['&', '|', '<', '>']).len();
                words.push(format!("\0{c}{}", &rest[..more]));
                rest = &rest[more..];
            }
            '2' if word.is_none() && rest.starts_with(">&1") => {
                words.push("\x002>&1".into());
                rest = &rest[3..];
            }
            c if c.is_whitespace() => words.extend(word.take()),
            '$' if rest.starts_with('(') => return None,
            // In a path of Windows it is no sign for the shell.
            '\\' if !rest.starts_with(|c: char| c.is_alphanumeric()) => {
                let next = rest.chars().next()?;
                word.get_or_insert_default().push(next);
                rest = &rest[next.len_utf8()..];
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

/// `$(cat <<'EOF' … EOF )"`, by which agents write a long text: the text and what follows it. Without quotes around its mark
/// the shell would put other things into it.
fn document(rest: &str, cut: bool) -> Option<(&str, &str)> {
    let rest = rest.strip_prefix("$(cat <<")?.trim_start_matches('-').trim_start();
    let quote = rest.chars().next().filter(|c| "'\"".contains(*c))?;
    let (mark, text) = rest[1..].split_once(quote)?;
    let end = text.match_indices(mark).filter(|_| !mark.is_empty()).find_map(|(at, _)| {
        let after = text[at + mark.len()..].trim_start().strip_prefix(')')?.trim_start().strip_prefix('"')?;
        text[..at].ends_with(char::is_whitespace).then_some((text[..at].trim(), after))
    });
    end.or(cut.then_some((text.trim(), "")))
}

/// What such a command printed, for a person: the id of the session that it is about, when it is one, and the words without
/// the signs and sentences that only tell an agent what they are and what to do next.
pub fn printed(text: &str) -> (Option<String>, String) {
    fn quoted(line: &str) -> Option<&str> {
        line.strip_prefix("> ").or(line.strip_prefix('>'))
    }
    let bare = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| quoted(line).unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n")
            .trim_matches('\n')
            .to_string()
    };
    let Some(text) = text.trim_start().strip_prefix(QUOTES) else { return (None, text.into()) };
    let lines: Vec<&str> = text.trim_start().lines().collect();
    let Some((first, rest)) = lines.split_first() else { return (None, String::new()) };
    if *first == ANSWERS {
        return (None, bare(rest));
    }
    // An answer, or what became of new work. The line above already has the title.
    if let Some(about) =
        first.strip_prefix(COPY).or(first.strip_prefix("Told ")).filter(|about| about.starts_with("session:"))
    {
        let id = about.split_whitespace().next().unwrap_or_default().trim_end_matches(':');
        let titled = rest.first().is_some_and(|line| line.starts_with("> title: "));
        return (Some(id.into()), bare(&rest[usize::from(titled)..]));
    }
    // Facts about sessions, each below its id, and then what the agent can do next. Of work, the id is the first fact.
    let work = |ix: usize| ix > 0 && lines[ix - 1].starts_with("## tell:");
    let id = |ix: usize| {
        lines[ix]
            .strip_prefix("## ")
            .or(lines[ix].strip_prefix("> session: ").filter(|_| work(ix)))
            .filter(|id| id.starts_with("session:"))
    };
    let ids: Vec<&str> = (0..lines.len()).filter_map(id).collect();
    let end = lines.iter().rposition(|line| quoted(line).is_some()).map_or(lines.len(), |last| last + 1);
    let shown: Vec<&str> = (0..end)
        .filter(|ix| !work(*ix) || id(*ix).is_none())
        .map(|ix| if id(ix).is_some() || lines[ix].starts_with("## tell:") { "" } else { lines[ix] })
        .collect();
    (if let [id] = ids[..] { Some(id.into()) } else { None }, bare(&shown))
}

/// The title and the id of the agent session that wrote a message, from the name above it. None when a person did. An agent
/// that does not say which session it is has no id.
pub fn teller(name: &str) -> Option<(&str, Option<&str>)> {
    // The number of the work is only for that agent.
    let name =
        name.rsplit_once(", tell:").filter(|(_, number)| number.parse::<u64>().is_ok()).map_or(name, |(name, _)| name);
    if let Some((title, rest)) = name.rsplit_once(" (session:") {
        return Some((title, rest.split_once(')').map(|(id, _)| id)));
    }
    name.starts_with("an agent session in ").then_some((name, None))
}

/// Whether a session has this id on its own computer. Here, one of a teammate has the number of its computer before it.
fn is(session: &str, id: &str) -> bool {
    fn own(id: &str) -> &str {
        let id = id.strip_prefix("session:").unwrap_or(id);
        id.strip_prefix('@').and_then(|id| id.split_once('/')).map_or(id, |(_, id)| id)
    }
    !own(id).is_empty() && own(session) == own(id)
}

/// The session or the chat with this id, as another device names it too.
pub fn find(sessions: &[Arc<Session>], id: &str) -> Option<Arc<Session>> {
    sessions.iter().find(|session| std::iter::once(&session.id).chain(&session.earlier).any(|one| is(one, id))).cloned()
}

/// A session by a name that an agent used, as the command knows it too: by all of its title, or by the beginning of a part of
/// it, when only one fits. Runs while the window draws, so it makes nothing new for each title.
/// shortcut: earlier names of a session are not known here, so such a line leads there only once it is open.
fn named(sessions: &[Arc<Session>], name: &str) -> Option<Arc<Session>> {
    fn words(text: &str) -> impl Iterator<Item = &str> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty() && !FILLERS.iter().any(|filler| word.eq_ignore_ascii_case(filler)))
    }
    fn letters(title: &str, from: usize) -> impl Iterator<Item = char> {
        words(title).skip(from).flat_map(str::chars).flat_map(char::to_lowercase)
    }
    let name: Vec<char> = letters(name, 0).collect();
    if name.is_empty() {
        return None;
    }
    let whole = |session: &&Arc<Session>| letters(&session.title, 0).eq(name.iter().copied());
    let part = |session: &&Arc<Session>| {
        (0..words(&session.title).count())
            .any(|from| letters(&session.title, from).take(name.len()).eq(name.iter().copied()))
    };
    let one = |mut fit: Vec<&Arc<Session>>| if fit.len() == 1 { fit.pop().cloned() } else { None };
    let same: Vec<_> = sessions.iter().filter(whole).take(2).collect();
    if same.is_empty() { one(sessions.iter().filter(part).take(2).collect()) } else { one(same) }
}

/// What an agent called a session. None for an id or a number, which say nothing to a person.
pub fn called(to: &str) -> Option<&str> {
    let id = to.starts_with("session:")
        || to.starts_with("tell:")
        || to.len() >= 20 && !to.contains(' ') && to.contains(|c: char| c.is_ascii_digit());
    (!id).then_some(to)
}

/// The session that a command is about, and what a person reads for it: the name that was used, or else its title. `exact` is
/// the id that the command printed.
pub fn other(sessions: &[Arc<Session>], to: &str, exact: Option<&str>) -> (Option<Arc<Session>>, String) {
    let by_id = find(sessions, to);
    let name = called(to).filter(|_| by_id.is_none());
    let session = exact.and_then(|id| find(sessions, id)).or(by_id).or_else(|| named(sessions, name?));
    let title = name.or(session.as_ref().map(|session| session.title.as_str())).unwrap_or("another session").into();
    (session, title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::State;

    #[test]
    fn a_command_to_another_session_is_known_however_it_is_written() {
        let says = |command: &str| talk(Kind::Ran, command).map(|talk| (talk.verb, talk.to, talk.says));
        let ask = |says: &str| Some((Verb::Ask, "session:1b-2c".to_string(), says.to_string()));
        for command in [
            r#"agentmind ask session:1b-2c "Why cents?""#,
            "agentmind ask session:1b-2c 'Why cents?'",
            r"agentmind ask session:1b-2c Why\ cents?",
            r#"/Applications/AgentMind.app/Contents/MacOS/agentmind ask "session:1b-2c" "Why cents?" 2>&1"#,
            r#"'/Users/me/My Apps/agentmind' ask session:1b-2c "Why cents?""#,
            r#"& 'C:/Program Files/AgentMind/agentmind.exe' ask session:1b-2c "Why cents?""#,
            r#"C:\Tools\agentmind.exe ask session:1b-2c "Why cents?""#,
            r#"cd "/w/my shop" && agentmind ask session:1b-2c "Why cents?""#,
            "agentmind ask session:1b-2c \"$(cat <<'EOF'\nWhy cents?\nEOF\n)\"",
            "agentmind ask session:1b-2c \"$(cat <<'EOF' Why cents? EOF )\"",
        ] {
            assert_eq!(says(command), ask("Why cents?"), "{command}");
        }
        assert_eq!(
            says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't"#),
            None,
            "a quote that does not end"
        );
        assert_eq!(
            says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't guess…"#),
            ask(r#"Is it "5 & 6" or $5; don't guess…"#),
            "it was cut"
        );
        assert_eq!(says("agentmind tell 1b 'Do it'"), Some((Verb::Tell, "1b".into(), "Do it".into())));
        assert_eq!(says("agentmind sessions 'sign in'"), Some((Verb::Find, "sign in".into(), String::new())));
        assert_eq!(says("agentmind sessions"), Some((Verb::Find, String::new(), String::new())));
        for command in
            ["agentmind read 'sign in'", "agentmind read 'sign in' 10", r#"cd /w/shop && agentmind read "sign in""#]
        {
            assert_eq!(says(command), Some((Verb::Read, "sign in".into(), String::new())), "{command}");
        }
        assert_eq!(
            says("agentmind ask 'Cart; totals' 'x'"),
            Some((Verb::Ask, "Cart; totals".into(), "x".into())),
            "a name"
        );
        for other in [
            "agentmind read a\nls",
            "agentmind read a; ls",
            "agentmind read",
            "agentmind ask a 'x' && rm -rf y",
            "agentmind ask a 'x'\nrm -rf y",
            "agentmind ask a 'x' rm -rf y",
            "agentmind ask a 'x' > notes.md",
            r#"agentmind ask a "$(cat secret)""#,
            "agentmind ask a \"`cat secret`\"",
            "agentmind ask a $(cat secret)",
            "agentmind ask a \"$(cat <<EOF\n$(cat secret)\nEOF\n)\"",
            "agentmind ask a",
            "agentmind search x",
            "echo agentmind ask a 'x'",
            "",
        ] {
            assert_eq!(says(other), None, "{other}");
        }
        assert_eq!(talk(Kind::Searched, "agentmind sessions"), None);
    }

    #[test]
    fn what_a_command_printed_stands_without_the_signs_for_the_agent() {
        let shown = |text: &str| printed(&format!("{QUOTES}\n\n{text}"));
        let about = |id: &str, text: &str| (Some(id.to_string()), text.to_string());
        assert_eq!(
            shown(&format!("{ANSWERS}\n> In cents.\n>\n> > Always.\n")),
            (None, "In cents.\n\n> Always.".into())
        );
        assert_eq!(
            shown(&format!(
                "{COPY}session:@2/a answers. It knows what that session wrote down until just now:\n> title: Cart\n>\n> In cents.\n"
            )),
            about("session:@2/a", "In cents.")
        );
        assert_eq!(
            shown("Told session:a:\n> title: Cart\nThis is tell:4. Waiting."),
            about("session:a", "This is tell:4. Waiting.")
        );
        assert_eq!(
            shown("## session:a\n> title: Cart\n> state: Ready\n\nThis was free."),
            about("session:a", "title: Cart\nstate: Ready")
        );
        assert_eq!(
            shown("## tell:4\n> session: session:a\n> title: Cart\n> state: Answered\nIt is over."),
            about("session:a", "title: Cart\nstate: Answered")
        );
        assert_eq!(
            shown("Several fit.\n\n## session:a\n> title: A\n\n## session:b\n> title: B\n\nFor all"),
            (None, "Several fit.\n\n\ntitle: A\n\n\ntitle: B".into())
        );
        assert_eq!(shown("Nothing found."), (None, "Nothing found.".into()));
        assert_eq!(printed("This waits."), (None, "This waits.".into()));
    }

    #[test]
    fn a_line_shows_the_name_that_was_used_and_leads_to_the_only_session_with_it() {
        let session = |id: &str, title: &str| {
            Arc::new(Session { title: title.into(), ..crate::kept::tests::session(id, 0, State::Finished) })
        };
        let all = [
            session("session:a", "Fix the sign-in page"),
            session("session:b", "Cart"),
            session("session:c", "Cart totals"),
            session("session:d", "Export"),
            session("session:e", "Export"),
        ];
        let leads = |to: &str, exact| {
            let (session, title) = other(&all, to, exact);
            (session.map(|session| session.id.clone()), title)
        };
        let to = |id: &str, title: &str| (Some(id.to_string()), title.to_string());
        assert_eq!(leads("session:a", None), to("session:a", "Fix the sign-in page"));
        assert_eq!(leads("a", None), to("session:a", "Fix the sign-in page"));
        assert_eq!(leads("the Sign in session", None), to("session:a", "the Sign in session"));
        assert_eq!(leads("fix the sign-in", None), to("session:a", "fix the sign-in"));
        assert_eq!(leads("cart", None), to("session:b", "cart"));
        assert_eq!(
            [leads("export", None), leads("ign", None), leads("the session", None)],
            ["export", "ign", "the session"].map(|name| (None, name.into()))
        );
        assert_eq!(leads("its old name", Some("session:d")), to("session:d", "its old name"));
        assert_eq!(leads("tell:4", Some("session:b")), to("session:b", "Cart"));
        assert_eq!(
            [leads("tell:4", None), leads("session:x", None)],
            [(None, "another session".into()), (None, "another session".into())]
        );
    }

    #[test]
    fn a_message_of_an_agent_is_told_from_one_of_a_person() {
        assert_eq!(teller("Fix (the) cart (session:a-1) on Ana's Mac"), Some(("Fix (the) cart", Some("a-1"))));
        assert_eq!(
            teller("an agent session in shop on Ana's Mac"),
            Some(("an agent session in shop on Ana's Mac", None))
        );
        assert_eq!(teller("Cart (session:a-1) in the project shop on Ana's Mac, tell:3"), Some(("Cart", Some("a-1"))));
        assert_eq!(
            teller("an agent session in shop on Ana's Mac, tell:3"),
            Some(("an agent session in shop on Ana's Mac", None))
        );
        assert_eq!(teller("Ana's Mac"), None);
        assert!(is("session:a-1", "a-1") && is("session:@2/a-1", "session:a-1") && is("session:a-1", "session:@7/a-1"));
        assert!(!is("session:@2/a-1", "session:1") && !is("session:a", ""));
    }
}
