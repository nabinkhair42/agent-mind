//! The conversation of one session, newest message at the bottom.

mod actions;
mod drawn;
mod rows;
pub mod todos;

pub use actions::Edited;
use actions::EditBox;
pub use drawn::prose;
use drawn::{message, shape, tail};
pub use rows::{Done, Row, Shown, What, row, steps};
use rows::{opened, printed, renewed, rows, said, shown, under};

use super::live::{Following, Picture};
use super::files::PictureRead;
use super::links::Rich;
use super::session_menu::Asked;
use super::{Backend, OpenSession, Shared, parts};
use crate::{changes_view, theme};
use agentmind_desktop::app::Steps;
use agentmind_desktop::drafts::Pending;
use agentmind_desktop::files::pictures;
use agentmind_desktop::graph::{Page, Permission, Place, Session};
use agentmind_desktop::marks::Seen;
use agentmind_desktop::pictures::{noted, split};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{ActiveTheme as _, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Older messages are read when this many are left above the view, and as many texts are kept ready on both sides of it.
const AHEAD: usize = 12;
/// The space above the first message and below the last.
const ENDS: Pixels = px(28.);
/// The key of the steps that the agent does now. No message has it.
pub const NOW: i64 = i64::MIN;
/// The question being read is the last one that starts in this first part of the view.
const READ_AT: f32 = 0.25;

/// Someone wants to see what became of a file the agent edited.
pub struct OpenFile(pub String);

/// Another question came into view.
pub struct Moved;

/// The text of a row near the view, which the kit has read already when it comes on screen. A long one is read in the
/// background and has no height until then, which would throw the page to another place.
struct Ready {
    body: SharedString,
    text: Entity<TextViewState>,
    /// Until it was read for the first time.
    _wait: Option<Subscription>,
}

/// What stands below the last message. It has the same height with and without a line, so nothing jumps.
#[derive(Default)]
struct Tail {
    /// The messages that the agent's own record does not show yet, and what is said about each.
    sent: Vec<(Row, String)>,
    /// "Working · 12 s".
    working: Option<String>,
}

impl Tail {
    /// How many of the messages the agent has. What it does now is about them.
    fn taken(&self) -> usize {
        self.sent.iter().take_while(|(_, says)| says.is_empty()).count()
    }
}

/// Where the conversation starts and ends on the screen, and where each row on it does.
#[derive(Default)]
struct Drawn {
    start: Pixels,
    end: Pixels,
    rows: Vec<(usize, Pixels)>,
    /// The live part of the last row, and the words in it.
    live: Option<Pixels>,
    words: Option<Pixels>,
    /// The question someone jumped to, and where it came to stand. It counts as the one in view until it moves,
    /// because the last ones cannot be scrolled to the top.
    jumped: Option<(i64, Option<Pixels>)>,
    seen: Seen,
}

impl Drawn {
    /// Where the list must be for a row to stand at `y`. The space above the conversation is a part of its first row.
    fn at(&self, item_ix: usize, y: Pixels) -> ListOffset {
        let above = self.start - y;
        // Nothing stands above the first one.
        ListOffset { item_ix, offset_in_item: if item_ix == 0 { (above + ENDS).max(px(0.)) } else { above } }
    }

    /// Whether all of a row is on the screen, with this much free space below it.
    fn fits(&self, ix: usize, room: Pixels) -> bool {
        let y = |ix: usize| self.rows.iter().find(|(row, _)| *row == ix).map(|(_, y)| *y);
        y(ix).is_some_and(|y| y >= self.start) && y(ix + 1).is_some_and(|y| y + room <= self.end)
    }

    fn look(&mut self, rows: &[Row], end: Pixels, at_end: bool) -> Seen {
        self.end = end;
        let line = self.start + (end - self.start) * READ_AT;
        let first = if at_end { rows.len() } else { self.rows.iter().rfind(|(_, y)| *y <= line).map_or(0, |(ix, _)| ix + 1) };
        let place = |key: i64| self.rows.iter().find(|(ix, _)| rows.get(*ix).is_some_and(|row| row.key == key)).map(|(_, y)| *y - self.start);
        let mut now = rows[..first.min(rows.len())].iter().rfind(|row| row.you).map(|row| row.key);
        if let Some((key, stood)) = self.jumped {
            let stands = place(key);
            let moved = stood.is_some_and(|stood| stands.is_none_or(|stands| (stands - stood).abs() > px(1.)));
            self.jumped = (!moved).then_some((key, stood.or(stands)));
            now = if moved { now } else { Some(key) };
        }
        let next = rows[first.min(rows.len())..].iter().find(|row| row.you).map(|row| row.key);
        Seen { now, next, passed: now.is_some_and(|key| place(key).is_none_or(|y| y < px(0.))), end: at_end }
    }
}

pub struct Transcript {
    shared: Shared,
    /// The links, files and pictures in the texts.
    rich: Rich,
    session: Option<String>,
    agent: &'static str,
    /// Who wrote the prompts of a sub-agent. None for a session, where the person did.
    lead: Option<&'static str>,
    rows: Rc<Vec<Row>>,
    /// In the list it is one row more, behind the messages.
    tail: Rc<Tail>,
    pending: Vec<Pending>,
    older: bool,
    newer: bool,
    /// None until the first page of this session arrives.
    answer: Option<Result<(), String>>,
    scroller: Entity<MessageScrollerState>,
    drawn: Rc<RefCell<Drawn>>,
    task: Option<Task<()>>,
    /// What the agent does now, for as long as the page is open.
    live: Option<Following>,
    /// `live` has something to show in the last row.
    lives: bool,
    /// By the id of the row, and of the live words.
    texts: HashMap<(i64, usize), Ready>,
    /// The keys of the messages of other agents that are open.
    unfolded: HashSet<i64>,
    /// New messages were announced while a page was being read.
    again: bool,
    /// This session as it is now. None for a sub-agent.
    now: Option<Arc<Session>>,
    /// Why the person's messages cannot be edited now.
    fixed: Option<&'static str>,
    /// The key of the message with the box in its place.
    editing: Option<(i64, Entity<EditBox>, Subscription)>,
    /// The key of the answer whose menu is open.
    menu: Option<i64>,
    _watch: [Subscription; 3],
}

impl EventEmitter<OpenFile> for Transcript {}
impl EventEmitter<OpenSession> for Transcript {}
impl EventEmitter<Moved> for Transcript {}
impl EventEmitter<Asked> for Transcript {}
impl EventEmitter<Edited> for Transcript {}

impl Transcript {
    /// `side` is where a short conversation stands: at the bottom beside the composer, or at the top.
    pub fn new(shared: Shared, rich: Rich, side: ListAlignment, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(side));
        let watch = cx.observe(&scroller, |this, _, cx| {
            this.fill(cx);
            cx.notify();
        });
        let files = cx.observe(&rich.files, |_, _, cx| cx.notify());
        let pictures = cx.subscribe(&rich.files, |this, _, read: &PictureRead, cx| this.picture_was_read(read.0, cx));
        Self {
            shared,
            rich,
            session: None,
            agent: "Agent",
            lead: None,
            rows: Rc::default(),
            tail: Rc::default(),
            pending: Vec::new(),
            older: false,
            newer: false,
            answer: None,
            scroller,
            drawn: Rc::default(),
            task: None,
            live: None,
            lives: false,
            texts: HashMap::new(),
            unfolded: HashSet::new(),
            again: false,
            now: None,
            fixed: None,
            editing: None,
            menu: None,
            _watch: [watch, files, pictures],
        }
    }

    pub fn open(&mut self, session: String, agent: &'static str, message: Option<i64>, cx: &mut Context<Self>) {
        self.live = Some(Following::new(&self.shared, session.clone(), cx));
        (self.session, self.agent, self.lives) = (Some(session), agent, false);
        (self.rows, self.answer, self.again) = (Rc::default(), None, false);
        (self.older, self.newer) = (false, false);
        (self.fixed, self.editing, self.menu) = (None, None, None);
        self.texts.clear();
        self.unfolded.clear();
        (self.tail, self.pending) = (Rc::default(), Vec::new());
        *self.drawn.borrow_mut() = Drawn::default();
        self.scroller.update(cx, |scroller, cx| scroller.reset(0, cx));
        self.read(message.map_or(Place::Latest, Place::Around), cx);
        cx.notify();
    }

    /// The conversation of an agent that `lead` started.
    pub fn open_agent(&mut self, id: String, agent: &'static str, lead: &'static str, cx: &mut Context<Self>) {
        self.open(id, agent, None, cx);
        self.lead = Some(lead);
    }

    /// Follows what the agent does only while somebody sees this conversation.
    pub fn watch(&mut self, seen: bool, cx: &mut Context<Self>) {
        match &self.session {
            Some(session) if seen && self.live.is_none() => {
                self.live = Some(Following::new(&self.shared, session.clone(), cx));
            }
            _ if !seen && self.live.take().is_some() => {
                self.settle(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    /// Adds what was said since, and shows the last message as it is now: some agents write it bit by bit, and its turn may
    /// have ended. A reader who is further up is not moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            self.again = true;
        } else if !self.newer {
            self.read(self.rows.last().map_or(Place::Latest, |row| Place::From(row.key)), cx);
        }
    }

    /// The person's messages with their words. None while the end of the conversation is not loaded.
    pub fn asked(&self) -> Option<Vec<(i64, Arc<str>)>> {
        let whole = matches!(self.answer, Some(Ok(()))) && !self.newer;
        whole.then(|| self.rows.iter().filter_map(|row| Some((row.key, row.plain.clone()?))).collect())
    }

    /// What stands below the last message now.
    pub fn follow(&mut self, pending: Vec<Pending>, working: Option<String>, cx: &mut Context<Self>) {
        if self.pending == pending && self.tail.working == working {
            return;
        }
        let row = |p: &Pending| {
            let text = noted(&p.text);
            let (pictures, words) = split(&text);
            if pictures > 0 {
                self.rich.files.update(cx, |files, cx| files.prepare_pending(p.key, p.text.clone(), &self.shared.backend, cx));
            }
            Row { key: p.key, you: true, time: "Now".into(), body: shown(words), pictures, ..Row::default() }
        };
        let sent = pending.iter().map(row).zip(pending.iter().map(|p| p.says.clone())).collect();
        self.tail = Rc::new(Tail { sent, working });
        self.pending = pending;
        let last = self.rows.len();
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(last..last + 1, cx));
        cx.notify();
    }

    /// Goes to the last message, as after Enter.
    pub fn show_end(&mut self, cx: &mut Context<Self>) {
        self.drawn.borrow_mut().jumped = None;
        if self.newer {
            self.latest(cx);
        } else {
            self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        }
    }

    pub fn seen(&self) -> Seen {
        self.drawn.borrow().seen
    }

    /// Shows one message of this session, and reads around it only when it is not loaded.
    pub fn jump(&mut self, key: i64, cx: &mut Context<Self>) {
        self.drawn.borrow_mut().jumped = Some((key, None));
        match self.rows.iter().position(|row| row.key == key) {
            Some(ix) => self.scroller.update(cx, |scroller, cx| land(scroller, ix, cx)),
            None => self.read(Place::Around(key), cx),
        }
        cx.notify();
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() || self.rows.is_empty() {
            return;
        }
        let scroller = self.scroller.read(cx);
        let (top, up) = (scroller.logical_scroll_top().item_ix, scroller.is_scrolled_up());
        if self.older && top < AHEAD {
            self.read(Place::Before(self.rows[0].key), cx);
        } else if self.newer && !up {
            self.read(Place::After(self.rows[self.rows.len() - 1].key), cx);
        }
    }

    /// The task is dropped when another session opens, so a late page never lands in the wrong conversation.
    fn read(&mut self, place: Place, cx: &mut Context<Self>) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        self.task = Some(cx.spawn(async move |this, cx| {
            let (engine, id) = (backend.clone(), session.clone());
            let (page, early, fixed) = cx.background_spawn(async move {
                let (page, fixed) = (engine.messages(&id, place), engine.keeps_messages(&id));
                let opened = matches!(place, Place::Latest | Place::Around(_));
                let early = page.as_ref().ok().filter(|_| opened || id.contains(":@")).cloned();
                (page.map(rows), early, fixed)
            }).await;
            let _ = this.update(cx, |this, cx| {
                (this.task, this.fixed) = (None, fixed);
                if let Some(page) = early {
                    this.add_work(session, page, cx);
                }
                match page {
                    Ok((rows, older, newer)) => this.add(place, rows, older, newer, cx),
                    Err(e) => {
                        this.answer = Some(Err(e));
                        this.drawn.borrow_mut().jumped = None;
                    }
                }
                if std::mem::take(&mut this.again) {
                    this.refresh(cx);
                }
                cx.notify();
            });
        }));
    }

    /// Finds out which of these messages have steps to open, where that takes longer: on a teammate's computer, and in a
    /// transcript that an older AgentMind read. The conversation is there meanwhile.
    fn add_work(&self, session: String, page: Page, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), session.clone());
        cx.spawn(async move |this, cx| {
            // A problem is told when somebody opens a line, and by the live part.
            let found = cx.background_spawn(async move { backend.late_work(&id, page).ok().flatten().map(|page| rows(page).0) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(rows) = found.filter(|_| this.session == Some(session)) {
                    this.renew(rows, cx);
                }
            });
        })
        .detach();
    }

    /// Puts messages that are there already as they are known now.
    fn renew(&mut self, new: Vec<Row>, cx: &mut Context<Self>) {
        for new in new.chunk_by(|a, b| a.key == b.key) {
            let Some(from) = self.rows.iter().position(|row| row.key == new[0].key) else { continue };
            let end = from + self.rows[from..].iter().take_while(|row| row.key == new[0].key).count();
            let new = renewed(&self.rows[from..end], new.to_vec());
            // The text can be a newer one meanwhile.
            if self.rows[from..end] != new[..] && self.rows[end - 1].body == new[new.len() - 1].body {
                let count = new.len();
                let up = self.scroller.read(cx).is_scrolled_up();
                Rc::make_mut(&mut self.rows).splice(from..end, new);
                self.resize(from..end, count, up, cx);
            }
        }
        cx.notify();
    }

    fn add(&mut self, place: Place, mut new: Vec<Row>, older: bool, newer: bool, cx: &mut Context<Self>) {
        self.answer = Some(Ok(()));
        let words: Vec<(i64, SharedString)> = self.live.iter().flat_map(|live| live.new_words(&said(&self.rows)).map(|(key, words)| (key, words.clone())).collect::<Vec<_>>()).collect();
        let held = self.held(cx);
        // The list may still be drawing with the old rows, so they are copied when they are shared.
        let mut kept = Rc::unwrap_or_clone(std::mem::take(&mut self.rows));
        if let Place::From(key) = place {
            let end = new.iter().take_while(|row| row.key == key).count();
            if end == 0 {
                // It is gone, because its transcript was rewritten.
                self.rows = Rc::new(kept);
                return self.read(Place::Latest, cx);
            }
            let from = kept.iter().position(|row| row.key == key).unwrap_or(kept.len());
            let last = renewed(&kept[from..], new.drain(..end).collect());
            if kept[from..] != last[..] {
                let (range, count) = (from..kept.len(), last.len());
                kept.splice(range.clone(), last);
                let up = self.scroller.read(cx).is_scrolled_up();
                self.resize(range, count, up, cx);
                self.live.iter_mut().for_each(Following::arrived);
            }
        }
        let count = new.len();
        if count > 0 && !matches!(place, Place::Before(_)) {
            self.live.iter_mut().for_each(Following::arrived);
        }
        self.scroller.update(cx, |scroller, cx| match place {
            Place::Latest | Place::Around(_) => {
                (self.older, self.newer) = (older, newer);
                scroller.reset(count + 1, cx);
                if let Place::Around(key) = place
                    && let Some(ix) = new.iter().position(|row| row.key == key)
                {
                    land(scroller, ix, cx);
                }
            }
            Place::Before(_) => {
                self.older = older;
                new.extend(kept);
                scroller.prepend(count, cx);
            }
            Place::After(_) | Place::From(_) => {
                self.newer = newer;
                let added = std::mem::replace(&mut new, kept);
                let end = new.len();
                new.extend(added);
                if count > 0 {
                    scroller.splice(end..end, count, cx);
                }
            }
        });
        self.rows = Rc::new(new);
        self.settle(cx);
        for (n, (key, words)) in words.iter().enumerate() {
            let waits = self.live.as_ref().is_some_and(|live| live.new_words(&said(&self.rows)).any(|(still, _)| still == *key));
            // shortcut: words that became the end of a longer message move up by the height of the line above them, hold
            // them by their end when the list can do that.
            let Some(ix) = self.rows.iter().rposition(|row| row.done.is_none() && !row.you && row.body.starts_with(&**words)).filter(|_| !waits) else { continue };
            if let Some(text) = self.texts.remove(&(*key, 0)) {
                self.texts.entry(self.rows[ix].id()).or_insert(text);
            }
            // The message goes where its words were: the line and the thought above them are gone.
            if let Some(y) = held.filter(|_| n == 0) {
                let place = self.drawn.borrow().at(ix, y);
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(place, cx));
            }
        }
    }

    /// Where the live words stand, when somebody further up reads them: they begin in the view, or nothing else does. The
    /// list itself holds what stands at the top, or its end, but the steps above the words fold into one line.
    fn held(&self, cx: &App) -> Option<Pixels> {
        let drawn = self.drawn.borrow();
        let only = !drawn.rows.iter().any(|(_, y)| *y > drawn.start);
        drawn.words.filter(|y| self.lives && (only || *y >= drawn.start) && self.scroller.read(cx).is_scrolled_up())
    }

    /// Keeps the texts ready that are near the view, and lets go of all others.
    // shortcut: a jump of more than `AHEAD` rows can still meet a long text that was not read, prepare its place when that
    // is seen to matter.
    fn prepare(&mut self, cx: &mut Context<Self>) {
        let (rows, top) = (self.rows.clone(), self.scroller.read(cx).logical_scroll_top().item_ix);
        let (first, last) = self.drawn.borrow().rows.iter().fold((top, top), |(first, last), (ix, _)| (first.min(*ix), last.max(*ix)));
        let near = first.saturating_sub(AHEAD).min(rows.len())..(last + 1 + AHEAD).min(rows.len());
        for row in rows[near.clone()].iter().filter(|row| row.pictures > 0) {
            self.rich.files.update(cx, |files, cx| files.prepare_sent(row.key, &self.shared.backend, cx));
        }
        let mut wanted: Vec<_> = rows[near].iter().filter(|row| !row.body.is_empty()).map(|row| (row.id(), row.body.clone())).collect();
        wanted.extend(self.live.iter().flat_map(|live| live.new_words(&said(&rows)).map(|(key, words)| ((key, 0), words.clone())).collect::<Vec<_>>()));
        let steps = self.live.iter().flat_map(|live| live.steps(&said(&rows)));
        wanted.extend(steps.filter(|row| !row.body.is_empty()).map(|row| (row.id(), row.body)));
        let ids: HashSet<_> = wanted.iter().map(|(id, _)| *id).collect();
        self.texts.retain(|id, _| ids.contains(id));
        for (id, body) in wanted {
            match self.texts.get_mut(&id) {
                Some(ready) if ready.body == body => {}
                Some(ready) => {
                    ready.text.update(cx, |text, cx| text.set_text(&body, cx));
                    ready.body = body;
                }
                None => {
                    for url in pictures(&body) {
                        self.rich.files.update(cx, |files, cx| files.prepare(url, cx));
                    }
                    let text = cx.new(|cx| TextViewState::markdown(&body, cx).hit_testable(true));
                    let wait = text.read(cx).is_parsing().then(|| cx.observe(&text, move |this, text, cx| this.was_read(id, &text, cx)));
                    self.texts.insert(id, Ready { body, text, _wait: wait });
                }
            }
        }
    }

    /// The list may have measured the row above the view while its text had no height.
    fn was_read(&mut self, id: (i64, usize), text: &Entity<TextViewState>, cx: &mut Context<Self>) {
        let Some(ready) = self.texts.get_mut(&id).filter(|_| !text.read(cx).is_parsing()) else { return };
        ready._wait = None;
        self.measure(id, cx);
    }

    /// The same for the pictures in the texts and those of a message.
    fn picture_was_read(&mut self, message: Option<i64>, cx: &mut Context<Self>) {
        if let Some(key) = message {
            return self.measure((key, 0), cx);
        }
        let with: Vec<_> = self.texts.iter().filter(|(_, ready)| ready.body.contains("![")).map(|(id, _)| *id).collect();
        with.into_iter().for_each(|id| self.measure(id, cx));
    }

    fn measure(&mut self, id: (i64, usize), cx: &mut Context<Self>) {
        let Some(ix) = self.rows.iter().position(|row| row.id() == id) else { return };
        if !self.drawn.borrow().rows.iter().any(|(drawn, _)| *drawn == ix) {
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(ix..ix + 1, cx));
        }
        cx.notify();
    }

    /// The turn that runs, when it can be stopped from here.
    pub fn turn(&self) -> Option<String> {
        self.live.as_ref()?.picture.turn.clone()
    }

    /// What the agent asks at this moment.
    pub fn permission(&self) -> Option<Permission> {
        self.live.as_ref()?.picture.permission.clone()
    }

    /// Another picture of what the agent does.
    pub fn live(&mut self, picture: Picture, cx: &mut Context<Self>) {
        self.live.iter_mut().for_each(|live| live.show(picture.clone()));
        self.settle(cx);
        cx.notify();
    }

    /// Another second is over.
    pub fn second(&mut self, cx: &mut Context<Self>) {
        if self.live.as_mut().is_some_and(Following::second) {
            self.settle(cx);
            cx.notify();
        }
    }

    pub fn fold_live(&mut self, cx: &mut Context<Self>) {
        self.live.iter_mut().for_each(Following::fold);
        self.settle(cx);
        cx.notify();
    }

    /// Shows the live part in the last row, or takes it away.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let wants = !self.newer && matches!(self.answer, Some(Ok(()))) && self.live.as_ref().is_some_and(|live| live.there(&said(&self.rows)));
        if std::mem::replace(&mut self.lives, wants) || wants {
            let end = self.rows.len();
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(end..end + 1, cx));
        }
    }

    /// Opens or closes one of the rows before a message.
    fn unfold(&mut self, key: i64, n: usize, cx: &mut Context<Self>) {
        if key == NOW {
            if let Some((step, depth)) = self.live.as_mut().and_then(|live| live.unfold_step(n)) {
                self.look_up(key, n, printed(key, n, depth, step), cx);
            }
            self.settle(cx);
            return cx.notify();
        }
        let Some(ix) = self.rows.iter().position(|row| row.key == key && row.done.as_ref().is_some_and(|done| done.n == n)) else { return };
        let end = under(&self.rows, ix);
        let mut inner = Vec::new();
        if let Some(done) = &mut Rc::make_mut(&mut self.rows)[ix].done {
            let open = !done.open.unwrap_or_default();
            done.open = Some(open);
            if open {
                inner = done.inner.clone();
            }
            if open && inner.is_empty() {
                match &done.what {
                    What::Step(Shown { opens: Some(step), .. }) => {
                        let read = printed(key, n, done.depth, step.clone());
                        self.look_up(key, n, read, cx);
                    }
                    what => {
                        let thought = matches!(what, What::Line { thought: true, .. });
                        self.look_up(key, n, move |backend, _| opened(key, thought, backend.steps(key).unwrap_or_else(|e| Steps { steps: Vec::new(), note: Some(e) })), cx);
                    }
                }
            }
        }
        self.replace(ix, ix + 1..end, inner, cx);
    }

    /// Opens or closes a message of another agent.
    fn unfold_message(&mut self, key: i64, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&key) {
            self.unfolded.insert(key);
        }
        if let Some(ix) = self.rows.iter().rposition(|row| row.key == key) {
            self.replace(ix, ix + 1..ix + 1, Vec::new(), cx);
        }
    }

    /// Reads what stands below a row that was just opened: what the agent did before a message, or what came back from a step.
    fn look_up(&mut self, key: i64, n: usize, read: impl FnOnce(&Backend, &str) -> Vec<Row> + Send + 'static, cx: &mut Context<Self>) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let owner = session.clone();
            let inner = cx.background_spawn(async move { read(&backend, &owner) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.session != Some(session) {
                    return;
                }
                if key == NOW {
                    this.live.iter_mut().for_each(|live| live.printed(n, inner.clone()));
                    this.settle(cx);
                    return cx.notify();
                }
                // It may be closed again.
                let waits = |row: &Row| row.key == key && row.done.as_ref().is_some_and(|done| done.n == n && done.open == Some(true) && done.inner.is_empty());
                let Some(ix) = this.rows.iter().position(waits) else { return };
                let Some(done) = &mut Rc::make_mut(&mut this.rows)[ix].done else { return };
                done.inner = inner.clone();
                this.replace(ix, ix + 1..ix + 1, inner, cx);
            });
        })
        .detach();
    }

    /// Puts other rows below the one at `ix`, which may look different now.
    fn replace(&mut self, ix: usize, range: Range<usize>, new: Vec<Row>, cx: &mut Context<Self>) {
        let count = new.len();
        Rc::make_mut(&mut self.rows).splice(range.clone(), new);
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(ix..ix + 1, cx));
        self.resize(range, count, true, cx);
        cx.notify();
    }

    /// Tells the list that there are other rows in this place. `keep` holds what is on the screen where it is: at its end
    /// the list grows upward, which would take a line away from under the pointer.
    fn resize(&mut self, range: Range<usize>, count: usize, keep: bool, cx: &mut Context<Self>) {
        let drawn = self.drawn.borrow();
        let top = drawn.start + ENDS;
        // A short conversation has free space above it. Then its first row goes to the top.
        let first = drawn.rows.iter().rfind(|(_, y)| *y <= top).or(drawn.rows.first()).filter(|_| keep).map(|&(ix, y)| {
            let item_ix = if ix < range.end { ix.min(range.start + count.saturating_sub(1)) } else { ix - range.len() + count };
            drawn.at(item_ix, y)
        });
        self.scroller.update(cx, |scroller, cx| {
            if range.len() == count {
                scroller.remeasure_items(range, cx);
            } else {
                scroller.splice(range, count, cx);
            }
            first.map(|first| scroller.scroll_to_offset(first, cx));
        });
    }

    fn latest(&mut self, cx: &mut Context<Self>) {
        self.read(Place::Latest, cx);
    }
}

/// Puts a message at the top of the view, with the space above it that the first one has.
fn land(scroller: &mut MessageScrollerState, item_ix: usize, cx: &mut Context<MessageScrollerState>) {
    // Less than nothing of the row is scrolled away. What shows above it is the space below the row before.
    let offset_in_item = if item_ix == 0 { px(0.) } else { -ENDS };
    scroller.scroll_to_offset(ListOffset { item_ix, offset_in_item }, cx);
}

impl Render for Transcript {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = |text: String| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(theme::WIDE)
                .text_size(theme::BODY)
                .text_color(cx.theme().muted_foreground)
                .child(div().max_w(theme::NOTE_WIDTH).text_center().child(text))
                .into_any_element()
        };
        let empty = self.rows.is_empty() && !self.lives;
        match &self.answer {
            None => return div().id("opening").role(Role::Status).aria_label("Opening the conversation").size_full().child(parts::shape("conversation", window, cx, shape)).into_any_element(),
            Some(Err(e)) if empty => {
                let retry = parts::starts(parts::normal("retry", "Try again"), Lucide::RefreshCw, self.task.is_some()).on_click(cx.listener(|this, _, _, cx| {
                    this.refresh(cx);
                    cx.notify();
                }));
                return changes_view::note(Some("The conversation cannot be read"), e.clone(), cx).child(retry.mt(theme::CLOSE)).into_any_element();
            }
            Some(Ok(())) if empty && self.tail.sent.is_empty() => return note(if self.lead.is_some() { "This agent has said nothing yet." } else { "Nothing was said in this session yet." }.into()),
            _ => {}
        }
        // The scroller tells only when it leaves or reaches its end. After an error that is soon enough to try again.
        if matches!(self.answer, Some(Ok(()))) {
            self.fill(cx);
        }
        self.now = self.shared.sessions.borrow().iter().find(|session| Some(&session.id) == self.session.as_ref()).cloned();
        self.prepare(cx);
        let (rows, view, agent, partial) = (self.rows.clone(), cx.entity(), self.agent, self.newer);
        // With only a part of the conversation, this is not its end.
        let (lead, end) = (self.lead, if partial { Rc::default() } else { self.tail.clone() });
        // The composer lies over the end of a session's conversation.
        let over = if lead.is_some() { px(0.) } else { theme::OVERLAP };
        let mut now = self.drawn.borrow_mut();
        now.rows.clear();
        (now.live, now.words) = (None, None);
        drop(now);
        let (drawn, place, all) = (self.drawn.clone(), self.drawn.clone(), self.drawn.clone());
        let (seen_rows, scroller, this) = (self.rows.clone(), self.scroller.clone(), cx.entity());
        div()
            .relative()
            .size_full()
            .on_prepaint(move |bounds, _, _| place.borrow_mut().start = bounds.top())
            .child(
                MessageScroller::new("conversation", self.scroller.clone(), move |ix, window, cx| match rows.get(ix) {
                    Some(_) => {
                        let drawn = drawn.clone();
                        let row = div().child(message(&rows, ix, (agent, lead), &view, window, cx));
                        row.on_prepaint(move |bounds, _, _| drawn.borrow_mut().rows.push((ix, bounds.top()))).into_any_element()
                    }
                    None => tail(&end, &rows, (agent, lead), &view, window, cx),
                })
                .jump_button(!partial)
                .with_jump_button_label("Go to the latest message")
                .with_jump_button_transition(Duration::ZERO)
                .with_list_style(StyleRefinement::default().px(theme::BESIDE).pt(ENDS).pb(over))
                .with_row_style(StyleRefinement::default().pb(px(0.)))
                .with_jump_button_style(StyleRefinement::default().mb(over).border_0().bg(theme::composer(cx.theme())))
                .size_full(),
            )
            // After the rows, so it knows where they are now.
            .on_prepaint(move |bounds, _, cx| {
                let at_end = !partial && !scroller.read(cx).is_scrolled_up();
                let mut drawn = all.borrow_mut();
                let seen = drawn.look(&seen_rows, bounds.bottom(), at_end);
                if std::mem::replace(&mut drawn.seen, seen) != seen {
                    cx.defer(move |cx| this.update(cx, |_, cx| cx.emit(Moved)));
                }
            })
            // Someone jumped here: the end of the conversation is not loaded, so the kit's own button cannot reach it.
            .when(partial, |d| {
                let look = theme::composer(cx.theme());
                d.child(
                    div().absolute().bottom(theme::OVERLAP + theme::APART).left_0().right_0().flex().justify_center().child(
                        Button::new("latest")
                            .secondary()
                            .icon(IconName::ArrowDown)
                            .tooltip("Go to the latest message")
                            .accessibility_label("Go to the latest message")
                            .rounded_full()
                            .bg(look)
                            .on_click(cx.listener(|this, _, _, cx| this.latest(cx))),
                    ),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
