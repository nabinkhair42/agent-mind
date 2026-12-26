//! The end of an open conversation while its agent works: a line with a mark that moves and a word, the steps since its
//! last message, and the words it is writing. The page of a session and that of a sub-agent have the same.

use super::transcript::todos;
use super::transcript::{self, Done, NOW, Row, Shown, Transcript, What};
use super::{Shared, icons, now, secret};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::graph::{Doing, Kind, Permission, Step};
use agentmind_desktop::live::{Live, Now, Todo, todo};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The least time between two pictures.
const PACE: Duration = Duration::from_millis(100);
/// How long the line stays after the turn, for the finished message to take its place.
const STAY: Duration = Duration::from_secs(3);
/// A message that came less than this before the end of the turn is the one the line would wait for.
const JUST: Duration = Duration::from_secs(2);

/// How many of the last steps stand there. The ones before them are in a row that opens.
const MOST: usize = 8;
/// The number of that row, and of the one that says why there are no steps.
const EARLIER: usize = usize::MAX;
const NOTE: usize = usize::MAX - 1;

/// What is drawn, prepared in the background.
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
    /// What it did since its last message, and does now, all closed.
    rows: Vec<Row>,
    /// The last words came after these steps.
    pub told: bool,
    /// As the bodies of messages are.
    pub words: Vec<SharedString>,
    since: Option<i64>,
    waited: i64,
    /// What names the turn for a stop.
    pub turn: Option<String>,
    pub permission: Option<Permission>,
    /// What it has to do in this turn.
    todos: Vec<Todo>,
}

impl Picture {
    pub fn of(live: Live) -> Self {
        let mut steps = live.steps;
        // The list itself stands there.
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
            todos: live.todos,
        }
    }
}

/// The live part of one page. Dropping it ends the work for it.
pub struct Following {
    pub picture: Picture,
    /// The turn is over, and the line waits for its message since then.
    over: Option<(Instant, i64)>,
    /// When the conversation got its last message.
    came: Option<Instant>,
    /// Tells the words of the picture apart, also when some before them are gone. No message has such a key, not even one
    /// that is on its way.
    keys: Vec<i64>,
    last_key: i64,
    /// Only the line is there.
    folded: bool,
    /// The rows that are open, by their numbers.
    open: HashSet<usize>,
    /// What came back from the steps that are open, by the number of their row.
    printed: HashMap<usize, Vec<Row>>,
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
        Self {
            picture: Picture::default(),
            over: None,
            came: None,
            keys: Vec::new(),
            last_key: NOW,
            folded: false,
            open: HashSet::new(),
            printed: HashMap::new(),
            _tasks: [pictures, clock],
        }
    }

    /// One that nothing feeds.
    #[cfg(test)]
    pub fn fixed(live: Live) -> Self {
        let mut following = Self {
            picture: Picture::default(),
            over: None,
            came: None,
            keys: Vec::new(),
            last_key: NOW,
            folded: false,
            open: HashSet::new(),
            printed: HashMap::new(),
            _tasks: [Task::ready(()), Task::ready(())],
        };
        following.show(Picture::of(live));
        following
    }

    pub fn show(&mut self, mut new: Picture) {
        let was = std::mem::take(&mut self.picture);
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
                ..was
            };
        } else if new.rows.len() < was.rows.len() {
            self.open.clear(); // These are others.
            self.printed.clear();
        }
        self.picture = new;
    }

    /// The message is here, so the line has nothing left to wait for.
    pub fn arrived(&mut self) {
        self.came = Some(Instant::now());
        self.settled();
    }

    fn settled(&mut self) {
        if self.over.take().is_some() {
            self.picture = Picture { words: std::mem::take(&mut self.picture.words), ..Picture::default() };
        }
    }

    /// Whether something is new after another second.
    pub fn second(&mut self) -> bool {
        if self.over.is_some_and(|(since, _)| since.elapsed() >= STAY) {
            self.settled();
            return true;
        }
        self.picture.line.is_some() && self.over.is_none() && !self.picture.still
    }

    /// Whether there is anything to show, when the conversation ends with these messages of the agent.
    pub fn there(&self, said: &[&str]) -> bool {
        self.picture.line.is_some() || self.new_words(said).next().is_some()
    }

    /// The words that the conversation does not have yet, each with its key.
    pub fn new_words(&self, said: &[&str]) -> impl Iterator<Item = (i64, &SharedString)> {
        self.keys
            .iter()
            .copied()
            .zip(&self.picture.words)
            .filter(|(_, words)| !said.iter().any(|body| has(body, words)))
    }

    /// The steps as they stand there, when the conversation ends with these messages of the agent. It has those that led to
    /// a message together with that one.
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

    /// How many seconds it worked, without waiting for the person.
    fn seconds(&self) -> Option<i64> {
        let end = self.over.map_or_else(now, |(_, at)| at);
        Some(end - self.picture.since? - self.picture.waited).filter(|seconds| *seconds > 0 && !self.picture.still)
    }

    /// What it does, or only that it works where the steps below say it or nobody knows. `listed` says that there are steps below.
    pub fn line(&self, listed: bool, view: &Entity<Transcript>, cx: &App) -> Option<Div> {
        let (line, seconds) = (self.picture.line.clone()?, self.seconds());
        let calm = self.picture.calm || self.picture.step && listed;
        let shown = if calm { self.picture.word.clone() } else { line.clone() };
        let time = seconds.map(|seconds| {
            div().flex_none().font_features(theme::numbers()).child(format!("· {}", words::took(Some(seconds * 1000))))
        });
        let opens = listed || self.folded && !self.picture.rows.is_empty();
        let chevron = opens.then(|| {
            Icon::new(if self.folded { IconName::ChevronRight } else { IconName::ChevronDown })
                .with_size(theme::BODY)
                .flex_none()
        });
        let mark = div().flex_none().pr(theme::TIGHT).child(if self.over.is_none() && !self.picture.still {
            icons::works(theme::SMALL_ICON, cx.theme().link).into_any_element()
        } else {
            icons::agentmind().with_size(theme::SMALL_ICON).text_color(cx.theme().muted_foreground).into_any_element()
        });
        let words = h_flex().min_w_0().gap(theme::TIGHT).text_size(theme::BODY).text_color(cx.theme().muted_foreground);
        let words = words.child(mark).child(secret::line("doing", &shown, cx)).children(time).children(chevron);
        let row = div().w_full().flex().pb(if listed { theme::TIGHT } else { theme::CLOSE });
        // Screen readers get what it does, without the time, which would be read again each second.
        Some(if opens {
            let view = view.clone();
            let button = Button::new("doing")
                .ghost()
                .small()
                .max_w_full()
                .ml(-theme::CLOSE)
                .px(theme::CLOSE)
                .accessibility_label(line)
                .aria_expanded(!self.folded);
            row.child(button.child(words).on_click(move |_, _, cx| view.update(cx, |this, cx| this.fold_live(cx))))
        } else {
            row.child(div().id("doing").role(Role::Status).aria_label(line).min_w_0().child(words.h_6()))
        })
    }

    /// The list of what it has to do, above that line.
    pub fn todos(&self, cx: &App) -> Option<Stateful<Div>> {
        (self.picture.line.is_some() && !self.picture.todos.is_empty())
            .then(|| todos::card("to-do", &self.picture.todos, cx))
    }

    pub fn fold(&mut self) {
        self.folded = !self.folded;
    }

    /// Opens or closes a row. For a step whose result must be read now, its id and how far in it stands.
    pub fn unfold_step(&mut self, n: usize) -> Option<(String, usize)> {
        self.printed.remove(&n);
        if self.open.remove(&n) {
            return None;
        }
        self.open.insert(n);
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

    /// What came back from a step, if it is still open.
    pub fn printed(&mut self, n: usize, rows: Vec<Row>) {
        if self.open.contains(&n) {
            self.printed.insert(n, rows);
        }
    }
}

/// Whether a message holds these words, or an earlier piece of them: some agents write a message bit by bit.
fn has(body: &str, words: &str) -> bool {
    let start = words.char_indices().nth(20).map_or(words, |(end, _)| &words[..end]);
    body.contains(words) || body.rfind(start).is_some_and(|at| words.starts_with(&body[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn words_go_when_the_conversation_has_them() {
        let live =
            Following::fixed(Live { words: vec!["I look at the cart and the coupon.".into()], ..Live::default() });
        let new = |said: &[&str]| live.new_words(said).count();
        assert_eq!(new(&[]), 1);
        assert_eq!(new(&["I look at the shop."]), 1);
        assert_eq!(new(&["First.\n\nI look at the cart and the coupon."]), 0);
        assert_eq!(new(&["First.\n\nI look at the cart and"]), 0, "it is written bit by bit");
        assert!(live.there(&[]) && !live.there(&["I look at the cart and the coupon."]));
    }

    #[test]
    fn the_line_waits_for_the_message_and_its_time_stands_still() {
        let works = Live { doing: Some(Doing::Works), since: Some(now() - 100), waited: 40, ..Live::default() };
        let mut live = Following::fixed(works.clone());
        // The clock goes on meanwhile, for seconds on a busy computer.
        assert!(matches!(live.seconds(), Some(60..90)) && live.second());
        live.show(Picture::of(Live { doing: Some(Doing::Asks), ..works.clone() }));
        assert!(live.seconds().is_none() && !live.second(), "the person's time does not count");
        live.show(Picture::of(works));
        live.show(Picture::of(Live { words: vec!["Done.".into()], ..Live::default() }));
        assert!(live.there(&["Done."]) && !live.second());
        live.arrived();
        assert!(!live.there(&["Done."]) && live.there(&[]));
        live.show(Picture::default());
        assert!(!live.there(&[]));

        // Here the message comes first, and then the end of the turn.
        let mut live = Following::fixed(Live { doing: Some(Doing::Works), ..Live::default() });
        live.arrived();
        assert!(live.there(&[]));
        live.show(Picture::default());
        assert!(!live.there(&[]));
    }

    #[test]
    fn the_last_steps_stand_there_until_the_conversation_has_them() {
        let ran = |n: usize| Now { step: Step::new(Kind::Ran, &format!("make {n}")), runs: n == 19 };
        let works = Live { doing: Some(Doing::Works), steps: (0..20).map(ran).collect(), ..Live::default() };
        let mut live = Following::fixed(works.clone());
        assert_eq!(live.steps(&[]).len(), MOST + 1);
        live.unfold_step(EARLIER);
        assert_eq!(live.steps(&[]).len(), 21);
        live.fold();
        assert!(live.steps(&[]).is_empty());
        live.fold();
        live.show(Picture::of(Live { told: true, words: vec!["It builds.".into()], ..works }));
        assert_eq!((live.steps(&["I look."]).len(), live.steps(&["It builds."]).len()), (21, 0));
        // The turn ends with other words, and the steps wait with the line for the message.
        live.show(Picture::of(Live { words: vec!["It works.".into()], ..Live::default() }));
        assert_eq!((live.steps(&["It builds."]).len(), live.steps(&["It works."]).len()), (21, 0));

        // A thought opens to its words, and keeps its number when it is over.
        let thought = |runs| {
            let step = Step { more: "In cents.".into(), ..Step::new(Kind::Thought, "Counting") };
            Live { doing: Some(Doing::Works), steps: vec![ran(1), Now { step, runs }], ..Live::default() }
        };
        let mut live = Following::fixed(Live { thought: "In cents.".into(), steps: vec![ran(1)], ..thought(true) });
        live.unfold_step(live.steps(&[])[1].done.as_ref().unwrap().n);
        assert_eq!(live.steps(&[]).len(), 3);
        live.show(Picture::of(thought(false)));
        assert_eq!(live.steps(&[])[2].body, "In cents.");
    }

    #[test]
    fn the_word_is_the_agents_own_or_a_plain_one() {
        let word =
            |word: &str| Picture::of(Live { doing: Some(Doing::Works), word: word.into(), ..Live::default() }).word;
        assert_eq!([word("Calculating…"), word("")], ["Calculating…", "Working"]);
    }

    #[test]
    fn a_reason_stands_where_the_steps_would() {
        let note = "ben is offline.".to_string();
        let works = Following::fixed(Live { doing: Some(Doing::Works), note: note.clone(), ..Live::default() });
        assert!(matches!(&works.steps(&[])[0].done.as_ref().unwrap().what, What::Note(shown) if *shown == note));
        // It worked when it was last heard of. Nothing moves, because nobody knows what it does now.
        let mut gone = Following::fixed(Live { note: note.clone(), ..Live::default() });
        assert!(gone.there(&[]) && gone.steps(&[]).is_empty() && gone.picture.line.as_deref() == Some(&note));
        assert!(!gone.second());
    }

    #[test]
    fn words_keep_their_key_while_they_grow_and_others_go() {
        let live = |words: &[&str]| {
            Picture::of(Live { words: words.iter().map(|text| text.to_string()).collect(), ..Live::default() })
        };
        let mut following = Following::fixed(Live { words: vec!["One.".into(), "Two".into()], ..Live::default() });
        let key = |n: i64| i64::MIN + n;
        assert_eq!(following.keys, [key(1), key(2)]);
        following.show(live(&["Two and more"]));
        assert_eq!(following.keys, [key(2)]);
        following.show(live(&["Two and more", "Three"]));
        assert_eq!(following.keys, [key(2), key(3)]);
        following.show(live(&[]));
        following.show(live(&["Two", "Two"]));
        assert_eq!(following.keys, [key(4), key(5)], "a message may still have the ones before");
    }
}
