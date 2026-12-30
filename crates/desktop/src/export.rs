//! A conversation as a Markdown file. All of it goes through the secret filter once more, because a file goes anywhere.

use crate::app::{App, Reply, hide, outside, own_words, sender, writer};
use crate::graph::{Kind, Message, Place, Session, Step};
use crate::pictures::split;
use crate::talk::{called, talk};
use crate::words::{self, Many};
use crate::{BODY, mention};

/// Reads transcripts and can ask another device, so not on the window's thread. `session` has the title of the file.
pub fn read(backend: &App, session: &Session) -> Reply<String> {
    let mut pages = Vec::new();
    let mut place = Place::Latest;
    loop {
        let page = backend.messages(&session.id, place)?;
        let (Some(first), older) = (page.messages.first().map(|first| first.key), page.older) else { break };
        // Only the device of the session knows which of its messages have steps.
        let page = backend.late_work(&session.id, page.clone()).ok().flatten().unwrap_or(page);
        pages.push(page.messages);
        place = Place::Before(first);
        if !older {
            break;
        }
    }
    let mut asks = true;
    let with_steps = |message: Message| {
        let read = (asks && message.worked).then(|| backend.steps(message.key)).and_then(Result::ok);
        // One that went away would be waited for again with every message.
        asks &= session.computer.is_none() || read.as_ref().is_none_or(|read| read.note.is_none());
        let steps = read.map(|read| read.steps).filter(|steps| !steps.is_empty());
        (steps.unwrap_or_else(|| known(&message)), message)
    };
    let all: Vec<_> = pages.into_iter().rev().flatten().map(with_steps).collect();
    Ok(outside(&markdown(session, &all), std::env::home_dir().as_deref()))
}

/// What the graph has, when the transcript cannot be read.
fn known(message: &Message) -> Vec<Step> {
    let thought =
        message.thought.iter().map(|thought| Step { ms: thought.ms, ..Step::new(Kind::Thought, &thought.title) });
    let files = message.files.iter().map(|file| Step::new(Kind::Changed, file));
    let commits = message
        .commits
        .iter()
        .map(|commit| Step { more: commit.hash.clone(), ..Step::new(Kind::Committed, &commit.message) });
    thought.chain(files).chain(commits).collect()
}

fn markdown(session: &Session, all: &[(Vec<Step>, Message)]) -> String {
    let about = [words::agent(session.agent), Some(words::project(session.own_project())), words::computer(session)];
    let about = about.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut out = format!("# {}\n\n{}\n", one_line(&session.title), hide(&about));
    for (steps, message) in all {
        out += &part(steps, message);
    }
    out
}

/// What was done stands above the words, as in the conversation.
fn part(steps: &[Step], message: &Message) -> String {
    let you = message.who == "user";
    let (by, words) = if you { writer(&message.body) } else { (None, message.body.as_str()) };
    let (pictures, words) = if you { split(words) } else { (0, words) };
    let own = if message.goes_on { own_words(words) } else { words };
    // Not the quotes that AgentMind put below it.
    let own = if you { mention::sentence(own) } else { own };
    let who = match by {
        Some(name) => sender(name),
        None if you => "You".into(),
        None => words::speaker(message.agent).into(),
    };
    let mut out = format!("\n## {}\n", [one_line(&who), message.at.clone()].join(" · ").trim_end_matches(" · "));
    let looks = |step: &Step| matches!(step.kind, Kind::Read | Kind::Searched) && !step.failed;
    let lines = steps.chunk_by(|a, b| looks(a) && looks(b)).map(|run| match run {
        [one] => step(one),
        run => {
            let files = run.iter().filter(|step| step.kind == Kind::Read).count();
            let Many { verb, what, rest } = words::looked(files, run.len() - files, false);
            [verb, &what, &rest].join(" ").trim_end().into()
        }
    });
    let lines: String = lines.map(|line| format!("- {}\n", hide(&line))).collect();
    if !lines.is_empty() {
        out += &format!("\n{lines}");
    }
    for n in 1..=pictures {
        out += &if pictures == 1 { "\n*Picture*\n".into() } else { format!("\n*Picture {n} of {pictures}*\n") };
    }
    if !own.trim().is_empty() {
        out += &format!("\n{}\n", hide(own).trim_end());
    }
    if message.body.chars().count() > BODY {
        out += &format!("\n*The rest is not here: AgentMind keeps the first {} characters.*\n", words::number(BODY));
    }
    out
}

fn one_line(text: &str) -> String {
    hide(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn step(step: &Step) -> String {
    let done = if let Some(talk) = talk(step.kind, &step.text) {
        [words::said(&talk, false), called(&talk.to).unwrap_or("another session")].join(" ")
    } else if step.kind == Kind::Thought {
        [words::thinking(false, step.ms), step.text.clone()].join(" · ")
    } else if let Some(bare) = words::bare(step.kind, &step.text, false) {
        bare.into()
    } else {
        let more = if step.kind == Kind::Committed { &*step.more } else { "" };
        [words::step(step.kind, false), &code(&step.text), more].join(" ")
    };
    let done = done.trim().trim_end_matches(" ·");
    if step.failed { format!("{done}, failed") } else { done.into() }
}

/// Signs in it, such as `*`, mean nothing to Markdown there.
fn code(text: &str) -> String {
    match text.trim() {
        "" => String::new(),
        text if text.contains('`') => format!("``` {} ```", text.replace("```", "'''")),
        text => format!("`{text}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::QUOTED;
    use crate::graph::{Agent, Commit};
    use std::path::Path;

    #[test]
    fn a_conversation_is_a_file_without_keys_values_and_the_home_folder() {
        let session = Session {
            title: "Fix the\ncart".into(),
            project: "github.com/acme/shop".into(),
            agent: Some(Agent::Claude),
            computer: Some("Studio".into()),
            ..Session::default()
        };
        let said = |who: &str, body: &str| Message {
            who: who.into(),
            body: body.into(),
            at: "2026-01-31 14:05".into(),
            agent: Some(Agent::Claude),
            ..Message::default()
        };
        let key = ["sk_live_", "0123456789abcdef"].concat();
        let asked = format!(
            "[Picture]\n[Picture]\nUse {key} in @Shop\n\n```\nAPI_URL=https://api.example.com\nlet n = 1;\n```\n\n@Shop\n{QUOTED}\n> session: x"
        );
        let answer = said("assistant", "Done in /Users/ana/shop/cart.rs.\n\n```rust\nlet a = \"*b*\";\n```");
        let steps = vec![
            Step { ms: Some(4000), ..Step::new(Kind::Thought, "How it rounds") },
            Step::new(Kind::Read, "cart.rs"),
            Step::new(Kind::Read, "shop.rs"),
            Step { failed: true, ..Step::new(Kind::Ran, "TOKEN_FILE=/tmp/x cargo test *") },
        ];
        let changed = Message {
            files: vec!["cart.rs".into()],
            commits: vec![Commit { hash: "1a2b3c4".into(), message: "Round once".into(), at: String::new() }],
            ..said("assistant", &"x".repeat(BODY + 1))
        };
        let all = [(Vec::new(), said("user", &asked)), (steps, answer), (known(&changed), changed)];
        let text = outside(&markdown(&session, &all), Some(Path::new("/srv/people/ana")));
        let (first, last) = text.split_once("\nxxx").unwrap();
        assert_eq!(
            first,
            "# Fix the cart\n\nClaude Code · acme/shop · Studio\n\n\
             ## You · 2026-01-31 14:05\n\n*Picture 1 of 2*\n\n*Picture 2 of 2*\n\n\
             Use [secret removed: Stripe key] in @Shop\n\n```\nAPI_URL=[secret removed: value]\nlet n = 1;\n```\n\n\
             ## Claude · 2026-01-31 14:05\n\n\
             - Thought for 4 s · How it rounds\n- Read 2 files\n\
             - Ran `TOKEN_FILE=[secret removed: value] cargo test *`, failed\n\n\
             Done in ~/shop/cart.rs.\n\n```rust\nlet a = \"*b*\";\n```\n\n\
             ## Claude · 2026-01-31 14:05\n\n- Changed `cart.rs`\n- Committed `Round once` 1a2b3c4\n"
        );
        assert!(last.ends_with("AgentMind keeps the first 8,000 characters.*\n"));
    }
}
