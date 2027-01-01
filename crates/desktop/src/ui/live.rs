//! The page of a session and that of a sub-agent have the same.

use super::transcript::todos;
use super::transcript::{self, Done, NOT_BACK_YET, NOT_YET, NOW, Row, Shown, Transcript, What};
use super::{Shared, icons, now, parts, secret};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::graph::{Blocked, Doing, Kind, Permission, Step};
use agentmind_desktop::live::{Live, Now, Todo, todo};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const PACE: Duration = Duration::from_millis(100);
/// How long the line stays after the turn, for the finished message to take its place.
const STAY: Duration = Duration::from_secs(3);
/// The same while the conversation lacks words or steps of that turn: Claude Code writes them down up to 8 seconds late.
const LATE: Duration = Duration::from_secs(12);
/// A message that came less than this before the end of the turn is the one the line would wait for.
const JUST: Duration = Duration::from_secs(2);

/// A transcript can have many MB, so an open step that is not written down yet is looked for no more often.
const AGAIN: Duration = Duration::from_secs(1);

/// The steps before these last ones are in a row that opens.
const MOST: usize = 8;
/// The number of that row, and of the one that says why there are no steps.
const EARLIER: usize = usize::MAX;
const NOTE: usize = usize::MAX - 1;

#[derive(Clone, Default, PartialEq)]
pub struct Picture {
    pub line: Option<SharedString>,
    /// What stands there instead when `line` says no more than that it works: the agent's own word, if it has one.
    word: SharedString,
    /// `line` says no more than that it works.
    calm: bool,
    /// `line` is what one of the steps says too.
    step: bool,
    /// It waits for the person, or nobody knows what it does.
    still: bool,
    rows: Vec<Row>,
    /// The last words came after these steps.
    pub told: bool,
    /// As the bodies of messages are.
    pub words: Vec<SharedString>,
    pub since: Option<i64>,
    waited: i64,
    /// What names the turn for a stop.
    pub turn: Option<String>,
    pub permission: Option<Permission>,
    pub answering: bool,
    pub blocked: Option<Blocked>,
    todos: Vec<Todo>,
}

impl Picture {
    pub fn of(live: Live) -> Self {
        let mut steps = live.steps;
        steps.retain(|now| !todo::ends(&now.step) && (live.todos.is_empty() || !todo::changed(&now.step)));
        if !live.thought.is_empty() {
            let title = if let Some(Doing::Thinks(title)) = &live.doing { title } else { "" };
            steps.push(Now { step: Step { more: live.thought, ..Step::new(Kind::Thought, title) }, runs: true });
        }
        let mut rows = transcript::steps(NOW, &steps);
        let mut line: Option<SharedString> = live.doing.as_ref().map(|doing| shown_path(&words::doing(doing)).into());
        let note = Some(live.note).filter(|note| !note.is_empty()).map(|note| SharedString::from(shown_path(&note)));
        match note {
            Some(note) if line.is_some() => rows.push(transcript::row(NOW, NOTE, 1, What::Note(note), Vec::new())),
            // It worked when it was last heard of, and nobody knows more.
            note => line = line.or(note),
        }
        Self {
            still: live.doing.is_none() || live.doing == Some(Doing::Asks),
            calm: matches!(&live.doing, Some(Doing::Works)) || live.doing == Some(Doing::Thinks(String::new())),
            step: matches!(live.doing, Some(Doing::Uses(..))),
            told: live.told,
            line,
            word: if live.word.is_empty() { "Working".into() } else { shown_path(&live.word).into() },
            rows,
            words: live.words.iter().map(|text| secret::markdown(text).into()).collect(),
            since: live.since,
            waited: live.waited,
            turn: live.turn,
            permission: live.permission,
            answering: live.answering,
            blocked: live.blocked,
            todos: live.todos,
        }
    }
}

/// Dropping it ends the work for it.
pub struct Following {
    pub picture: Picture,
    /// The turn is over, and the line waits for its message since then.
    over: Option<(Instant, i64)>,
    /// The last turn that this page saw is over. The list of sessions can take seconds to say that.
    pub ended: bool,
    came: Option<Instant>,
    /// Tells the words of the picture apart, also when some before them are gone. No message has such a key, not even
    /// one that is on its way.
    keys: Vec<i64>,
    last_key: i64,
    folded: bool,
    open: HashSet<usize>,
    printed: HashMap<usize, Vec<Row>>,
    /// Open steps that the agent has not written down yet.
    waits: HashSet<usize>,
    /// Something came since the last look for them.
    news: bool,
    looked: Option<Instant>,
    _tasks: [Task<()>; 2],
}

impl Following {
    pub fn new(shared: &Shared, id: String, cx: &mut Context<Transcript>) -> Self {
        let backend = shared.backend.clone();
        let pictures = cx.spawn(async move |this, cx| {
            let (tell, told) = async_channel::unbounded();
            let _following = backend.follow(&id, move |live| drop(tell.try_send(live)));
            while let Ok(mut live) = told.recv().await {
                while let Ok(newer) = told.try_recv() {
                    live = newer;
                }
                let picture = cx.background_spawn(async move { Picture::of(live) }).await;
                if this.update(cx, |this, cx| this.live(picture, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(PACE).await;
            }
        });
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.second(cx)).is_err() {
                    return;
                }
            }
        });
        Self::with([pictures, clock])
    }

    fn with(tasks: [Task<()>; 2]) -> Self {
        Self {
            picture: Picture::default(),
            over: None,
            ended: false,
            came: None,
            keys: Vec::new(),
            last_key: NOW,
            folded: false,
            open: HashSet::new(),
            printed: HashMap::new(),
            waits: HashSet::new(),
            news: false,
            looked: None,
            _tasks: tasks,
        }
    }

    #[cfg(test)]
    pub fn fixed(live: Live) -> Self {
        let mut following = Self::with([Task::ready(()), Task::ready(())]);
        following.show(Picture::of(live));
        following
    }

    pub fn show(&mut self, mut new: Picture) {
        self.news = true;
        let was = std::mem::take(&mut self.picture);
        self.ended = new.line.is_none() && (self.ended || was.line.is_some());
        let mut old: Vec<_> = was.words.iter().zip(std::mem::take(&mut self.keys)).collect();
        let newest = self.last_key;
        for words in &new.words {
            let key = old.iter().position(|(old, _)| has(words, old)).map(|ix| old.remove(ix).1);
            self.keys.push(key.unwrap_or_else(|| {
                self.last_key += 1;
                self.last_key
            }));
        }
        // Some agents write the last message a moment before their turn ends.
        let waits = was.line.is_some() && self.came.is_none_or(|came| came.elapsed() >= JUST);
        self.over =
            if new.line.is_some() { None } else { self.over.or_else(|| waits.then(|| (Instant::now(), now()))) };
        if self.over.is_some() {
            // The words may still change, and the line only waits.
            new = Picture {
                told: was.told || self.last_key > newest,
                words: new.words,
                turn: None,
                permission: None,
                answering: false,
                blocked: new.blocked,
                ..was
            };
        } else if new.rows.len() < was.rows.len() || !self.open.is_empty() && !ids(&was.rows).is_subset(&ids(&new.rows))
        {
            self.close(); // These are others.
        }
        self.picture = new;
    }

    /// None when no turn runs. The inner one is since when, if that is known.
    pub fn turn(&self) -> Option<Option<i64>> {
        (self.picture.line.is_some() && self.over.is_none()).then_some(self.picture.since)
    }

    pub fn arrived(&mut self) {
        self.came = Some(Instant::now());
        self.settled();
    }

    fn settled(&mut self) {
        if self.over.take().is_some() {
            let Picture { words, blocked, .. } = std::mem::take(&mut self.picture);
            self.picture = Picture { words, blocked, ..Picture::default() };
            self.close();
        }
    }

    /// The numbers of the steps begin anew with the next ones.
    fn close(&mut self) {
        self.open.clear();
        self.printed.clear();
        self.waits.clear();
    }

    pub fn second(&mut self, said: &[&str]) -> bool {
        let lacks = self.new_words(said).next().is_some() || !self.steps(said).is_empty();
        if self.over.is_some_and(|(since, _)| since.elapsed() >= if lacks { LATE } else { STAY }) {
            self.settled();
            return true;
        }
        self.picture.line.is_some() && self.over.is_none() && !self.picture.still
    }

    pub fn there(&self, said: &[&str]) -> bool {
        self.picture.line.is_some() || self.new_words(said).next().is_some()
    }

    pub fn new_words(&self, said: &[&str]) -> impl Iterator<Item = (i64, &SharedString)> {
        self.keys
            .iter()
            .copied()
            .zip(&self.picture.words)
            .filter(|(_, words)| !said.iter().any(|body| has(body, words)))
    }

    /// The steps as they stand there, when the conversation ends with these messages of the agent. It has those that
    /// led to a message together with that one.
    pub fn steps(&self, said: &[&str]) -> Vec<Row> {
        let (rows, mut out) = (&self.picture.rows, Vec::new());
        let last = self.picture.words.last().filter(|_| self.picture.told);
        let over = self.picture.told && last.is_none_or(|words| said.iter().any(|body| has(body, words)));
        if self.folded || over {
            return out;
        }
        // A row that says "1 earlier step" would take the place of that step.
        let earlier = Some(rows.len().saturating_sub(MOST)).filter(|earlier| *earlier > 1).unwrap_or_default();
        let all = self.open.contains(&EARLIER);
        if earlier > 0 {
            let label = words::count(earlier, "earlier step").into();
            let mut row = transcript::row(NOW, EARLIER, 1, What::Line { label, thought: false }, Vec::new());
            row.done.iter_mut().for_each(|done| done.open = Some(all));
            out.push(row);
        }
        rows[if all { 0 } else { earlier }..].iter().for_each(|row| self.opened(row, &mut out));
        out
    }

    fn opened(&self, row: &Row, out: &mut Vec<Row>) {
        let (at, mut row) = (out.len(), row.clone());
        let Some(done) = &mut row.done else { return };
        let open = done.open.is_some() && self.open.contains(&done.n);
        done.open = done.open.map(|_| open);
        let mut inner = std::mem::take(&mut done.inner);
        inner.extend(self.printed.get(&done.n).into_iter().flatten().cloned());
        out.insert(at, row);
        inner.iter().filter(|_| open).for_each(|row| self.opened(row, out));
    }

    fn seconds(&self) -> Option<i64> {
        let end = self.over.map_or_else(now, |(_, at)| at);
        Some(end - self.picture.since? - self.picture.waited).filter(|seconds| *seconds > 0 && !self.picture.still)
    }

    /// `listed`: steps stand below, which say what it does.
    pub fn line(&self, listed: bool, view: &Entity<Transcript>, cx: &App) -> Option<Div> {
        let (line, seconds) = (self.picture.line.clone()?, self.seconds());
        let calm = self.picture.calm || self.picture.step && listed;
        let shown = if calm { self.picture.word.clone() } else { line.clone() };
        let opens = listed || self.folded && !self.picture.rows.is_empty();
        let chevron = opens.then(|| parts::chevron(!self.folded));
        let words = doing(&shown, seconds, self.over.is_none() && !self.picture.still, cx).children(chevron);
        let row = div().w_full().flex().pb(if listed { theme::TIGHT } else { theme::CLOSE });
        Some(if opens {
            let view = view.clone();
            let button = parts::line_button("doing").accessibility_label(line).aria_expanded(!self.folded);
            row.child(button.child(words).on_click(move |_, _, cx| view.update(cx, |this, cx| this.fold_live(cx))))
        } else {
            row.child(still(&line, words))
        })
    }

    pub fn todos(&self, cx: &App) -> Option<Stateful<Div>> {
        (self.picture.line.is_some() && !self.picture.todos.is_empty())
            .then(|| todos::card("to-do", &self.picture.todos, cx))
    }

    pub fn fold(&mut self) {
        self.folded = !self.folded;
    }

    /// For a step whose result must be read now, gives its id and how far in it stands.
    pub fn unfold_step(&mut self, n: usize) -> Option<(String, usize)> {
        self.printed.remove(&n);
        self.waits.remove(&n);
        if self.open.remove(&n) {
            return None;
        }
        self.open.insert(n);
        self.step_of(n)
    }

    fn step_of(&self, n: usize) -> Option<(String, usize)> {
        fn find(rows: &[Row], n: usize) -> Option<&Done> {
            rows.iter()
                .filter_map(|row| row.done.as_ref())
                .find_map(|done| if done.n == n { Some(done) } else { find(&done.inner, n) })
        }
        match find(&self.picture.rows, n)? {
            Done { what: What::Step(Shown { opens: Some(step), .. }), depth, .. } => Some((step.clone(), *depth)),
            _ => None,
        }
    }

    pub fn printed(&mut self, n: usize, rows: Vec<Row>) {
        if !self.open.contains(&n) {
            return;
        }
        let waits = |row: &Row| match row.done.as_ref().map(|done| &done.what) {
            Some(What::Note(note)) => note == NOT_YET,
            Some(What::Printed { quiet, .. }) => quiet == NOT_BACK_YET,
            _ => false,
        };
        if rows.iter().any(waits) {
            self.waits.insert(n);
        } else {
            self.waits.remove(&n);
        }
        self.printed.insert(n, rows);
    }

    /// The open steps to look for again, each with its id and how far in it stands, once something new came.
    pub fn again(&mut self) -> Vec<(usize, String, usize)> {
        if self.waits.is_empty() || !self.news || self.looked.is_some_and(|at| at.elapsed() < AGAIN) {
            return Vec::new();
        }
        (self.news, self.looked) = (false, Some(Instant::now()));
        self.waits.iter().filter_map(|n| self.step_of(*n).map(|(step, depth)| (*n, step, depth))).collect()
    }
}

/// Of the steps that are over. Such a step stays until the next steps begin.
fn ids(rows: &[Row]) -> HashSet<&str> {
    let mut all = HashSet::new();
    for done in rows.iter().filter_map(|row| row.done.as_ref()) {
        if let What::Step(Shown { opens: Some(id), .. }) = &done.what {
            all.insert(id.as_str());
        }
        all.extend(ids(&done.inner));
    }
    all
}

/// Whether a message holds these words, or an earlier piece of them: some agents write a message bit by bit.
fn has(body: &str, words: &str) -> bool {
    let start = words.char_indices().nth(20).map_or(words, |(end, _)| &words[..end]);
    body.contains(words) || body.rfind(start).is_some_and(|at| words.starts_with(&body[at..]))
}

#[cfg(test)]
mod tests;

/// Our mark, what the agent does, and for how long.
fn doing(shown: &str, seconds: Option<i64>, moves: bool, cx: &App) -> Div {
    let time = seconds.map(|seconds| {
        div().flex_none().font_features(theme::numbers()).child(format!("· {}", words::took(Some(seconds * 1000))))
    });
    let mark = div().flex_none().pr(theme::TIGHT).child(if moves {
        icons::works(theme::SMALL_ICON, cx.theme().link).into_any_element()
    } else {
        icons::agentmind().with_size(theme::SMALL_ICON).text_color(cx.theme().muted_foreground).into_any_element()
    });
    let words = h_flex().min_w_0().gap(theme::TIGHT).text_size(theme::BODY).text_color(cx.theme().muted_foreground);
    words.child(mark).child(secret::line("doing", shown, cx)).children(time)
}

/// Screen readers get what it does, without the time, which would be read again each second.
fn still(line: &str, words: Div) -> impl IntoElement {
    div().id("doing").test_support().role(Role::Status).aria_label(line.to_string()).min_w_0().child(words.h_6())
}

/// The line of a turn from the moment that the person sent its message, `seconds` ago, until the agent's own record
/// begins it. It looks as that one, so nothing moves when it comes.
pub fn sent(seconds: i64, cx: &App) -> Div {
    let line = div()
        .w_full()
        .flex()
        .pb(theme::CLOSE)
        .child(still("Working", doing("Working", Some(seconds).filter(|s| *s > 0), true, cx)));
    div().w_full().flex().justify_center().child(line.max_w(theme::MEASURE))
}
