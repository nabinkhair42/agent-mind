//! What sessions say to each other: the commands with which an agent asks, tells or looks for another session, and the
//! message that comes from one.

use crate::app::{ANSWERS, QUOTES};
use crate::graph::{Kind, Session};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verb {
    Ask,
    Tell,
    Find,
}

/// One such command, or the tool of our MCP server that does the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Talk {
    pub verb: Verb,
    /// The session as the command names it. Empty for `Find`.
    pub to: String,
    /// The question, the work, or the words that it looks for.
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
    let id = |to: &str| to.len() <= 200 && to.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:@/".contains(c));
    // Two words may be two commands, because a step has no line breaks.
    match words {
        ["ask", to, says] if id(to) => talk(Verb::Ask, to, says),
        ["tell", to, says] if id(to) => talk(Verb::Tell, to, says),
        ["sessions"] => talk(Verb::Find, "", ""),
        ["sessions", says] => talk(Verb::Find, "", says),
        _ => None,
    }
}

/// The words of a command without their quotes. What is no word begins with a zero byte. None when the shell would run or
/// put in something else, or when a quote does not end.
fn words(command: &str) -> Option<Vec<String>> {
    let cut = command.ends_with('…');
    let (mut words, mut word, mut rest) = (Vec::new(), None::<String>, command.trim());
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
                    let Some(c) = rest.chars().next() else {
                        if cut { break } else { return None }
                    };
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

/// What such a command printed, for a person: without the sentence and the signs that tell an agent that it is a quote.
pub fn printed(text: &str) -> String {
    let Some(text) = text.trim_start().strip_prefix(QUOTES) else { return text.into() };
    let text = text.trim_start();
    let text = text.strip_prefix(ANSWERS).unwrap_or(text).trim_start_matches('\n');
    text.lines().map(|line| line.strip_prefix("> ").or(line.strip_prefix('>')).unwrap_or(line)).collect::<Vec<_>>().join("\n")
}

/// The title and the id of the agent session that wrote a message, from the name above it. None when a person did. An agent
/// that does not say which session it is has no id.
pub fn teller(name: &str) -> Option<(&str, Option<&str>)> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't"#), None, "a quote that does not end");
        assert_eq!(says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't guess…"#), ask(r#"Is it "5 & 6" or $5; don't guess…"#), "it was cut");
        assert_eq!(says("agentmind tell 1b 'Do it'"), Some((Verb::Tell, "1b".into(), "Do it".into())));
        assert_eq!(says("agentmind sessions 'sign in'"), Some((Verb::Find, String::new(), "sign in".into())));
        assert_eq!(says("agentmind sessions"), Some((Verb::Find, String::new(), String::new())));
        for other in [
            "agentmind ask a 'x' && rm -rf y",
            "agentmind ask a 'x'\nrm -rf y",
            "agentmind ask a 'x' rm -rf y",
            "agentmind ask a 'x' > notes.md",
            r#"agentmind ask a "$(cat secret)""#,
            "agentmind ask a \"`cat secret`\"",
            "agentmind ask a $(cat secret)",
            "agentmind ask a \"$(cat <<EOF\n$(cat secret)\nEOF\n)\"",
            "agentmind ask 'a; b' 'x'",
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
    fn an_answer_stands_without_the_signs_for_the_agent() {
        assert_eq!(printed(&format!("{QUOTES}\n\n{ANSWERS}\n> In cents.\n>\n> > Always.\n")), "In cents.\n\n> Always.");
        assert_eq!(printed("This waits."), "This waits.");
    }

    #[test]
    fn a_message_of_an_agent_is_told_from_one_of_a_person() {
        assert_eq!(teller("Fix (the) cart (session:a-1) on Ana's Mac"), Some(("Fix (the) cart", Some("a-1"))));
        assert_eq!(teller("an agent session in shop on Ana's Mac"), Some(("an agent session in shop on Ana's Mac", None)));
        assert_eq!(teller("Ana's Mac"), None);
        assert!(is("session:a-1", "a-1") && is("session:@2/a-1", "session:a-1") && is("session:a-1", "session:@7/a-1"));
        assert!(!is("session:@2/a-1", "session:1") && !is("session:a", ""));
    }
}
