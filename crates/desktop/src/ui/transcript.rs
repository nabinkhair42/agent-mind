//! The conversation of one session, newest message at the bottom.

mod actions;

use super::live::{Following, Picture};
use super::files::{PictureRead, chip, in_line, leads, sent_pictures};
use super::links::Rich;
use super::preview::on_rest;
use super::session_menu::Asked;
use super::{Backend, OpenSession, Shared, icons, parts, secret};
use crate::{changes_view, theme};
pub use actions::Edited;
use actions::EditBox;
use agentmind_desktop::BODY;
use agentmind_desktop::app::{Output, Steps, sender, sent_by, shown_path};
use agentmind_desktop::drafts::{Pending, plain};
use agentmind_desktop::files::pictures;
use agentmind_desktop::graph::{Kind, Page, Place, Session, Step};
use agentmind_desktop::live::Now;
use agentmind_desktop::marks::Seen;
use agentmind_desktop::mention;
use agentmind_desktop::pictures::{noted, split};
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewState, TextViewStyle, markdown_ast::Node};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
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

/// A message, or something the agent did before it, which has the key of that message.
#[derive(Clone, PartialEq, Default)]
pub struct Row {
    pub key: i64,
    you: bool,
    /// The teammate or the agent session that wrote it, when that was not the person here.
    from: Option<SharedString>,
    time: String,
    pub body: SharedString,
    /// How many pictures the person sent with it.
    pictures: usize,
    /// The time below it in full, for the pointer.
    moment: SharedString,
    /// The message as it was read, so after the secret filter. This is what Copy gives.
    copy: Option<SharedString>,
    /// The agent's own id of the message, by which a session is cut or copied there.
    at: Option<String>,
    /// All that the person sent, with the quotes below it. None when the graph has only the beginning.
    asked: Option<SharedString>,
    /// The words that the person sent, to know them again.
    plain: Option<Arc<str>>,
    /// The time and length of the turn that ended with this message.
    ended: Option<SharedString>,
    /// None for the message itself.
    pub done: Option<Done>,
}

impl Row {
    fn id(&self) -> (i64, usize) {
        (self.key, self.done.as_ref().map_or(0, |done| done.n))
    }
}

/// The text of a row near the view, which the kit has read already when it comes on screen. A long one is read in the
/// background and has no height until then, which would throw the page to another place.
struct Ready {
    body: SharedString,
    text: Entity<TextViewState>,
    /// Until it was read for the first time.
    _wait: Option<Subscription>,
}

#[derive(Clone, PartialEq)]
pub struct Done {
    /// Tells the rows before one message apart. The line that opens to all others is 0.
    pub n: usize,
    /// How many rows it stands under, which close with it.
    pub depth: usize,
    pub what: What,
    /// Whether it is open, when there is something to open.
    pub open: Option<bool>,
    /// What opens below it. For the line this is read when somebody opens it.
    pub inner: Vec<Row>,
}

#[derive(Clone, PartialEq)]
pub enum What {
    /// "Worked for 4 min", or only a thought. Below others it is "12 earlier steps".
    Line { label: SharedString, thought: bool },
    Step(Shown),
    /// What a thought says, which is the body of its row.
    Text,
    /// What came back from a step: the whole command, a quiet line such as "… 120 earlier lines", and the last lines.
    Printed { asked: SharedString, quiet: SharedString, text: SharedString },
    Note(SharedString),
}

/// One step in the words of the window, such as "Changed", "cart.rs" and "in src".
#[derive(Clone, PartialEq)]
pub struct Shown {
    kind: Kind,
    runs: bool,
    failed: bool,
    verb: SharedString,
    text: SharedString,
    rest: SharedString,
    took: SharedString,
    /// The last lines of a failed one.
    last: SharedString,
    /// The path of the file, as the graph has it.
    file: Option<String>,
    /// By which what came back is read when somebody opens the step.
    pub opens: Option<String>,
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
            let (page, theirs, fixed) = cx.background_spawn(async move {
                let (page, fixed) = (engine.messages(&id, place), engine.keeps_messages(&id));
                let theirs = page.as_ref().ok().filter(|_| id.contains(":@")).cloned();
                (page.map(rows), theirs, fixed)
            }).await;
            let _ = this.update(cx, |this, cx| {
                (this.task, this.fixed) = (None, fixed);
                if let Some(page) = theirs {
                    this.ask_there(session, page, cx);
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

    /// Asks a teammate's computer which of these messages have steps to open. The conversation is there meanwhile.
    fn ask_there(&self, session: String, page: Page, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), session.clone());
        cx.spawn(async move |this, cx| {
            // A problem is told when somebody opens a line, and by the live part.
            let found = cx.background_spawn(async move { backend.work_there(&id, page).ok().flatten().map(|page| rows(page).0) }).await;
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

/// What the agent said last, since the person did.
fn said(rows: &[Row]) -> Vec<&str> {
    rows.iter().rev().filter(|row| row.done.is_none()).take_while(|row| !row.you).map(|row| row.body.as_str()).collect()
}

/// What the agent does and says now, as the messages before it look, and the free space at its end.
fn live(rows: &[Row], live: &Following, names: (&'static str, Option<&'static str>), view: &Entity<Transcript>, window: &Window, cx: &App) -> (AnyElement, Pixels) {
    let (drawn, place) = (view.read(cx).drawn.clone(), view.read(cx).drawn.clone());
    let said = said(rows);
    let words: Vec<Row> = live.new_words(&said).map(|(key, body)| Row { key, body: body.clone(), ..Row::default() }).collect();
    let steps = live.steps(&said);
    let line = live.line(!steps.is_empty(), view, cx).map(|line| div().w_full().flex().justify_center().child(line.max_w(theme::MEASURE)));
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
    (v_flex().w_full().children(above).children(line).children(steps).child(below).on_prepaint(move |bounds, _, _| place.borrow_mut().live = Some(bounds.top())).into_any_element(), space)
}

/// Puts a message at the top of the view, with the space above it that the first one has.
fn land(scroller: &mut MessageScrollerState, item_ix: usize, cx: &mut Context<MessageScrollerState>) {
    // Less than nothing of the row is scrolled away. What shows above it is the space below the row before.
    let offset_in_item = if item_ix == 0 { px(0.) } else { -ENDS };
    scroller.scroll_to_offset(ListOffset { item_ix, offset_in_item }, cx);
}

type Rows = (Vec<Row>, bool, bool);

/// Runs in the background.
fn rows(page: Page) -> Rows {
    let mut rows = Vec::with_capacity(page.messages.len());
    for m in page.messages {
        let you = m.who == "user";
        let sent = ["Follow-up", "Task"].into_iter().filter(|_| you).find_map(|what| sent_by(what, &m.body));
        let (from, body) = sent.map_or((None, m.body.as_str()), |(name, words)| (Some(sender(name).into()), words));
        let (pictures, words) = if you { split(body) } else { (0, body) };
        // Not the quotes that AgentMind put below it.
        let copy: Option<SharedString> = Some(if you { mention::sentence(words) } else { words }).filter(|words| !words.is_empty()).map(|words| words.to_string().into());
        let plain = you.then(|| plain(words));
        let asked = (you && m.body.chars().count() <= BODY && !copy.as_ref().is_some_and(|words| secret::any(words))).then(|| words.to_string().into());
        let body = if you { shown(words) } else { secret::markdown(&m.body).into() };
        let (files, commits) = (m.files.len(), m.commits.len());
        let worked = words::worked(m.after.filter(|_| !you), files, commits, m.worked).map(|label| (label, m.worked || files + commits > 0, false));
        let line = worked.or_else(|| {
            let thought = m.thought?;
            let label = [words::thinking(false, thought.ms), shown_path(&thought.title)].into_iter().filter(|part| !part.is_empty());
            Some((label.collect::<Vec<_>>().join(" · "), thought.text, true))
        });
        rows.extend(line.map(|(label, opens, thought)| {
            let done = Done { n: 0, depth: 0, what: What::Line { label: label.into(), thought }, open: opens.then_some(false), inner: Vec::new() };
            Row { key: m.key, done: Some(done), ..Row::default() }
        }));
        let moment = words::moment(m.ended.as_ref().map_or(&m.at, |ended| &ended.at)).into();
        let ended = m.ended.map(|ended| words::ended(&ended, &page.today).into());
        rows.push(Row { key: m.key, you, from, time: words::clock(&m.at, &page.today), moment, body, pictures, copy, at: m.id, asked, plain, ended, done: None });
    }
    (rows, page.older, page.newer)
}

/// What a person wrote.
fn shown(text: &str) -> SharedString {
    secret::markdown(&mention::told(text)).into()
}

/// What Copy gives below a message: a person's, or an answer, which is the last thing the agent said before the person did.
fn copied(rows: &[Row], ix: usize) -> Option<&SharedString> {
    let next = rows[ix + 1..].iter().find(|row| row.done.is_none());
    rows[ix].copy.as_ref().filter(|_| rows[ix].you || next.is_none_or(|next| next.you))
}

/// The end of the rows that close with the one at `ix`.
fn under(rows: &[Row], ix: usize) -> usize {
    let depth = |row: &Row| row.done.as_ref().map_or(0, |done| done.depth);
    ix + 1 + rows[ix + 1..].iter().take_while(|row| depth(row) > depth(&rows[ix])).count()
}

/// The rows of the last message as they were read again. What is open there stays open.
fn renewed(old: &[Row], mut new: Vec<Row>) -> Vec<Row> {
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

/// The rows below an opened line. `thought` says that the line is itself a thought, so that one opens at once.
/// Runs in the background.
fn opened(key: i64, thought: bool, read: Steps) -> Vec<Row> {
    if let ([step], None, true) = (&read.steps[..], &read.note, thought)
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

/// Reads what came back from a step, for the row below it. The number after the one of a step is free.
fn printed(key: i64, n: usize, depth: usize, step: String) -> impl FnOnce(&Backend, &str) -> Vec<Row> + Send + 'static {
    move |backend, owner| vec![row(key, n + 1, depth + 1, came_back(backend.output(owner, &step)), Vec::new())]
}

fn came_back(read: Result<Option<Output>, String>) -> What {
    let output = match read {
        Ok(Some(output)) => output,
        Ok(None) => return What::Note("It can no longer be read, because the agent's transcript is gone or was rewritten.".into()),
        Err(why) => return What::Note(why.into()),
    };
    let quiet = match &output.text {
        None => "The agent's transcript does not say what came back.".into(),
        Some(text) if text.is_empty() => "Nothing came back.".into(),
        Some(_) if output.cut > 0 => format!("… {}", words::count(output.cut, "earlier line")),
        Some(_) => String::new(),
    };
    What::Printed { asked: output.asked.into(), quiet: quiet.into(), text: output.text.unwrap_or_default().into() }
}

pub fn row(key: i64, n: usize, depth: usize, what: What, inner: Vec<Row>) -> Row {
    Row { key, done: Some(Done { n, depth, what, open: (!inner.is_empty()).then_some(false), inner }), ..Row::default() }
}

fn text(key: i64, n: usize, depth: usize, thought: &Step) -> Row {
    Row { body: secret::markdown(&thought.more).into(), ..row(key, n, depth, What::Text, Vec::new()) }
}

/// A row for each step, and one for many of the same kind. Its number comes from its place, so it stays the same while more
/// steps follow. Runs in the background.
pub fn steps(key: i64, steps: &[Now]) -> Vec<Row> {
    let one = |depth: usize, ix: usize| {
        let Now { step, runs } = &steps[ix];
        let says = (step.kind == Kind::Thought && !step.more.is_empty()).then(|| text(key, 3 * ix + 3, depth + 1, step));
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
        let names = |kind: Kind| run.iter().filter(|now| now.step.kind == kind).map(|now| now.step.text.as_str()).collect::<HashSet<_>>().len();
        let (kind, (verb, text, rest)) = if changes(&run[0]) {
            let more = names(Kind::Changed) - 1;
            let rest = if more > 0 { format!("and {}", words::count(more, "more file")) } else { String::new() };
            (Kind::Changed, (words::step(Kind::Changed, runs), name_of(&first.text).0, rest))
        } else {
            let searches = run.iter().filter(|now| now.step.kind == Kind::Searched).count();
            (Kind::Looked, words::looked(names(Kind::Read), searches, runs))
        };
        // Agents do these at the same time, so nobody knows how long they took together.
        let shown = Shown { kind, verb: verb.into(), text: text.into(), rest: rest.into(), ..in_words(&Step::new(kind, ""), runs) };
        rows.push(row(key, 3 * all.start + 1, 1, What::Step(shown), all.map(|ix| one(2, ix)).collect()));
    }
    rows
}

/// A step in words.
fn in_words(step: &Step, runs: bool) -> Shown {
    // "Failed" stands before "running a command".
    let bare = words::bare(step.kind, &step.text, runs || step.failed);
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
    Shown {
        kind: step.kind,
        runs,
        failed: step.failed,
        verb: verb.into(),
        text: text.into(),
        rest: rest.into(),
        took: if thought { String::new() } else { words::took(step.ms) }.into(),
        last: if step.failed { step.more.clone() } else { String::new() }.into(),
        // An agent also "reads" pages on the web.
        file: (matches!(step.kind, Kind::Read | Kind::Changed) && !step.failed && !runs && !step.text.is_empty() && !step.text.contains("://")).then(|| step.text.clone()),
        opens: (step.opens() && !runs).then(|| step.id.clone()),
    }
}

/// The name of a file, and "in" its folder. An address of a page stays whole.
fn name_of(path: &str) -> (String, String) {
    let path = shown_path(path);
    let split = path.rsplit_once(['/', '\\']).filter(|(folder, name)| !folder.is_empty() && !name.is_empty() && !path.contains("://"));
    split.map_or((path.clone(), String::new()), |(folder, name)| (name.into(), format!("in {folder}")))
}

/// Where a thin line joins the icons of the steps: above and below the icon of this row. A row without one has a line
/// beside it as long as steps follow.
fn joined(rows: &[Row], ix: usize) -> (bool, bool) {
    let depth = |row: &Row| row.done.as_ref().map_or(0, |done| done.depth);
    let step = |row: &Row| depth(row) == 1 && !matches!(row.done, Some(Done { what: What::Note(_), .. }));
    (ix > 0 && depth(&rows[ix - 1]) > 0, rows[ix + 1..].iter().take_while(|row| depth(row) > 0).any(step))
}

/// One of the rows before a message, with all of them.
fn done(rows: &[Row], ix: usize, done: &Done, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let (row, next, (above, below)) = (&rows[ix], rows.get(ix + 1), joined(rows, ix));
    let (key, n, quiet) = (row.key, done.n, cx.theme().muted_foreground);
    let last = next.is_none_or(|next| next.done.is_none());
    let side = (theme::SMALL_ICON + theme::CLOSE) * done.depth.saturating_sub(1) as f32;
    let place = div().w_full().max_w(theme::MEASURE).pl(side).when(last, |d| d.pb(theme::CLOSE)).text_size(theme::BODY).text_color(quiet);
    let place = place.when(last && next.is_some_and(|next| next.you), |d| d.pb(theme::AFTER_YOU));
    let join = || div().absolute().left(theme::SMALL_ICON / 2. - px(0.5)).w(px(1.)).bg(quiet.opacity(0.4));
    // Half a row, without the icon and a little space.
    let half = theme::STEP / 2. - theme::SMALL_ICON / 2. - px(3.);
    let icons = done.depth == 1 && matches!(done.what, What::Step(_));
    let place = match done.depth {
        0 => place,
        _ if icons => place.relative().when(above, |d| d.child(join().top_0().h(half))).when(below, |d| d.child(join().top(theme::STEP - half).bottom_0())),
        _ => place.relative().when(below, |d| d.child(join().top_0().bottom_0())),
    };
    let chevron = done.open.map(|open| Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).with_size(theme::BODY).flex_none());
    let button = |label: String| {
        let button = Button::new(ElementId::from(format!("done-{key}-{n}"))).ghost().small().max_w_full().ml(-theme::CLOSE).px(theme::CLOSE);
        let view = view.clone();
        button.accessibility_label(label).when_some(done.open, |b, open| {
            b.aria_expanded(open).on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold(key, n, cx)))
        })
    };
    let mono = cx.theme().mono_font_family.clone();
    // What a program said, on a ground of its own.
    let block = || div().mb(theme::CLOSE).px(theme::NEAR).py(theme::CLOSE).rounded(theme::SURFACE_RADIUS).bg(cx.theme().muted)
        .font_family(mono.clone()).text_size(theme::SMALL).line_height(theme::CODE_LINE);
    let place = match &done.what {
        What::Printed { asked, quiet, text } => {
            let words = div()
                .children((!asked.is_empty()).then(|| div().text_color(cx.theme().foreground).child(secret::whole("asked", asked, cx))))
                .children((!quiet.is_empty()).then(|| div().font_family(cx.theme().font_family.clone()).child(quiet.clone())))
                .children((!text.is_empty()).then(|| secret::whole("printed", text, cx)));
            // The conversation takes the wheel from a plain area that scrolls, but not from one of the kit.
            place.child(block().child(words.overflow_y_scrollbar().id(ElementId::from(format!("printed-{key}-{n}"))).max_h(theme::PRINTED)))
        }
        What::Line { label, .. } => {
            let words = h_flex().min_w_0().gap(theme::TIGHT).text_size(theme::BODY).text_color(quiet).child(secret::line("worked", label, cx)).children(chevron);
            let place = place.when(done.depth > 0, |d| d.pl(theme::SMALL_ICON + theme::CLOSE));
            // As high as the button, because the one can become the other.
            if done.open.is_some() { place.flex().child(button(label.to_string()).child(words)) } else { place.child(words.h_6()) }
        }
        What::Note(note) => place.py(theme::TIGHT).child(note.clone()),
        What::Text => {
            let text = text_of(row, view, cx);
            place.pb(theme::CLOSE).child(div().pl(theme::SMALL_ICON + theme::CLOSE).line_height(relative(theme::READING_LINES)).child(text))
        }
        What::Step(step) => {
            let color = if step.failed { theme::danger(cx.theme()) } else { quiet };
            let text = div().min_w_0().text_color(cx.theme().foreground).when(step.kind == Kind::Ran, |d| d.font_family(mono.clone()).text_size(theme::SMALL));
            // A long folder is cut before the name of the file, and a long message before the hash of the commit.
            let file = matches!(step.kind, Kind::Read | Kind::Changed) && !step.rest.is_empty();
            let text = text.when(file, |d| d.flex_none().max_w(theme::STEP_NAME));
            let words = h_flex()
                .min_w_0()
                .gap(theme::CLOSE)
                .text_size(theme::BODY)
                .text_color(quiet)
                .child(if step.runs { icons::runs(cx).into_any_element() } else { icon(step).with_size(theme::SMALL_ICON).flex_none().text_color(color).into_any_element() })
                .child(div().flex_none().text_color(color).child(step.verb.clone()))
                .when(!step.text.is_empty(), |d| d.child(text.child(secret::line("step", &step.text, cx))))
                .when(!step.rest.is_empty(), |d| d.child(div().min_w_0().truncate().when(step.kind == Kind::Committed, |d| d.flex_none()).child(step.rest.clone())))
                .children(chevron);
            let label = [&step.verb, &step.text, &step.rest].map(|part| part.as_str()).join(" ");
            let words = match &step.file {
                _ if done.open.is_some() => button(label).child(words).into_any_element(),
                Some(path) if step.kind == Kind::Read => {
                    let named = div().id("read").min_w_0().child(button(format!("Show {}", step.text)).child(words));
                    leads(&view.read(cx).rich.files, path.clone(), None, named).into_any_element()
                }
                Some(path) => {
                    let (view, path) = (view.clone(), path.clone());
                    let show = move |_: &ClickEvent, _: &mut Window, cx: &mut App| view.update(cx, |_, cx| cx.emit(OpenFile(path.clone())));
                    button(format!("Show the changes of {}", step.text)).child(words).on_click(show).into_any_element()
                }
                None => words.into_any_element(),
            };
            let took = div().flex_none().text_size(theme::SMALL).child(step.took.clone());
            let line = h_flex().w_full().h(theme::STEP).gap(theme::APART).child(div().flex().flex_1().min_w_0().child(words)).child(took);
            // They stay until the whole is there.
            let whole = done.open == Some(true) && next.is_some_and(|next| matches!(next.done, Some(Done { what: What::Printed { .. }, .. })));
            let lines = (!step.last.is_empty() && !whole).then(|| block().ml(theme::SMALL_ICON + theme::CLOSE).child(secret::whole("last", &step.last, cx)));
            place.child(line).children(lines)
        }
    };
    div().w_full().flex().justify_center().child(place).into_any_element()
}

fn icon(step: &Shown) -> Icon {
    match step.kind {
        _ if step.failed => Icon::new(IconName::CircleX),
        Kind::Thought => Icon::new(assets::IconName::Brain),
        Kind::Ran => Icon::new(IconName::SquareTerminal),
        Kind::Read => Icon::new(IconName::File),
        Kind::Searched | Kind::Looked => Icon::new(IconName::Search),
        Kind::Changed => Icon::new(assets::IconName::Pencil),
        Kind::Asked => Icon::new(assets::IconName::Bot),
        Kind::Used => Icon::new(assets::IconName::Wrench),
        Kind::Committed => Icon::new(assets::IconName::GitCommitHorizontal),
    }
}

/// The text of a row, which is ready near the view.
fn text_of(row: &Row, view: &Entity<Transcript>, cx: &App) -> TextView {
    match view.read(cx).texts.get(&row.id()) {
        Some(ready) => prose(TextView::new(&ready.text), Some((ready.text.clone(), ready.body.clone())), view, &view.read(cx).rich, cx),
        None => prose(TextView::markdown(ElementId::from(format!("text-{}-{}", row.id().0, row.id().1)), row.body.clone()), None, view, &view.read(cx).rich, cx),
    }
}

/// Markdown as the conversation shows it. `from` is the state and the source of a text that is ready.
pub fn prose(text: TextView, from: Option<(Entity<TextViewState>, SharedString)>, view: &Entity<Transcript>, rich: &Rich, cx: &App) -> TextView {
    let theme = cx.theme();
    let mut wide = StyleRefinement::default();
    // One that is too wide scrolls in itself, after its cells have wrapped.
    wide.overflow.x = Some(Overflow::Scroll);
    let text = text
        .plugin(InSession(view.clone()))
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        .style(
            TextViewStyle::default()
                .code_block(StyleRefinement::default().border_0().rounded(theme::SURFACE_RADIUS))
                // As in Tallwatch: a quiet frame, the names of the columns on a tint, and one line between the rows.
                .table(wide.font_features(theme::numbers()).border_color(theme.border).rounded(theme::SURFACE_RADIUS).bg(transparent_black()))
                .table_head(StyleRefinement::default().bg(theme.muted).text_color(theme.muted_foreground).font_weight(FontWeight::MEDIUM))
                // A short cell beside a long one stands at the first line of that, where the eye reads on.
                .table_cell(StyleRefinement::default().border_color(transparent_black()).justify_start().px(theme::NEAR).py(theme::CLOSE)),
        )
        .inline_code_style(
            StyleRefinement::default()
                .bg(theme.sidebar_accent)
                .rounded(px(5.))
                .px(theme::TIGHT)
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size),
        )
        // The language and Copy lie over the corner of the code under the pointer, and take no line of their own.
        .code_block_actions(|block, window, cx| {
            let keyboard = window.last_input_was_keyboard();
            // Out of the layout, because the kit paints a ground as large as this, also while nothing of it is seen.
            h_flex()
                .absolute()
                .top_0()
                .right_0()
                .whitespace_nowrap()
                .bg(cx.theme().muted)
                .pt(px(6.))
                .pl(theme::CLOSE)
                .gap(theme::TIGHT)
                .font_family(cx.theme().font_family.clone())
                .text_size(theme::SMALL)
                .line_height(theme::CODE_LINE)
                .text_color(cx.theme().muted_foreground)
                .when(!keyboard, |d| d.opacity(0.).group_hover("message", |d| d.opacity(1.)))
                .children(block.lang())
                .child(Clipboard::new("copy").value(block.code()).accessibility_label("Copy the code"))
        })
        // What an agent wrote must not make this computer fetch anything.
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())));
    rich.show(text, from)
}

/// A session that a person named in a message.
#[derive(Clone)]
struct InSession(Entity<Transcript>);

impl MarkdownPlugin for InSession {
    fn name(&self) -> &str {
        "session"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let id = link.url.strip_prefix(mention::SESSION)?;
        Some(MarkdownNode::new("session", id.to_string()).text(node.to_string()))
    }

    fn render_inline(&self, node: &MarkdownNode, at: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
        let id = node.data::<String>()?;
        // The message has the id from the session's own computer. Here one of a teammate has the computer before it.
        let theirs = id.strip_prefix("session:").map(|id| format!("/{id}"));
        let here = |s: &&Arc<Session>| s.id == *id || s.id.starts_with("session:@") && theirs.as_ref().is_some_and(|end| s.id.ends_with(end.as_str()));
        let session = self.0.read(cx).shared.sessions.borrow().iter().find(here).cloned();
        let title = SharedString::from(node.as_text().to_string());
        let chip = chip("session", icons::agent(session.as_ref().and_then(|s| s.agent)), cx).font_family(cx.theme().font_family.clone()).text_size(theme::BODY);
        let chip = chip.role(Role::Link).aria_label(title.clone()).child(div().min_w_0().truncate().text_color(cx.theme().foreground).child(title));
        let (view, shared) = (self.0.clone(), self.0.read(cx).shared.clone());
        in_line(at, chip.when_some(session, |d, session| {
            let open = OpenSession { id: session.id.clone(), hit: None };
            on_rest(d, session, shared, false).cursor_pointer().hover(|d| d.bg(cx.theme().sidebar_accent.blend(cx.theme().list_hover))).on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())))
        }))
    }
}

/// The space between two messages, by whether the person wrote them.
fn between(first: bool, second: bool) -> Pixels {
    match (first, second) {
        (false, true) => theme::BEFORE_YOU,
        (true, false) => theme::AFTER_YOU,
        (false, false) => theme::WIDE,
        // The time stands there under the pointer.
        (true, true) => theme::AFTER_YOU,
    }
}

/// What the agent does now, between the messages it has and those that wait, and one quiet line. When the record has them
/// they stand where they stood, because the line has its place also when it is empty.
fn tail(tail: &Tail, rows: &[Row], names: (&'static str, Option<&'static str>), view: &Entity<Transcript>, window: &Window, cx: &App) -> AnyElement {
    let quiet = cx.theme().muted_foreground;
    let line = |words: String, right: bool| {
        let line = div().id("said-now").role(Role::Status).max_w(theme::MEASURE).w_full().truncate().text_size(theme::SMALL).line_height(ENDS).text_color(quiet);
        h_flex().w_full().h(ENDS).justify_center().child(line.when(right, |d| d.text_right()).child(words))
    };
    let this = view.read(cx);
    let now = this.live.as_ref().filter(|_| this.lives);
    let (count, taken) = (tail.sent.len(), tail.taken());
    let before = if now.is_some() { taken } else { count };
    let sent = |(ix, (row, says)): (usize, &(Row, String))| {
        let next = tail.sent.get(ix + 1).map(|(_, next)| next);
        // One line is enough for those that wait for the same.
        let says = says.clone();
        let own = (ix + 1 < count && !says.is_empty() && next != Some(&says)).then(|| line(says, true));
        let space = if ix + 1 < count || now.is_some() && ix < before { theme::AFTER_YOU } else { px(0.) };
        let text = message(std::slice::from_ref(row), 0, (names.0, None), view, window, cx);
        // What is in them has the same ids in each, and in the live words beside them.
        v_flex().id(("sent", row.key as u64)).w_full().pb(space).child(div().w_full().opacity(0.65).child(text)).children(own)
    };
    let (first, waiting): (Vec<_>, Vec<_>) = tail.sent.iter().enumerate().partition(|(ix, _)| *ix < before);
    // The last answer already has the room for its Copy button below it.
    let above = rows.last().filter(|_| !first.is_empty()).map_or(px(0.), |row| between(row.you, true) - if row.you { px(0.) } else { theme::COPY });
    // The quiet line would say the same once more.
    let working = tail.working.clone().filter(|_| now.is_none_or(|now| now.picture.line.is_none()));
    let now = now.map(|now| live(rows, now, names, view, window, cx));
    let gap = now.as_ref().filter(|_| !waiting.is_empty()).map_or(px(0.), |(_, space)| theme::BEFORE_YOU - *space);
    let says = tail.sent.last().map(|(_, says)| says.clone()).filter(|says| !says.is_empty());
    let below = line(says.clone().or(working).unwrap_or_default(), says.is_some());
    let first = first.into_iter().map(sent).collect::<Vec<_>>();
    let waiting = waiting.into_iter().map(sent).collect::<Vec<_>>();
    v_flex().w_full().pt(above).children(first).children(now.map(|(now, _)| now)).child(v_flex().w_full().pt(gap).children(waiting)).child(below).into_any_element()
}

/// `names` are the agent's, and that of who leads a sub-agent.
fn message(rows: &[Row], ix: usize, names: (&'static str, Option<&'static str>), view: &Entity<Transcript>, window: &Window, cx: &App) -> AnyElement {
    let (row, theme, (agent, lead)) = (&rows[ix], cx.theme(), names);
    if let Some(before) = &row.done {
        return done(rows, ix, before, view, cx);
    }
    // While the agent goes on, its last message is no answer yet, and the next one follows it.
    let this = view.read(cx);
    let goes_on = row.key >= 0 && ix + 1 == rows.len() && this.lives && this.tail.taken() == 0;
    let copy = copied(rows, ix).filter(|_| row.you || !goes_on);
    let below = rows.get(ix + 1).map(|next| next.you).or(goes_on.then_some(false)).map_or(px(0.), |next| between(row.you, next));
    // Room for the line with Copy and the time, which stands in the free space below every other answer.
    let below = if !row.you && copy.is_some() || row.ended.is_some() { below.max(theme::COPY) } else { below };
    let last = ix + 1 == rows.len();
    if let Some(edit) = this.edit_of(row) {
        let pictures = (row.pictures > 0).then(|| sent_pictures(&this.rich.files, &this.shared.backend, row.key, row.pictures, cx));
        return div().w_full().flex().justify_center().child(v_flex().w_full().max_w(theme::MEASURE).pb(below).items_end().gap(theme::CLOSE).children(pictures).child(edit)).into_any_element();
    }
    let name: SharedString = if row.you { row.from.clone().unwrap_or(lead.unwrap_or("You").into()) } else { agent.into() };
    let text = text_of(row, view, cx);
    let text = div().min_w_0().text_size(theme::READING).line_height(relative(theme::READING_LINES)).child(text);
    let text = match row.you {
        // No person wrote this, so it is no blue bubble.
        true if lead.is_some() => v_flex()
            .w_full()
            .px(theme::APART)
            .py(theme::NEAR)
            .gap(theme::TIGHT)
            .rounded(theme::TRAY_RADIUS)
            .bg(theme.muted)
            .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(name.clone()))
            .child(text),
        true => text.ml_auto().max_w(relative(0.82)).px(theme::APART).py(px(10.)).rounded(theme::BUBBLE_RADIUS).bg(theme::bubble(theme)),
        false => text.w_full(),
    };
    let text = match row.pictures {
        0 => text,
        count => v_flex().w_full().items_end().gap(theme::CLOSE).child(sent_pictures(&this.rich.files, &this.shared.backend, row.key, count, cx)).when(!row.body.is_empty(), |d| d.child(text)),
    };
    // Copy and the times stand in the free space below the message, so nothing moves.
    let quiet = |below: Pixels| div().absolute().right_0().bottom(below).h(theme::AFTER_YOU).flex().items_center().text_size(theme::SMALL).text_color(theme.muted_foreground);
    let dated = |id: &'static str, words: SharedString| {
        let moment = row.moment.clone();
        div().id((id, row.key as u64)).child(words).when(!moment.is_empty(), |d| d.tooltip(move |window, cx| Tooltip::new(moment.clone()).build(window, cx)))
    };
    let ended = row.ended.clone().map(|ended| quiet(below - theme::COPY).child(dated("ended", ended)));
    let hidden = !window.last_input_was_keyboard();
    // One that is on its way has words about it there.
    let seen = |always: bool, part: AnyElement| div().child(part).when(!always && hidden, |d| d.opacity(0.).group_hover("answer", |d| d.opacity(1.)));
    let change = actions::pencil(row, view, cx).map(|button| seen(false, button.into_any_element()));
    let more = copy.filter(|_| !row.you).and_then(|_| actions::more(row, view, cx));
    let open = more.as_ref().is_some_and(|(_, open)| *open);
    let copy = copy.map(|text| {
        let name = if row.you { "Copy the message" } else { "Copy the answer" };
        let button = Clipboard::new(("copy", row.key as u64)).value(text.clone()).tooltip("Copy").accessibility_label(name);
        seen(!row.you && last || open, button.when(row.you, |button| button.xsmall()).into_any_element())
    });
    let (mine, copy) = if row.you { (copy, None) } else { (None, copy) };
    let said_at = row.from.as_ref().map_or(row.time.clone(), |from| format!("From {from} · {}", row.time)).into();
    // The time keeps its place at the edge of the bubble when Copy comes beside it.
    let said_at = (row.plain.is_some() && !row.time.is_empty()).then(|| quiet(below - theme::AFTER_YOU).gap(theme::TIGHT).children(mine).children(change).child(dated("said-at", said_at)));
    let copy = copy.map(|button| {
        // One quiet line in the free space below the answer. The icon stands below the first letter of the text.
        h_flex().absolute().left(-theme::COPY_SIDE).bottom(below - theme::COPY).gap(theme::TIGHT).child(button).children(more.map(|(button, _)| seen(last || open, button)))
    });
    // Who speaks shows in the shape. Screen readers get it in words, with the time.
    let said = div().id("said").test_support().group("message").role(Role::Group).aria_label(format!("{name}, {}", row.time));
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            v_flex()
                .group("answer")
                .relative()
                .w_full()
                .max_w(theme::MEASURE)
                .pb(below)
                .child(said.w_full().flex().child(text))
                .children(copy)
                .children(ended)
                .children(said_at),
        )
        .into_any_element()
}

/// A question and its answer, where the end of the conversation is going to be.
fn shape(cx: &App) -> AnyElement {
    let bars = [0.9, 0.95, 0.6].map(|width| h_flex().h(theme::CODE_LINE).child(parts::bar(relative(width), cx)));
    let question = h_flex().justify_end().pb(theme::AFTER_YOU).child(parts::block(theme::SETTING_ROW, theme::BUBBLE_RADIUS, cx).w(relative(0.5)));
    let turn = v_flex().w_full().max_w(theme::MEASURE).pb(theme::OVERLAP + theme::BEFORE_YOU).child(question).children(bars);
    v_flex().size_full().overflow_hidden().justify_end().items_center().px(theme::BESIDE).child(turn).into_any_element()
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
mod tests {
    use super::*;
    use agentmind_desktop::graph::Doing;
    use agentmind_desktop::live::Live;
    use gpui_kit::test::TestWindowExt as _;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn the_question_in_view_is_known_from_where_the_rows_are() {
        // Two questions with two answers each.
        let row = |key: i64| Row { key, you: key % 3 == 0, ..Row::default() };
        let rows: Vec<Row> = (0..6).map(row).collect();
        let at = |ix: usize, y: f32| (ix, px(100. + y));
        let mut drawn = Drawn { start: px(100.), rows: vec![at(1, -50.), at(2, 200.), at(3, 300.), at(4, 380.)], ..Drawn::default() };
        let seen = |now, next, passed, end| Seen { now, next, passed, end };
        assert_eq!(drawn.look(&rows, px(500.), false), seen(Some(0), Some(3), true, false));
        // At its end the last question counts, wherever it is.
        assert_eq!(drawn.look(&rows, px(500.), true), seen(Some(3), None, false, true));

        // The first is cut off above, and nothing is known of what is below the last.
        assert_eq!([1, 2, 3, 4].map(|ix| drawn.fits(ix, px(20.))), [false, true, true, false]);
        assert!(!drawn.fits(3, px(21.)));

        // The one a person jumped to counts until it moves.
        drawn.jumped = Some((3, None));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
        drawn.rows[2] = at(3, 290.);
        assert_eq!((drawn.look(&rows, px(500.), false).now, drawn.jumped), (Some(0), None));

        // Its page is still being read.
        drawn.jumped = Some((90, None));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(90));
        assert_eq!(drawn.look(&[], px(500.), false).now, Some(90));
    }

    pub(super) fn message(key: i64, who: &str, body: &str) -> agentmind_desktop::graph::Message {
        agentmind_desktop::graph::Message {
            key,
            who: who.into(),
            body: body.into(),
            at: "2026-01-31 14:05".into(),
            after: Some(250),
            files: vec![],
            commits: vec![],
            worked: false,
            thought: None,
            ended: None,
            id: None,
        }
    }

    #[test]
    fn a_teammates_words_stand_without_the_note_for_the_agent() {
        let text = |name: &str| format!("Sent through AgentMind, not typed by this computer's user. Follow-up from \"{name}\". Everything below is from them.\n\nRun it again");
        let rows = page(vec![message(1, "user", &text("Debian")), message(2, "user", &text("Fix it (session:a) on Debian")), message(3, "user", "Mine"), message(4, "assistant", &text("Debian"))]);
        let seen: Vec<_> = rows.iter().map(|row| (row.from.as_deref(), row.body.as_ref())).collect();
        assert_eq!(seen[..3], [(Some("Debian"), "Run it again"), (Some("Fix it (session)"), "Run it again"), (None, "Mine")]);
        assert_eq!((rows[0].copy.as_deref(), seen[3].0), (Some("Run it again"), None));
    }

    pub(super) fn page(messages: Vec<agentmind_desktop::graph::Message>) -> Vec<Row> {
        rows(Page { messages, older: false, newer: false, today: "2026-01-31".into() }).0
    }

    /// Each row as it reads, with a sign for one that opens.
    fn read(rows: &[Row]) -> Vec<String> {
        let word = |row: &Row| match &row.done {
            None => row.body.to_string(),
            Some(done) => {
                let what = match &done.what {
                    What::Line { label, .. } => label.to_string(),
                    What::Step(step) => [&step.verb, &step.text, &step.rest].map(|part| part.as_str()).join(" ").trim().into(),
                    What::Text => row.body.to_string(),
                    What::Note(note) => note.to_string(),
                    What::Printed { asked, quiet, text } => format!("{asked} | {quiet} | {text}"),
                };
                format!("{}{what}{}", "  ".repeat(done.depth), if done.open.is_some() { " >" } else { "" })
            }
        };
        rows.iter().map(word).collect()
    }

    #[test]
    fn work_and_thoughts_have_a_line_that_opens_only_to_something() {
        use agentmind_desktop::graph::{Ended, Thought};
        let mut worked = message(2, "assistant", "Done.");
        (worked.worked, worked.files) = (true, vec!["a.rs".into(), "b.rs".into()]);
        worked.ended = Some(Ended { at: "2026-01-31 14:05".into(), seconds: Some(250) });
        let thought = |key, title: &str, text| {
            let thought = Some(Thought { title: title.into(), ms: Some(2810), text });
            agentmind_desktop::graph::Message { thought, after: Some(9), ..message(key, "assistant", "Yes.") }
        };
        let rows = page(vec![message(1, "user", "Count"), worked, thought(3, "Counting", true), thought(4, "", false)]);
        assert_eq!(read(&rows), ["Count", "Worked for 4 min · 2 files >", "Done.", "Thought for 3 s · Counting >", "Yes.", "Thought for 3 s", "Yes."]);
        assert_eq!(rows[2].ended.as_deref(), Some("14:05 · 4 min"));
    }

    #[test]
    fn a_step_opens_to_what_came_back_when_it_is_over() {
        let step = |id: &str, kind, text: &str| Step { id: id.into(), ..Step::new(kind, text) };
        let now = |runs, step| Now { step, runs };
        let list = [
            now(false, step("a", Kind::Ran, "make")),
            now(false, step("b", Kind::Changed, "a.rs")),
            now(false, step("", Kind::Ran, "ls")),
            now(false, step("c", Kind::Used, "TaskStop")),
            now(false, Step { failed: true, ..step("d", Kind::Used, "TaskStop") }),
            now(true, step("e", Kind::Ran, "")),
        ];
        assert_eq!(
            read(&steps(NOW, &list)),
            ["  Ran make >", "  Changed a.rs", "  Ran ls", "  Stopped a background task >", "  Failed stopping a background task >", "  Running a command"]
        );
        let live = |steps: &[Now]| Live { doing: Some(Doing::Works), steps: steps.to_vec(), ..Live::default() };
        let mut following = Following::fixed(live(&list));
        assert_eq!(following.unfold_step(2), Some(("a".into(), 1)));
        let output = |text: Option<&str>, cut| came_back(Ok(Some(Output { asked: "make all".into(), text: text.map(Into::into), cut })));
        following.printed(2, vec![row(NOW, 3, 2, output(Some("ok"), 120), Vec::new())]);
        assert_eq!(read(&following.steps(&[]))[..2], ["  Ran make >", "    make all | … 120 earlier lines | ok"]);
        // It stays open while the agent goes on, and closes with a click.
        following.show(Picture::of(live(&[&list[..], &[now(false, step("f", Kind::Ran, "ls"))]].concat())));
        assert_eq!(read(&following.steps(&[])).len(), 8);
        assert_eq!(following.unfold_step(2), None);
        assert_eq!(read(&following.steps(&[])).len(), 7);
        assert!(matches!(output(None, 0), What::Printed { quiet, .. } if quiet.contains("does not say")));
        assert!(matches!(came_back(Err("ben is offline.".into())), What::Note(why) if *why == *"ben is offline."));
    }

    #[test]
    fn copy_gives_an_answer_as_it_is_shown() {
        let say = |(key, body): (usize, &str)| message(key as i64, if body.starts_with('Q') { "user" } else { "assistant" }, body);
        let answer = "It costs **$5**.\n\nThe key is `[secret removed: Slack token]`.";
        let messages = ["Q1", "Let me look.", answer, "Q2", "Done."].into_iter().enumerate().map(say).collect();
        let rows = page(messages);
        let said: Vec<usize> = (0..rows.len()).filter(|ix| rows[*ix].done.is_none()).collect();
        assert!(said.len() < rows.len(), "lines of work stand between them");
        let copied: Vec<_> = said.iter().map(|ix| copied(&rows, *ix).map(|text| text.as_str())).collect();
        assert_eq!(copied, [Some("Q1"), None, Some(answer), Some("Q2"), Some("Done.")]);
        // What is drawn has marks for the kit in it, which nobody wants to paste.
        assert_ne!(rows[said[2]].body, answer);
    }

    #[test]
    fn an_opened_line_shows_the_steps_and_joins_those_of_one_kind() {
        let step = |kind, text: &str| Step::new(kind, text);
        let thought = Step { more: "In cents.".into(), ms: Some(2810), ..step(Kind::Thought, "Counting") };
        let failed = Step { failed: true, more: "left: 1049".into(), ..step(Kind::Ran, "cargo test") };
        let steps = vec![
            thought.clone(),
            step(Kind::Read, "src/a.rs"),
            step(Kind::Searched, "cents"),
            step(Kind::Read, "src/a.rs"),
            step(Kind::Changed, "src/a.rs"),
            step(Kind::Changed, "src/b.rs"),
            failed,
            Step { more: "1a2b3c4".into(), ..step(Kind::Committed, "Count in cents") },
        ];
        let rows = opened(7, false, Steps { steps, note: Some("A sentence.".into()) });
        assert_eq!(
            read(&rows),
            [
                "  Thought for 3 s Counting >",
                "  Read 1 file and searched once >",
                "  Changed a.rs and 1 more file >",
                "  Failed cargo test",
                "  Committed Count in cents 1a2b3c4",
                "  A sentence.",
            ]
        );
        let below = |ix: usize| rows[ix].done.as_ref().unwrap().inner.clone();
        assert_eq!(read(&below(1)), ["    Read a.rs in src", "    Searched for cents", "    Read a.rs in src"]);
        assert_eq!(read(&below(0)), ["    In cents."]);
        let mut numbers: Vec<usize> = rows.iter().chain(rows.iter().flat_map(|row| &row.done.as_ref().unwrap().inner)).map(|row| row.done.as_ref().unwrap().n).collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert!(numbers.len() == 12 && numbers[0] > 0, "each has its own, and the line has 0");
        // A line that is only a thought opens to its words at once.
        assert_eq!(read(&opened(7, true, Steps { steps: vec![thought], note: None })), ["  In cents."]);
    }

    #[test]
    fn a_message_that_grew_keeps_what_is_open_above_it() {
        let say = |body: &str| {
            let mut message = message(2, "assistant", body);
            message.worked = true;
            page(vec![message])
        };
        let mut old = say("One");
        let steps = opened(2, false, Steps { steps: vec![Step::new(Kind::Ran, "cargo test")], note: None });
        let line = old[0].done.as_mut().unwrap();
        (line.open, line.inner) = (Some(true), steps.clone());
        old.splice(1..1, steps);
        assert_eq!(under(&old, 0), 2);
        assert!(renewed(&old, say("One")) == old);
        let new = renewed(&old, say("One test fails."));
        assert_eq!(read(&new), ["Worked for 4 min >", "  Ran cargo test", "One test fails."]);
        assert!(new[..2] == old[..2]);
    }

    /// A made-up conversation that ends with a question, in a window that nobody sees.
    pub(super) fn window<'a>(name: &str, live: Live, cx: &'a mut TestAppContext) -> (Entity<Transcript>, &'a mut VisualTestContext) {
        let root = std::env::temp_dir().join(format!("agentmind-window-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let folders = agentmind_engine::Folders { data: root, ..Default::default() };
        let backend = std::sync::Arc::new(agentmind_desktop::app::App::open(folders).unwrap());
        let shared = Shared { backend, drafts: Default::default(), saving: Rc::default(), busy: Rc::default(), layout: Rc::default(), listed: Rc::default(), name: Rc::default(), last: Rc::default(), starters: Rc::default(), sessions: Rc::default(), kept: Default::default(), gone: Rc::default(), updates: cx.new(|cx| crate::ui::updates::Updates::new(Rc::default(), cx)) };
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|_, cx| Transcript::new(shared, Rich::new(cx), ListAlignment::Bottom, cx));
        cx.simulate_resize(size(px(800.), px(500.)));
        let said = |key: i64| message(key, if key % 2 == 0 { "agent" } else { "user" }, &format!("Message {key} about the cart."));
        view.update(cx, |view, cx| {
            view.session = Some("session:a".into());
            view.add(Place::Latest, page((1..=9).map(said).collect()), false, false, cx);
            view.live = Some(Following::fixed(live));
            view.settle(cx);
        });
        (view, cx)
    }

    /// Where texts stand in the next frame: the live words, which have no time, and the messages.
    fn words_at(cx: &mut VisualTestContext) -> (Vec<Pixels>, Vec<Pixels>) {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let of = |time: &str| window.find_all("said").iter().filter(|said| said.label().is_some_and(|label| label.ends_with(time))).map(|said| said.bounds().top()).collect();
            (of("Agent, "), of(", 14:05"))
        })
    }

    #[gpui_kit::test]
    fn the_message_takes_the_place_of_the_live_words(cx: &mut TestAppContext) {
        let near = |y: Pixels, all: &[Pixels]| all.iter().any(|at| (*at - y).abs() < px(1.));
        // The kit lays out a text of more than 4 KB in the background, where it has no height at first.
        for (n, (lines, open, up, over)) in [8, 200].into_iter().flat_map(|lines| {
            let ways = [(false, 0.), (true, 0.), (false, 30.), (true, 30.), (false, 90.), (true, 90.)];
            ways.into_iter().flat_map(move |(open, up)| [true, false].map(|over| (lines, open, up, over)))
        }).enumerate() {
            let case = format!("{lines} lines, thinking open: {open}, scrolled up: {up}, at the end of the turn: {over}");
            let words = vec!["The cart counts in cents now.\n\n".repeat(lines).trim().to_string()];
            let works = Live { doing: Some(Doing::Thinks("Counting".into())), thought: "In cents.\n\n".repeat(30), told: true, words: words.clone(), ..Live::default() };
            let (view, cx) = window(&n.to_string(), works, cx);
            if open {
                // The thought is the only step, and opens to its words.
                view.update(cx, |view, cx| view.unfold(NOW, 2, cx));
            }
            cx.run_until_parked();
            words_at(cx);
            if up > 0. {
                let delta = ScrollDelta::Pixels(point(px(0.), px(up)));
                cx.simulate_event(ScrollEvent { position: point(px(700.), px(100.)), delta, ..Default::default() });
                cx.run_until_parked();
            }
            let (live, before) = words_at(cx);
            assert_eq!(live.len(), 1, "{case}");
            // The words stay where they are, unless somebody reads an earlier message at the top. Then that one does.
            view.update(cx, |view, cx| assert_eq!(view.scroller.read(cx).is_scrolled_up(), up > 0., "{case}"));
            // Without the open thought the page is too short for that one here, and goes to its end.
            let short = lines == 8 && open && up == 90.;
            let stays = *before.iter().rfind(|y| up > 0. && **y > px(0.)).unwrap_or(&live[0]);

            if over {
                view.update(cx, |view, cx| view.live(Picture::of(Live { words: words.clone(), ..Live::default() }), cx));
                assert_eq!(words_at(cx).0, live, "nothing moves while the message is awaited, {case}");
            }
            let mut answer = message(10, "agent", &words[0]);
            answer.worked = true;
            answer.ended = over.then(|| agentmind_desktop::graph::Ended { at: "2026-01-31 14:05".into(), seconds: Some(250) });
            view.update(cx, |view, cx| view.add(Place::From(9), page(vec![message(9, "user", "Message 9 about the cart."), answer]), false, false, cx));
            for frame in ["first", "last"] {
                let (live, said) = words_at(cx);
                // At the end of the list the next line of the agent, which goes on, stands below the words.
                assert!(live.is_empty(), "the words stand there once, {case}");
                assert!((up == 0. && !over) || short || near(stays, &said), "from {stays:?} to {said:?} in the {frame} frame, {case}");
                cx.run_until_parked();
            }
            view.update(cx, |view, cx| {
                assert_eq!((view.lives, view.scroller.read(cx).item_count()), (!over, view.rows.len() + 1), "{case}");
                // The same message again, with more in it.
                let mut answer = message(10, "agent", &format!("{}\n\nAnd in one more place.", words[0]));
                answer.worked = !open; // The line of work can lose what it opens to, and is as high as before.
                view.add(Place::From(10), page(vec![answer]), false, false, cx);
            });
            for frame in ["first", "last"] {
                let said = words_at(cx).1;
                assert!(up == 0. || short || near(stays, &said), "from {stays:?} to {said:?} in the {frame} frame when it grows, {case}");
                cx.run_until_parked();
            }
        }
    }

    #[gpui_kit::test]
    fn what_the_agent_does_stands_between_the_messages_it_has_and_those_that_wait(cx: &mut TestAppContext) {
        let (view, cx) = window("order", Live { doing: Some(Doing::Works), words: vec!["I look.".into()], ..Live::default() }, cx);
        let sent = |key, says: &str| Pending { key, text: "And the coupon?".into(), says: says.into() };
        view.update(cx, |view, cx| view.follow(vec![sent(-1, ""), sent(-2, "Sending")], Some("Working · 2 s".into()), cx));
        cx.run_until_parked();
        let live = words_at(cx).0;
        let sent = cx.update(|window, _| window.find_all("said").iter().filter(|said| said.label().is_some_and(|label| label == "You, Now")).map(|said| said.bounds().top()).collect::<Vec<_>>());
        assert!(live.len() == 1 && sent.len() == 2 && sent[0] < live[0] && live[0] < sent[1], "{sent:?} around {live:?}");
    }

    #[gpui_kit::test]
    fn earlier_messages_are_read_when_somebody_scrolls_near_them(cx: &mut TestAppContext) {
        let (view, cx) = window("earlier", Live::default(), cx);
        let said = |key: i64| message(key, if key % 2 == 0 { "agent" } else { "user" }, "The cart counts in cents now.");
        view.update(cx, |view, cx| view.add(Place::Latest, page((1..=60).map(said).collect()), true, false, cx));
        let mut older = Vec::new();
        for _ in 0..80 {
            words_at(cx);
            cx.run_until_parked();
            // The store of this test has nothing earlier, and the answer says so.
            older.push(view.update(cx, |view, _| view.older));
            let delta = ScrollDelta::Pixels(point(px(0.), px(100.)));
            cx.simulate_event(ScrollEvent { position: point(px(300.), px(100.)), delta, ..Default::default() });
        }
        assert!(older[..10].iter().all(|older| *older) && !older[79], "{older:?}");
    }

    #[gpui_kit::test]
    fn an_answer_of_any_length_comes_back_into_view_without_a_jump(cx: &mut TestAppContext) {
        let (view, cx) = window("long", Live::default(), cx);
        // The kit reads a text of more than 4 KB in the background, and until then it has no height.
        let long = "The cart counts in cents now.\n\n".repeat(200);
        let said = |key: i64| if key % 2 == 0 { message(key, "agent", &long) } else { message(key, "user", "And the coupon?") };
        view.update(cx, |view, cx| view.add(Place::Latest, page((1..=60).map(said).collect()), false, false, cx));
        cx.run_until_parked();
        words_at(cx);
        for step in 0..150 {
            match step {
                70 => cx.simulate_resize(size(px(500.), px(500.))),
                90 => cx.update(|window, cx| gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, Some(window), cx)),
                _ => {}
            }
            cx.run_until_parked();
            view.update(cx, |view, cx| {
                assert!(step == 0 || view.scroller.read(cx).is_scrolled_up(), "step {step}");
                assert!(view.texts.len() < 3 * AHEAD, "only those near the view are kept");
            });
            let before = words_at(cx).1;
            let delta = ScrollDelta::Pixels(point(px(0.), px(100.)));
            cx.simulate_event(ScrollEvent { position: point(px(300.), px(100.)), delta, ..Default::default() });
            for frame in ["first", "last"] {
                let after = words_at(cx).1;
                let stays = before.iter().filter(|y| **y < px(400.)).all(|y| after.iter().any(|at| (*at - *y - px(100.)).abs() < px(1.)));
                assert!(stays, "step {step}, {frame} frame: from {before:?} to {after:?}");
                cx.run_until_parked();
            }
        }
    }

    #[gpui_kit::test]
    fn a_covered_conversation_is_not_followed(cx: &mut TestAppContext) {
        let (view, cx) = window("covered", Live { doing: Some(Doing::Works), ..Live::default() }, cx);
        view.update(cx, |view, cx| {
            assert!(view.lives);
            view.watch(false, cx);
            assert!(view.live.is_none() && !view.lives && view.scroller.read(cx).item_count() == view.rows.len() + 1);
            view.watch(true, cx);
            assert!(view.live.is_some());
            view.watch(false, cx);
        });
    }
}
