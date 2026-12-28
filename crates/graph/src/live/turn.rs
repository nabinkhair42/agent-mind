//! One turn of an agent, put together from what its source tells.

use super::{Did, Doing, Live, Now, Permission, line};
use crate::models::is_id;
use crate::secrets::{clean, unfinished};
use crate::steps::{self, Kind, Step, titled};
use crate::store::{BODY, clean_body, clip};
use std::cell::OnceCell;

/// How long whole words are kept for the conversation to get them from the transcript, in seconds.
pub(super) const KEPT: i64 = 30;

#[derive(PartialEq)]
enum What {
    Thought,
    Words,
    Tool(Kind),
    Question,
}

struct Part {
    id: String,
    what: What,
    text: String,
    /// What the agent says that its command is for.
    why: String,
    began: i64,
    done: Option<i64>,
}

/// A step as its source tells it. It is cleaned once, when somebody looks at it.
struct Taken {
    id: String,
    began: i64,
    runs: bool,
    step: Step,
    shown: OnceCell<Step>,
}

/// One turn of an agent while it runs.
#[derive(Default)]
pub struct Turn {
    runs: bool,
    since: Option<i64>,
    asked: Option<i64>,
    waited: i64,
    name: Option<String>,
    word: String,
    parts: Vec<Part>,
    steps: Vec<Taken>,
    /// What it asks. More than one when it uses tools side by side.
    asks: Vec<Permission>,
    /// It said something after `steps`. The next step begins a new list.
    told: bool,
    /// When the source began to tell, until it said something. What was done before stands in the agent's record only.
    heard: i64,
    /// How often it said something to its end. The transcript has something new when this grows.
    pub said: u32,
    /// Its last sign of life, in seconds since 1970.
    pub last: i64,
}

impl Turn {
    /// Before anything was told: when the turn began, if one runs.
    pub fn since(began: Option<i64>) -> Self {
        Self { since: began, ..Self::default() }
    }

    pub fn runs(&self) -> bool {
        self.runs
    }

    /// How many tools run. A question to the person is one too, and has no answer yet.
    pub fn tools(&self) -> usize {
        self.parts.iter().filter(|part| matches!(part.what, What::Tool(_) | What::Question)).count()
    }

    /// `at` is in seconds since 1970.
    pub fn take(&mut self, did: Did, at: i64) {
        self.last = self.last.max(at);
        match did {
            Did::Rested => *self = Self { said: self.said, last: self.last, heard: at, ..Self::default() },
            Did::Began => {
                *self = Self {
                    runs: true,
                    since: Some(at),
                    said: self.said,
                    last: self.last,
                    heard: self.heard,
                    ..Self::default()
                }
            }
            Did::Turn(name) => self.name = Some(name).filter(|name| is_id(name)),
            Did::Word(word) => self.word = line(&word),
            // Without its beginning, a piece could be the rest of a secret.
            Did::Thinks { id, more: true, .. } | Did::Says { id, more: true, .. }
                if !self.parts.iter().any(|part| part.id == id && part.done.is_none()) => {}
            Did::Thinks { id, text, more } => self.write(id, What::Thought, text, more, at),
            Did::Says { id, text, more } => self.write(id, What::Words, text, more, at),
            Did::Uses { id, kind, about, why } => {
                self.uses(&id, kind, &about, at);
                self.write(id.clone(), What::Tool(kind), about, false, at);
                for part in self.parts.iter_mut().filter(|part| part.id == id && matches!(part.what, What::Tool(_))) {
                    part.why.clone_from(&why);
                }
            }
            Did::Thought { id, text, ms } => {
                self.goes(at);
                self.thought(id, text, ms, at);
            }
            Did::Asks(id) => {
                self.write(id, What::Question, String::new(), false, at);
                self.asked.get_or_insert(at);
            }
            Did::Wants(permission) => {
                self.goes(at);
                // The same again says it better.
                self.asks.retain(|asked| asked.id != permission.id);
                self.asks.push(permission.checked());
            }
            Did::Fails { id, output } => {
                self.take(Did::Ends(id.clone()), at);
                for taken in self.steps.iter_mut().filter(|taken| taken.id == id) {
                    (taken.step.failed, taken.step.more, taken.shown) = (true, output.clone(), OnceCell::new());
                }
            }
            Did::Ends(id) => {
                self.asks.retain(|asked| asked.id != id);
                for taken in self.steps.iter_mut().filter(|taken| taken.id == id && taken.runs) {
                    (taken.runs, taken.step.ms, taken.shown) =
                        (false, Some((at - taken.began) * 1000), OnceCell::new());
                }
                if let Some(ix) = self.parts.iter().position(|part| part.id == id && part.what == What::Thought) {
                    let part = self.parts.remove(ix);
                    self.thought(part.id, part.text, Some((at - part.began) * 1000).filter(|ms| *ms > 0), at);
                }
                for part in self.parts.iter_mut().filter(|part| part.id == id && part.done.is_none()) {
                    part.done = Some(at);
                    let says = part.what == What::Words && !part.text.trim().is_empty();
                    self.said += says as u32;
                    self.told |= says;
                }
                self.parts.retain(|part| part.done.is_none() || part.what == What::Words);
                if !self.parts.iter().any(|part| part.what == What::Question)
                    && let Some(asked) = self.asked.take()
                {
                    self.waited += (at - asked).max(0);
                }
            }
            Did::Over => {
                for part in self.parts.iter_mut().filter(|part| part.what == What::Words && part.done.is_none()) {
                    // The source did not say that they are whole, so they end where somebody stopped them.
                    part.text = unfinished(&part.text);
                    part.done = Some(at);
                    self.said += 1;
                }
                self.parts.retain(|part| part.what == What::Words);
                self.steps.clear();
                self.asks.clear();
                (self.runs, self.since, self.asked, self.waited, self.name) = (false, None, None, 0, None);
            }
        }
    }

    fn write(&mut self, id: String, what: What, text: String, more: bool, at: i64) {
        // The end of a turn can come before the end of its last words, and a finished text can be said again.
        let (runs, words) = (self.runs, what == What::Words);
        let again = |part: &Part| !more && part.done.is_some() && !id.is_empty() && text.starts_with(&part.text);
        if let Some(part) = self
            .parts
            .iter_mut()
            .find(|part| words && part.what == What::Words && part.id == id && (!runs || again(part)))
        {
            part.text = text;
            return;
        }
        self.goes(at);
        let same = |part: &&mut Part| {
            part.id == id && part.done.is_none() && std::mem::discriminant(&part.what) == std::mem::discriminant(&what)
        };
        if let Some(part) = self.parts.iter_mut().find(same) {
            if more {
                part.text += &text
            } else {
                part.text = text
            }
            part.what = what;
            return;
        }
        if matches!(what, What::Thought | What::Words)
            && let Some(ix) = self.parts.iter().position(|part| part.what == What::Thought)
        {
            // Nobody said that it is whole, so it could end in a piece of a secret.
            let part = self.parts.remove(ix);
            self.thought(part.id, unfinished(&part.text), Some((at - part.began) * 1000).filter(|ms| *ms > 0), at);
        }
        self.parts.retain(|part| part.what != What::Words || part.done.is_none_or(|done| at - done < KEPT));
        self.parts.push(Part { id, what, text, why: String::new(), began: at, done: None });
    }

    /// It works, also when it goes on by itself or its beginning was missed.
    fn goes(&mut self, at: i64) {
        if !self.runs {
            (self.runs, self.since) = (true, self.since.or(Some(at)));
        }
    }

    /// Where the step with this id stands, or the place for a new one.
    fn place(&mut self, id: &str) -> (usize, bool) {
        if let Some(ix) = self.steps.iter().position(|taken| taken.id == id && !id.is_empty()) {
            return (ix, true);
        }
        if std::mem::take(&mut self.told) {
            self.heard = 0;
            self.steps.retain(|taken| taken.runs);
        }
        (self.steps.len(), false)
    }

    /// Every file of a patch is a step of its own.
    fn uses(&mut self, id: &str, kind: Kind, about: &str, at: i64) {
        let (ix, known) = self.place(id);
        let began = if known { self.steps[ix].began } else { at };
        self.steps.retain(|taken| !known || taken.id != id);
        let texts = about.split(if kind == Kind::Changed { ", " } else { "\0" });
        let taken = texts.map(|text| Taken {
            id: id.into(),
            began,
            runs: true,
            step: Step { id: id.into(), ..Step::new(kind, text) },
            shown: OnceCell::new(),
        });
        self.steps.splice(ix..ix, taken);
    }

    fn thought(&mut self, id: String, text: String, ms: Option<i64>, at: i64) {
        let (ix, known) = self.place(&id);
        if !known {
            self.steps.push(Taken {
                id,
                began: at,
                runs: false,
                step: Step::new(Kind::Thought, ""),
                shown: OnceCell::new(),
            });
        }
        let taken = &mut self.steps[ix];
        taken.step.ms = taken.step.ms.or(ms);
        if !text.is_empty() {
            taken.step.more = text;
        }
        taken.shown = OnceCell::new();
    }

    /// The steps, together with what the agent's record says about the same turn: how a tool ended, and what was done before
    /// the source began to tell.
    pub fn steps(&self, record: Option<&Turn>) -> Vec<Now> {
        // A tool is told when its call begins. What it is about comes later, from the source or from the record.
        let bare = |taken: &Taken| taken.step.text.is_empty();
        let same = |a: &Taken, b: &Taken| {
            !a.id.is_empty() && a.id == b.id && (a.step.text == b.step.text || bare(a) || bare(b))
        };
        let before = record.filter(|record| !record.told || self.told).into_iter().flat_map(|record| &record.steps);
        let before = before.filter(|taken| taken.began < self.heard && !self.steps.iter().any(|own| same(own, taken)));
        let own = self.steps.iter().map(|taken| {
            record
                .and_then(|record| record.steps.iter().find(|known| (!known.runs || bare(taken)) && same(known, taken)))
                .unwrap_or(taken)
        });
        // Codex names the commands that a script ran, so the script itself is no step.
        let shown = before
            .chain(own)
            .filter(|taken| taken.runs || (taken.step.kind, taken.step.text.as_str()) != (Kind::Used, "exec"));
        shown
            .map(|taken| Now { step: taken.shown().clone(), runs: taken.runs })
            .filter(|now| !steps::nothing(&now.step))
            .collect()
    }

    /// Its words are the last thing, whole or not.
    fn speaks(&self) -> bool {
        self.told || self.parts.iter().any(|part| part.what == What::Words && part.done.is_none())
    }

    /// What it does at this moment. None while it does not work.
    pub fn doing(&self) -> Option<Doing> {
        if !self.runs {
            return None;
        }
        let thinks = self.parts.iter().find(|part| part.what == What::Thought);
        let title = match thinks {
            Some(part) => clip(titled(&unfinished(&part.text)).0, 80),
            None => self
                .steps
                .iter()
                .rfind(|taken| taken.step.kind == Kind::Thought && !self.speaks())
                .map_or(String::new(), |taken| taken.shown().text.clone()),
        };
        let step = self.parts.iter().rev().find_map(|part| {
            if let What::Tool(kind) = part.what { Some((kind, about(kind, &part.text))) } else { None }
        });
        let agents = self.parts.iter().filter(|part| part.what == What::Tool(Kind::Asked)).count();
        Some(match step {
            _ if self.asked.is_some() || !self.asks.is_empty() => Doing::Asks,
            _ if !title.is_empty() => Doing::Thinks(title),
            Some((Kind::Asked, _)) if agents > 1 => Doing::Agents(agents),
            Some((kind, about)) => Doing::Uses(kind, about),
            None if thinks.is_some() => Doing::Thinks(String::new()),
            None => Doing::Works,
        })
    }

    /// The same for one line in a list, where what the agent says of its command tells more than the command.
    pub fn task(&self) -> Option<Doing> {
        Some(match self.doing()? {
            Doing::Uses(Kind::Ran, command) => {
                let why =
                    self.parts.iter().rev().find(|part| matches!(part.what, What::Tool(_))).map(|part| &*part.why);
                match why {
                    Some(why) if !why.is_empty() => Doing::Thinks(about(Kind::Ran, why)),
                    _ => Doing::Uses(Kind::Ran, command),
                }
            }
            doing => doing,
        })
    }

    /// `now` is in seconds since 1970.
    pub fn live(&self, now: i64) -> Live {
        // As a whole each time, because a piece of a secret is not recognized.
        let shown = |part: &Part| {
            if part.done.is_some() { clean_body(part.text.trim()) } else { clip(unfinished(&part.text).trim(), BODY) }
        };
        let words =
            self.parts.iter().filter(|part| part.what == What::Words && part.done.is_none_or(|done| now - done < KEPT));
        let words = words.map(shown).filter(|text| !text.is_empty()).collect();
        if !self.runs {
            return Live { words, ..Live::default() };
        }
        let thought = self.parts.iter().rfind(|part| part.what == What::Thought).map(shown).unwrap_or_default();
        Live {
            doing: self.doing(),
            todos: Vec::new(),
            thought: titled(&thought).1.into(),
            steps: self.steps(None),
            told: self.speaks(),
            words,
            since: self.since,
            waited: self.waited,
            turn: self.name.clone(),
            permission: self.asks.first().cloned(),
            answering: false,
            word: self.word.clone(),
            note: String::new(),
        }
    }
}

impl Taken {
    fn shown(&self) -> &Step {
        self.shown.get_or_init(|| steps::shown(self.step.clone()))
    }
}

/// What a tool is about on one line, and of files only the names.
fn about(kind: Kind, text: &str) -> String {
    let line = clean(text).split_whitespace().collect::<Vec<_>>().join(" ");
    let name = |path: &str| path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
    let files = matches!(kind, Kind::Read | Kind::Changed);
    clip(&if files { line.split(", ").map(name).collect::<Vec<_>>().join(", ") } else { line }, 80)
}
