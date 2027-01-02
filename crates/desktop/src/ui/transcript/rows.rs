use super::drawn::message;
use super::{NOW, Transcript};
use crate::theme;
use crate::ui::files::Whose;
use crate::ui::live::Following;
use crate::ui::{Backend, secret};
use agentmind_desktop::app::{Mark, Output, QUOTES, Steps, clip, hide, own_words, sender, shown_path, teller, writer};
use agentmind_desktop::drafts::{Waiting, plain};
use agentmind_desktop::graph::{Agent, Kind, Page, Step, cuts_between_turns};
use agentmind_desktop::live::{Now, Todo, todo};
use agentmind_desktop::pictures::{Paste, pastes, split};
use agentmind_desktop::talk::{Talk, Verb, printed as unquoted, talk};
use agentmind_desktop::words::Many;
use agentmind_desktop::{BODY, mention, words};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::Arc;

/// A message, or something the agent did before it, which has the key of that message.
#[derive(Clone, PartialEq, Default)]
pub struct Row {
    pub key: i64,
    pub(super) you: bool,
    /// The agent of its session, when another one goes on with the conversation.
    pub(super) agent: Option<&'static str>,
    /// The teammate or the agent session that wrote it, when that was not the person here.
    pub(super) from: Option<SharedString>,
    /// Another agent session wrote it.
    pub(super) told: Option<Told>,
    pub(super) time: String,
    pub body: SharedString,
    pub(super) pictures: usize,
    pub(super) pastes: Vec<Paste>,
    pub(super) moment: SharedString,
    /// The message as it was read, so after the secret filter. This is what Copy gives.
    pub(super) copy: Option<SharedString>,
    /// The agent's own id of the message, by which a session is cut or copied there.
    pub(super) at: Option<String>,
    /// All that the person sent, with the quotes below it. None when the graph has only the beginning.
    pub(super) asked: Option<SharedString>,
    pub(super) plain: Option<Arc<str>>,
    /// The row of the queue that it became.
    pub(super) row: Option<i64>,
    pub(super) ended: Option<SharedString>,
    /// None for the message itself.
    pub done: Option<Done>,
}

#[derive(Clone, PartialEq)]
pub struct Told {
    pub(super) title: SharedString,
    /// The id of that session, when its agent told it. Empty when only the name is known.
    pub(super) by: Option<String>,
    /// The number of the exchange, as in `ask:57`.
    pub(super) number: Option<String>,
    pub(super) words: SharedString,
    /// Set while the message still waits or failed, and then the line says why and offers the way out (issue 118).
    pub(super) waits: Option<Waiting>,
}

impl Row {
    pub(super) fn asks(&self) -> bool {
        self.you && self.told.is_none()
    }

    pub(super) fn id(&self) -> (i64, usize) {
        (self.key, self.done.as_ref().map_or(0, |done| done.n))
    }
}

#[derive(Clone, PartialEq)]
pub struct Done {
    /// Tells the rows before one message apart. The line that opens to all others is 0.
    pub n: usize,
    /// How many rows it stands under, which close with it.
    pub depth: usize,
    pub what: What,
    /// None when there is nothing to open.
    pub open: Option<bool>,
    /// For the line this is read when somebody opens it.
    pub inner: Vec<Row>,
}

#[derive(Clone, PartialEq)]
pub enum What {
    /// "Worked for 4 min", or only a thought. Below others it is "12 earlier steps".
    Line {
        label: SharedString,
        thought: bool,
    },
    GoesOn(Option<Agent>, SharedString),
    Step(Shown),
    /// What a thought says, which is the body of its row.
    Text,
    /// `said`: `asked` and `text` are words of agents and nothing of a program. `about` is the session they are about.
    Printed {
        about: Option<String>,
        asked: SharedString,
        quiet: SharedString,
        text: SharedString,
        said: bool,
        pictures: Option<(Whose, usize)>,
    },
    Note(SharedString),
    Todos(Vec<Todo>),
}

#[derive(Clone, PartialEq)]
pub struct Shown {
    pub(super) kind: Kind,
    pub(super) runs: bool,
    pub(super) failed: bool,
    pub(super) verb: SharedString,
    pub(super) text: SharedString,
    /// The id of the session that it asks or tells something. Its title stands behind the text.
    pub(super) to: Option<String>,
    pub(super) talk: Option<Arc<Talk>>,
    pub(super) rest: SharedString,
    pub(super) took: SharedString,
    pub(super) last: SharedString,
    /// Its path, as the graph has it.
    pub(super) file: Option<String>,
    pub(super) list: bool,
    /// The id by which what came back is read.
    pub opens: Option<String>,
}

pub(super) fn said(rows: &[Row]) -> Vec<&str> {
    rows.iter().rev().filter(|row| row.done.is_none()).take_while(|row| !row.you).map(|row| row.body.as_str()).collect()
}

/// With the free space at its end.
pub(super) fn live(
    rows: &[Row],
    live: &Following,
    names: (&'static str, Option<&'static str>),
    view: &Entity<Transcript>,
    window: &Window,
    cx: &App,
) -> (AnyElement, Pixels) {
    let drawn = view.read(cx).drawn.clone();
    let said = said(rows);
    let words: Vec<Row> =
        live.new_words(&said).map(|(key, body)| Row { key, body: body.clone(), ..Row::default() }).collect();
    let steps = live.steps(&said);
    let line = live
        .line(!steps.is_empty(), view, cx)
        .map(|line| div().w_full().flex().justify_center().child(line.max_w(theme::MEASURE)));
    let todos = live.todos(cx).map(|card| {
        div().w_full().flex().justify_center().pt(theme::CLOSE).pb(theme::NEAR).child(card.max_w(theme::MEASURE))
    });
    let steps = (0..steps.len()).map(|ix| message(&steps, ix, names, view, window, cx)).collect::<Vec<_>>();
    // The steps led to the last words, or came after all of them.
    let before = if live.picture.told || line.is_none() { words.len().saturating_sub(1) } else { words.len() };
    let mut texts = (0..words.len()).map(|ix| {
        let (drawn, text) = (drawn.clone(), message(&words, ix, names, view, window, cx));
        let text = div().w_full().when(ix < before && ix + 1 == before, |d| d.pb(theme::WIDE)).child(text);
        text.when(ix == 0, |d| d.on_prepaint(move |bounds, _, _| drawn.borrow_mut().words = Some(bounds.top())))
    });
    // The room for Copy and the time is there from the start, so nothing moves when they come.
    let space = if before == words.len() { theme::CLOSE } else { theme::COPY };
    let above = texts.by_ref().take(before).collect::<Vec<_>>();
    let below = v_flex().w_full().when(before < words.len(), |d| d.pb(space)).children(texts);
    (
        v_flex()
            .w_full()
            .children(above)
            .children(todos)
            .children(line)
            .children(steps)
            .child(below)
            .into_any_element(),
        space,
    )
}

/// The quiet line of a message that another agent session wrote, from the name above it: in the record, and from
/// `Followup::by` while the record does not have it yet (issue 118). None when a person wrote it.
pub(super) fn told(name: &str, words: &str, waits: Option<Waiting>) -> Option<Told> {
    let (title, by) = teller(name)?;
    let words = words.replace("**", "").replace('`', "");
    let words = clip(&words.split_whitespace().collect::<Vec<_>>().join(" "), 200);
    Some(Told {
        title: shown_path(&hide(title)).into(),
        by: by.map(String::from),
        number: Mark::of(name).map(|(_, mark)| mark.id),
        words: shown_path(&words).into(),
        waits,
    })
}

#[derive(Default)]
pub(super) struct Rows {
    pub(super) rows: Vec<Row>,
    pub(super) older: bool,
    pub(super) newer: bool,
}

/// Runs in the background.
pub(super) fn rows(page: Page, skills: &HashSet<String>) -> Rows {
    let mut rows = Vec::with_capacity(page.messages.len());
    for m in page.messages {
        let you = m.who == "user";
        let sent = you.then(|| writer(&m.body)).and_then(|(name, words)| Some((name?, words)));
        let told = sent.and_then(|(name, words)| told(name, words, None));
        let (from, body) = sent.map_or((None, m.body.as_str()), |(name, words)| (Some(sender(name).into()), words));
        let (pictures, words) = if you { split(body) } else { (0, body) };
        let agent = words::agent(m.agent);
        // Not the sentence with which it goes on: the line above it says that.
        let (spoken, pasted) = if you { pastes(words) } else { Default::default() };
        let words_shown = if pasted.is_empty() { words } else { &*spoken };
        let own = if m.goes_on { own_words(words_shown) } else { words_shown };
        let other = m.model.as_deref().map(|model| words::model(model).to_string());
        let who = if m.goes_on { Some(words::speaker(m.agent).to_string()) } else { other };
        rows.extend(who.map(|who| goes_on(m.key, m.agent, &who)));
        let mode = m.mode.map(|mode| What::Note(format!("Mode: {}", hide(&mode)).into()));
        rows.extend(mode.map(|mode| row(m.key, usize::MAX - 1, 0, mode, Vec::new())));
        // Not the quotes that AgentMind put below it.
        let copy: Option<SharedString> = Some(if you { mention::sentence(own) } else { words })
            .filter(|words| !words.is_empty())
            .map(|words| words.to_string().into());
        let plain = you.then(|| plain(words));
        let asked = (you && m.body.chars().count() <= BODY && !copy.as_ref().is_some_and(|words| secret::any(words)))
            .then(|| words.to_string().into());
        let body = if you { shown(own, skills) } else { secret::markdown(&m.body).into() };
        let (files, commits) = (m.files.len(), m.commits.len());
        let worked = words::worked(m.after.filter(|_| !you), files, commits, m.worked)
            .map(|label| (What::Line { label: label.into(), thought: false }, m.worked || files + commits > 0));
        let line = worked.or_else(|| {
            let thought = m.thought?;
            let label = [words::thinking(false, thought.ms), shown_path(&thought.title)]
                .into_iter()
                .filter(|part| !part.is_empty());
            Some((What::Line { label: label.collect::<Vec<_>>().join(" · ").into(), thought: true }, thought.text))
        });
        rows.extend(line.map(|(what, opens)| {
            let done = Done { n: 0, depth: 0, what, open: opens.then_some(false), inner: Vec::new() };
            Row { key: m.key, done: Some(done), ..Row::default() }
        }));
        // Of another device's session the ends of the turns come later than the messages.
        let inside = !you && m.ended.is_none() && m.agent.is_some_and(cuts_between_turns);
        let moment = words::moment(m.ended.as_ref().map_or(&m.at, |ended| &ended.at)).into();
        let ended = m.ended.map(|ended| words::ended(&ended, &page.today).into());
        rows.push(Row {
            key: m.key,
            you,
            agent,
            from,
            told,
            time: words::clock(&m.at, &page.today),
            moment,
            body,
            pictures,
            pastes: pasted,
            copy,
            at: m.id.filter(|_| !inside),
            asked,
            plain,
            row: m.row,
            ended,
            done: None,
        });
    }
    Rows { rows, older: page.older, newer: page.newer }
}

pub(super) fn goes_on(key: i64, agent: Option<Agent>, who: &str) -> Row {
    row(key, usize::MAX, 0, What::GoesOn(agent, who.to_string().into()), Vec::new())
}

pub(super) fn shown(text: &str, skills: &HashSet<String>) -> SharedString {
    secret::markdown(&mention::told(text, skills)).into()
}

/// Below a message of the agent only when it is an answer: the last thing it said before the person did.
pub(super) fn copied(rows: &[Row], ix: usize) -> Option<&SharedString> {
    let next = rows[ix + 1..].iter().find(|row| row.done.is_none());
    rows[ix].copy.as_ref().filter(|_| rows[ix].you || next.is_none_or(|next| next.you))
}

pub(super) fn under(rows: &[Row], ix: usize) -> usize {
    let depth = |row: &Row| row.done.as_ref().map_or(0, |done| done.depth);
    ix + 1 + rows[ix + 1..].iter().take_while(|row| depth(row) > depth(&rows[ix])).count()
}

/// What is open in the last message stays open when it is read again.
pub(super) fn renewed(old: &[Row], mut new: Vec<Row>) -> Vec<Row> {
    if let Some(Done { open: Some(true), inner, what, .. }) = old.first().and_then(|row| row.done.as_ref())
        && let Some(done) = new.first_mut().and_then(|row| row.done.as_mut())
        && done.open.is_some()
    {
        done.open = Some(true);
        if done.what == *what {
            done.inner = inner.clone();
        }
        new.splice(1..1, old[1..under(old, 0)].iter().cloned());
    }
    new
}

/// `thought` says that the line is itself a thought, so that one opens at once. Runs in the background.
pub(super) fn opened(key: i64, thought: bool, read: Steps) -> Vec<Row> {
    if thought
        && read.note.is_none()
        && let [step] = &read.steps[..]
        && step.kind == Kind::Thought
        && !step.more.is_empty()
    {
        return vec![text(key, 1, 1, step)];
    }
    let last = 3 * read.steps.len() + 1;
    let mut rows = steps(key, &read.steps.into_iter().map(|step| Now { step, runs: false }).collect::<Vec<_>>());
    rows.extend(read.note.map(|note| row(key, last, 1, What::Note(note.into()), Vec::new())));
    rows
}

/// The number after the one of a step is free.
pub(super) fn printed(
    key: i64,
    n: usize,
    depth: usize,
    step: String,
) -> impl FnOnce(&Backend, &str) -> Vec<Row> + Send + 'static {
    move |backend, owner| {
        let read = backend.output(owner, &step);
        vec![row(key, n + 1, depth + 1, read_back(key, read, (owner.into(), step)), Vec::new())]
    }
}

pub(super) fn read_back(key: i64, read: Result<Option<Output>, String>, step: (String, String)) -> What {
    // Claude Code writes the rows of an answer of the model down only when the whole answer is over, seconds after
    // its tools ran. So in the turn that runs, a step that is not found yet is no transcript that is gone.
    let mut what = match read {
        Ok(None) if key == NOW => What::Note(NOT_YET.into()),
        read => came_back(read, step),
    };
    if let What::Printed { quiet, .. } = &mut what
        && key == NOW
        && quiet == NOT_SAID
    {
        *quiet = NOT_BACK_YET.into();
    }
    what
}

pub const NOT_YET: &str = "The agent has not written it down yet.";
pub const NOT_BACK_YET: &str = "The agent has not written down yet what came back.";
const NOT_SAID: &str = "The agent's transcript does not say what came back.";

/// `step` is the session or sub-agent, and the id of the step.
pub(super) fn came_back(read: Result<Option<Output>, String>, step: (String, String)) -> What {
    let output = match read {
        Ok(Some(output)) => output,
        Ok(None) => {
            return What::Note(
                "It can no longer be read, because the agent's transcript is gone or was rewritten.".into(),
            );
        }
        Err(why) => return What::Note(why.into()),
    };
    let talk = talk(Kind::Ran, &output.asked);
    let quiet = match &output.text {
        None => NOT_SAID.into(),
        Some(text) if text.is_empty() && matches!(&talk, Some(talk) if matches!(talk.verb, Verb::Tell | Verb::Say)) => {
            String::new()
        }
        Some(text) if text.is_empty() && output.pictures > 0 => String::new(),
        Some(text) if text.is_empty() => "Nothing came back.".into(),
        Some(_) if output.cut > 0 => format!("… {}", words::count(output.cut, "earlier line")),
        Some(_) => String::new(),
    };
    let text = output.text.unwrap_or_default();
    // The tool of our MCP server has no command.
    let said = talk.is_some() || text.starts_with(QUOTES);
    let (about, text) = if said { unquoted(&text) } else { (None, text) };
    What::Printed {
        about,
        asked: talk.map_or(output.asked, |talk| talk.says).into(),
        quiet: quiet.into(),
        text: text.into(),
        said,
        pictures: (output.pictures > 0).then(|| (Whose::Step(Arc::new(step)), output.pictures)),
    }
}

pub fn row(key: i64, n: usize, depth: usize, what: What, inner: Vec<Row>) -> Row {
    Row {
        key,
        done: Some(Done { n, depth, what, open: (!inner.is_empty()).then_some(false), inner }),
        ..Row::default()
    }
}

pub(super) fn text(key: i64, n: usize, depth: usize, thought: &Step) -> Row {
    Row { body: secret::markdown(&thought.more).into(), ..row(key, n, depth, What::Text, Vec::new()) }
}

/// A row for each step, and one for many of the same kind. Its number comes from its place, so it stays the same while
/// more steps follow. Runs in the background.
pub fn steps(key: i64, steps: &[Now]) -> Vec<Row> {
    let one = |depth: usize, ix: usize| {
        let Now { step, runs } = &steps[ix];
        let says =
            (step.kind == Kind::Thought && !step.more.is_empty()).then(|| text(key, 3 * ix + 3, depth + 1, step));
        let list =
            todo::changed(step).then(|| todo::from_text(&step.more)).filter(|list| !step.failed && !list.is_empty());
        let says = says.or(list.map(|list| self::row(key, 3 * ix + 3, depth + 1, What::Todos(list), Vec::new())));
        let mut row = row(key, 3 * ix + 2, depth, What::Step(in_words(step, *runs)), says.into_iter().collect());
        if let Some(Done { what: What::Step(Shown { opens: Some(_), .. }), open, .. }) = &mut row.done {
            *open = Some(false);
        }
        row
    };
    let looks = |now: &Now| matches!(now.step.kind, Kind::Read | Kind::Searched) && !now.step.failed;
    let changes = |now: &Now| now.step.kind == Kind::Changed && !now.step.failed;
    let (mut rows, mut from) = (Vec::new(), 0);
    for run in steps.chunk_by(|a, b| (looks(a) && looks(b)) || (changes(a) && changes(b))) {
        let all = from..from + run.len();
        from = all.end;
        let [Now { step: first, .. }, _, ..] = run else {
            rows.extend(all.map(|ix| one(1, ix)));
            continue;
        };
        let runs = run.iter().any(|now| now.runs);
        let names = |kind: Kind| {
            run.iter()
                .filter(|now| now.step.kind == kind)
                .map(|now| now.step.text.as_str())
                .collect::<HashSet<_>>()
                .len()
        };
        let (kind, Many { verb, what, rest }) = if changes(&run[0]) {
            let more = names(Kind::Changed) - 1;
            let rest = if more > 0 { format!("and {}", words::count(more, "more file")) } else { String::new() };
            (Kind::Changed, Many { verb: words::step(Kind::Changed, runs), what: name_of(&first.text).0, rest })
        } else {
            let searches = run.iter().filter(|now| now.step.kind == Kind::Searched).count();
            (Kind::Looked, words::looked(names(Kind::Read), searches, runs))
        };
        // Agents do these at the same time, so nobody knows how long they took together.
        let shown = Shown {
            kind,
            verb: verb.into(),
            text: what.into(),
            rest: rest.into(),
            ..in_words(&Step::new(kind, ""), runs)
        };
        rows.push(row(key, 3 * all.start + 1, 1, What::Step(shown), all.map(|ix| one(2, ix)).collect()));
    }
    rows
}

fn in_words(step: &Step, runs: bool) -> Shown {
    let talk = talk(step.kind, &step.text);
    // "Failed" stands before "running a command".
    let bare = match &talk {
        Some(talk) => Some(words::said(talk, runs || step.failed)),
        None => words::bare(step.kind, &step.text, runs || step.failed),
    };
    let (text, rest) = match step.kind {
        _ if bare.is_some() => (bare.filter(|_| step.failed).map(str::to_lowercase).unwrap_or_default(), String::new()),
        Kind::Read | Kind::Changed => name_of(&step.text),
        Kind::Committed => (shown_path(&step.text), step.more.clone()),
        _ => (shown_path(&step.text), String::new()),
    };
    let thought = step.kind == Kind::Thought;
    let verb = match step.kind {
        Kind::Thought => words::thinking(runs, step.ms),
        _ if step.failed => "Failed".into(),
        kind => bare.unwrap_or_else(|| words::step(kind, runs)).into(),
    };
    let kind = talk.as_ref().map_or(step.kind, |talk| match talk.verb {
        Verb::Find => Kind::Searched,
        Verb::Read => Kind::Looked,
        Verb::Ask | Verb::Tell | Verb::Say | Verb::Reply => Kind::Asked,
    });
    Shown {
        kind,
        to: talk.as_ref().map(|talk| talk.to.clone()).filter(|to| !to.is_empty()),
        talk: talk.map(Arc::new),
        runs,
        list: todo::changed(step),
        failed: step.failed,
        verb: verb.into(),
        text: text.into(),
        rest: rest.into(),
        took: if thought { String::new() } else { words::took(step.ms) }.into(),
        last: if step.failed { step.more.clone() } else { String::new() }.into(),
        // An agent also "reads" pages on the web.
        file: (matches!(step.kind, Kind::Read | Kind::Changed)
            && !step.failed
            && !runs
            && !step.text.is_empty()
            && !step.text.contains("://"))
        .then(|| step.text.clone()),
        opens: (step.opens() && !runs).then(|| step.id.clone()),
    }
}

/// An address of a page stays whole.
fn name_of(path: &str) -> (String, String) {
    let path = shown_path(path);
    let split = path
        .rsplit_once(['/', '\\'])
        .filter(|(folder, name)| !folder.is_empty() && !name.is_empty() && !path.contains("://"));
    split.map_or((path.clone(), String::new()), |(folder, name)| (name.into(), format!("in {folder}")))
}

/// Whether a line goes to the icon above and to the one below. A row without an icon has it as long as steps follow.
pub(super) fn joined(rows: &[Row], ix: usize) -> (bool, bool) {
    let depth = |row: &Row| row.done.as_ref().map_or(0, |done| done.depth);
    let step = |row: &Row| depth(row) == 1 && !matches!(row.done, Some(Done { what: What::Note(_), .. }));
    (ix > 0 && depth(&rows[ix - 1]) > 0, rows[ix + 1..].iter().take_while(|row| depth(row) > 0).any(step))
}
