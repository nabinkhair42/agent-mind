mod actions;
mod done;
mod drawn;
mod open;
mod prose;
mod read;
mod rows;
mod suggested;
pub mod todos;

use actions::Editing;
pub use actions::{AskAbout, Edited};
use drawn::{message, shape, tail};
pub use prose::prose;
use read::{READ_AT, Ready};
pub use rows::{Done, NOT_BACK_YET, NOT_YET, Row, Shown, What, row, steps};
use rows::{goes_on, shown, told};
pub use suggested::facts;

use super::files::{PictureRead, Spot};
use super::links::Rich;
use super::live::{Following, Picture};
use super::runs::Block;
use super::session_menu::Asked;
use super::talks::{ShowTalk, Talks};
use super::{OpenSession, Shared, parts};
use crate::{changes_view, theme};
use agentmind_desktop::app::sender;
use agentmind_desktop::drafts::{LONGER, Pending, plain};
use agentmind_desktop::graph::{Blocked, Permission, Place, Session, State};
use agentmind_desktop::marks::Seen;
use agentmind_desktop::pictures::{noted, pastes, split};
use agentmind_desktop::{mention, words};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{ActiveTheme as _, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// Older messages are read when this many are left above the view, and as many texts are kept ready on both sides of
/// it.
const AHEAD: usize = 12;
const ENDS: Pixels = px(28.);
/// In seconds. A message that goes out at once stands in the conversation by then.
const AT_ONCE: i64 = 5;
/// In seconds, the longest start that the page waits for.
const LONGEST: i64 = 10 * 60;
/// The key of the steps that the agent does now. No message has it.
pub const NOW: i64 = i64::MIN;

pub struct OpenFile(pub String);

/// Another question came into view.
pub struct Moved;

pub struct ShowBackground;

/// What the person chose in the line of a message that another agent session sent. Its words are in no queue of theirs,
/// so the way out is in the line itself, with the numbers of the row in the queue (issue 118).
#[derive(Clone, PartialEq, Debug)]
pub enum OfTold {
    Again(i64),
    Remove(i64),
}

/// The person wants to run what stands in a block of code.
pub struct RunBlock(pub Block, pub String);

/// It has the same height with and without a line, so nothing jumps.
#[derive(Default)]
struct Tail {
    /// The messages that the agent's own record does not show yet, and what is said about each. Above one that another
    /// agent begins with stands the line that says so.
    sent: Vec<(Vec<Row>, String)>,
    working: Option<String>,
    /// What goes on in the background while the session rests.
    behind: Option<String>,
}

#[derive(Default)]
struct Drawn {
    left: Pixels,
    start: Pixels,
    end: Pixels,
    rows: Vec<(usize, Pixels)>,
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
        ListOffset { item_ix, offset_in_item: if item_ix == 0 { (above + ENDS).max(px(0.)) } else { above } }
    }

    fn fits(&self, ix: usize, room: Pixels) -> bool {
        let y = |ix: usize| self.rows.iter().find(|(row, _)| *row == ix).map(|(_, y)| *y);
        y(ix).is_some_and(|y| y >= self.start) && y(ix + 1).is_some_and(|y| y + room <= self.end)
    }

    /// How much is scrolled away above. All that matters is whether it is more than the edge that fades.
    fn above(&self) -> Pixels {
        self.rows.iter().find(|(ix, _)| *ix == 0).map_or(Pixels::MAX, |(_, y)| self.start + ENDS - *y)
    }

    fn look(&mut self, rows: &[Row], end: Pixels, at_end: bool) -> Seen {
        self.end = end;
        let line = self.start + (end - self.start) * READ_AT;
        let first =
            if at_end { rows.len() } else { self.rows.iter().rfind(|(_, y)| *y <= line).map_or(0, |(ix, _)| ix + 1) };
        let place = |key: i64| {
            self.rows
                .iter()
                .find(|(ix, _)| rows.get(*ix).is_some_and(|row| row.key == key))
                .map(|(_, y)| *y - self.start)
        };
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
    live: Option<Following>,
    /// `live` has something to show in the last row.
    lives: bool,
    entered: Option<Entered>,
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
    editing: Option<Editing>,
    /// The exchanges of this session. None for a sub-agent.
    pub talks: Option<Entity<Talks>>,
    tasks: suggested::Tasks,
    _watch: [Subscription; 4],
}

impl EventEmitter<OpenFile> for Transcript {}
impl EventEmitter<OpenSession> for Transcript {}
impl EventEmitter<crate::ui::OpenSkill> for Transcript {}
impl EventEmitter<Moved> for Transcript {}
impl EventEmitter<ShowBackground> for Transcript {}
impl EventEmitter<RunBlock> for Transcript {}
impl EventEmitter<Asked> for Transcript {}
impl EventEmitter<Edited> for Transcript {}
impl EventEmitter<AskAbout> for Transcript {}
impl EventEmitter<ShowTalk> for Transcript {}
impl EventEmitter<OfTold> for Transcript {}

/// What the person sent last, for the time of the turn that it begins. An agent can need a while to start, and its stream and its
/// record say later times, each another one.
struct Entered {
    at: i64,
    began: bool,
    turn: Option<String>,
}

/// When the first one on its way left the box. None when something keeps one of them. What another agent sent left no
/// box here and begins no turn of the person, so it is none of them (issue 118).
fn left_at(pending: &[Pending]) -> Option<i64> {
    let free = |p: &&Pending| p.says.is_empty() || p.says == LONGER;
    let own = || pending.iter().filter(|p| p.by.is_none());
    own().map(|p| p.at).min().filter(|_| own().all(|p| free(&p)))
}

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
        let runs = cx.observe(&shared.runs, |_, _, cx| cx.notify());
        Self {
            shared,
            rich,
            session: None,
            agent: "Agent",
            lead: None,
            rows: Rc::default(),
            tail: Rc::default(),
            pending: Vec::new(),
            entered: None,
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
            talks: None,
            tasks: Default::default(),
            _watch: [watch, files, pictures, runs],
        }
    }

    pub fn open(&mut self, session: String, agent: &'static str, message: Option<i64>, cx: &mut Context<Self>) {
        self.live = Some(Following::new(&self.shared, session.clone(), cx));
        self.session = Some(session);
        self.agent = agent;
        self.lives = false;
        self.rows = Rc::default();
        self.answer = None;
        self.again = false;
        (self.older, self.newer) = (false, false);
        self.fixed = None;
        self.editing = None;
        self.tasks = Default::default();
        self.texts.clear();
        self.unfolded.clear();
        (self.tail, self.pending, self.entered) = (Rc::default(), Vec::new(), None);
        *self.drawn.borrow_mut() = Drawn::default();
        // What is on its way stands there before the first page.
        self.scroller.update(cx, |scroller, cx| scroller.reset(1, cx));
        self.read(message.map_or(Place::Latest, Place::Around), cx);
        cx.notify();
    }

    /// Another session goes on with the conversation. What is there stays where it is, and the new messages come below
    /// it.
    pub fn go_on(&mut self, session: String, agent: &'static str, cx: &mut Context<Self>) {
        let last = self.asked().and_then(|_| self.rows.last()).map(|row| row.key);
        let Some(last) = last else { return self.open(session, agent, None, cx) };
        self.live = Some(Following::new(&self.shared, session.clone(), cx));
        (self.session, self.agent) = (Some(session), agent);
        (self.lives, self.again, self.editing) = (false, false, None);
        // Nothing of an earlier session can be edited, or branched from, in the one that goes on.
        Rc::make_mut(&mut self.rows).iter_mut().for_each(|row| row.at = None);
        self.read(Place::After(last), cx);
        cx.notify();
    }

    pub fn open_agent(&mut self, id: String, agent: &'static str, lead: &'static str, cx: &mut Context<Self>) {
        self.open(id, agent, None, cx);
        self.lead = Some(lead);
    }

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

    /// Adds what was said since, and shows the last message as it is now: some agents write it bit by bit, and its turn
    /// may have ended. A reader who is further up is not moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            self.again = true;
        } else if !self.newer {
            self.read(self.rows.last().map_or(Place::Latest, |row| Place::From(row.key)), cx);
        }
    }

    pub fn shared(&self) -> Shared {
        self.shared.clone()
    }

    pub fn session_id(&self) -> Option<String> {
        self.session.clone()
    }

    /// The file and the description of `name` as the session finds it, for the card of the skill. None for a sub-agent.
    pub fn skill_reader(
        &self,
        name: &str,
    ) -> Option<impl FnOnce() -> Result<Option<(String, String)>, String> + use<>> {
        let (backend, session, name) = (self.shared.backend.clone(), self.session.clone()?, name.to_string());
        Some(move || backend.skill_card(&session, &name))
    }

    /// None while the end of the conversation is not loaded.
    pub fn asked(&self) -> Option<Vec<agentmind_desktop::drafts::Asked>> {
        let whole = matches!(self.answer, Some(Ok(()))) && !self.newer;
        whole.then(|| self.rows.iter().filter_map(|row| Some((row.key, row.plain.clone()?, row.row))).collect())
    }

    /// How many of the messages on their way stand above what the agent does now, because that is about them.
    fn taken(&self) -> usize {
        let turn = self.live.as_ref().and_then(Following::turn);
        let of = |sent: &&Pending| turn.map_or(sent.taken, |since| sent.is_of(since));
        self.pending.iter().take_while(of).count()
    }

    /// From Enter on the turn is seen to begin, unless something keeps the message. One that waited first began later.
    fn enter(&mut self, pending: &[Pending], now: i64) {
        let at = left_at(pending).filter(|_| !self.lives);
        let new = |at: &i64| now - at < AT_ONCE && self.entered.as_ref().is_none_or(|known| known.at != *at);
        if let Some(at) = at.filter(new) {
            self.entered = Some(Entered { at, began: false, turn: None });
        }
    }

    /// When the person sent what this turn is about. None for a turn that began otherwise.
    fn counts_from(&mut self, picture: &Picture) -> Option<i64> {
        let entered = self.entered.as_mut()?;
        let another = entered.turn.as_ref().zip(picture.turn.as_ref()).is_some_and(|(was, now)| was != now);
        if entered.began && picture.line.is_none() || another {
            self.entered = None;
            return None;
        }
        // Nothing ran at Enter. Until the record has the message, the engine says the time of the one before.
        let its = entered.began || picture.since.is_none_or(|since| since - entered.at < LONGEST);
        if picture.line.is_none() || !its {
            return None;
        }
        (entered.began, entered.turn) = (true, entered.turn.take().or(picture.turn.clone()));
        Some(entered.at)
    }

    pub fn follow(
        &mut self,
        pending: Vec<Pending>,
        (working, behind): (Option<String>, Option<String>),
        cx: &mut Context<Self>,
    ) {
        self.enter(&pending, crate::ui::now());
        if self.pending == pending && self.tail.working == working && self.tail.behind == behind {
            return;
        }
        let skills = self.shared.backend.skills();
        let row = |p: &Pending| {
            let text = noted(&p.text);
            let (pictures, words) = split(&text);
            let (spoken, pasted) = pastes(words);
            if pictures > 0 {
                self.rich
                    .files
                    .update(cx, |files, cx| files.prepare_pending(p.key, p.text.clone(), &self.shared.backend, cx));
            }
            // As the record will have it, so that nothing changes when it comes.
            let message = Row {
                key: p.key,
                you: true,
                // What another agent session wrote is the same quiet line from the first moment on (issue 118).
                told: p.by.as_deref().and_then(|name| told(name, words, p.waits.clone())),
                from: p.by.as_deref().map(|name| sender(name).into()),
                time: p.local.split_once(' ').map_or("", |(_, time)| time).into(),
                moment: words::moment(&p.local).into(),
                body: shown(&spoken, &skills),
                pictures,
                pastes: pasted,
                copy: Some(mention::sentence(&spoken).to_string().into())
                    .filter(|words: &SharedString| !words.is_empty()),
                plain: Some(plain(words)),
                ..Row::default()
            };
            p.goes_on
                .map(|agent| goes_on(p.key, Some(agent), words::speaker(Some(agent))))
                .into_iter()
                .chain([message])
                .collect()
        };
        let sent = pending.iter().map(row).zip(pending.iter().map(|p| p.says.clone())).collect();
        self.tail = Rc::new(Tail { sent, working, behind });
        self.pending = pending;
        let last = self.rows.len();
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(last..last + 1, cx));
        cx.notify();
    }

    /// The conversation of a session that is not there yet: only the message that begins it, or nothing.
    pub fn before_start(&mut self, sent: Option<Pending>, cx: &mut Context<Self>) {
        if self.scroller.read(cx).item_count() == 0 {
            self.scroller.update(cx, |scroller, cx| scroller.reset(1, cx));
        }
        self.follow(sent.into_iter().collect(), (None, None), cx);
        // The time below it counts.
        cx.notify();
    }

    pub fn show_end(&mut self, cx: &mut Context<Self>) {
        self.drawn.borrow_mut().jumped = None;
        self.latest(cx);
    }

    /// The system on which a block in this row can be run: the agent wrote it to its end, and the session has a terminal.
    fn runs(&self, row: &Row, cx: &App) -> Option<String> {
        let written = |now: &Session| {
            !now.works()
                || self.newer
                || self.rows.last().is_some_and(|last| last.key != row.key)
                || self.shared.runs.read(cx).knows(row.key)
        };
        let said = row.key > 0 && row.done.is_none() && !row.you;
        let now = self.now.as_ref().filter(|now| said && words::no_terminal(now).is_none() && written(now))?;
        match &now.computer {
            None => Some(std::env::consts::OS.into()),
            // While it is away nobody knows when the command would run.
            Some(_) => now.system.clone().filter(|system| !system.is_empty() && now.state != State::Elsewhere),
        }
    }

    fn spot(&self, message: i64, cx: &App) -> Spot {
        let session = self.session.clone().unwrap_or_default();
        self.rich.files.read(cx).spot(&self.shared.backend, session, message)
    }

    /// Moves by so many heights of the page, down when that is more than nothing. It turns the wheel beside the text,
    /// because the list itself goes only to a row, and nobody knows how high those above are.
    pub fn scroll(&self, pages: f32, window: &mut Window, cx: &mut App) {
        let (from, high) = (self.drawn.borrow().start, self.drawn.borrow().end - self.drawn.borrow().start);
        let turn = |position, y| ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), y)),
            ..ScrollEvent::default()
        };
        let beside = point(self.drawn.borrow().left + theme::BESIDE - theme::TIGHT, from + theme::TIGHT);
        // The pointer stays where it is.
        let turns = [turn(beside, -high * pages), turn(window.mouse_position(), px(0.))];
        // Later, because the window is busy with the key.
        window.defer(cx, |window, cx| {
            for turn in turns {
                window.dispatch_event(turn.to_platform_input(), cx);
            }
        });
    }

    pub fn seen(&self) -> Seen {
        self.drawn.borrow().seen
    }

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

    fn measure(&mut self, id: (i64, usize), cx: &mut Context<Self>) {
        // The line of work above a message has the same id.
        let Some(ix) = self.rows.iter().rposition(|row| row.id() == id) else { return };
        if !self.drawn.borrow().rows.iter().any(|(drawn, _)| *drawn == ix) {
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(ix..ix + 1, cx));
        }
        cx.notify();
    }

    /// The turn that runs, when it can be stopped from here.
    pub fn turn(&self) -> Option<String> {
        self.live.as_ref()?.picture.turn.clone()
    }

    /// The agent was seen to end its turn, and has begun no other one.
    pub fn ended(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.ended)
    }

    pub fn permission(&self) -> Option<Permission> {
        self.live.as_ref()?.picture.permission.clone()
    }

    /// Only once the turn is over: until then the agent looks for another way.
    pub fn blocked(&self) -> Option<Blocked> {
        let live = self.live.as_ref().filter(|live| live.turn().is_none())?;
        live.picture.blocked.clone()
    }

    pub fn answering(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.picture.answering)
    }

    pub fn live(&mut self, mut picture: Picture, cx: &mut Context<Self>) {
        picture.since = self.counts_from(&picture).or(picture.since);
        self.live.iter_mut().for_each(|live| live.show(picture.clone()));
        self.look_again(cx);
        self.settle(cx);
        cx.notify();
    }

    pub fn second(&mut self, cx: &mut Context<Self>) {
        // What came within a second of the last look.
        self.look_again(cx);
        let said = rows::said(&self.rows);
        if self.live.as_mut().is_some_and(|live| live.second(&said)) {
            self.settle(cx);
            cx.notify();
        }
    }

    /// Puts other rows below the one at `ix`, which may look different now.
    fn replace(&mut self, ix: usize, range: Range<usize>, new: Vec<Row>, cx: &mut Context<Self>) {
        let count = new.len();
        Rc::make_mut(&mut self.rows).splice(range.clone(), new);
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(ix..ix + 1, cx));
        self.resize(range, count, true, cx);
        cx.notify();
    }

    /// Tells the list that there are other rows in this place. `keep` holds what is on the screen where it is: at its
    /// end the list grows upward, which would take a line away from under the pointer.
    fn resize(&mut self, range: Range<usize>, count: usize, keep: bool, cx: &mut Context<Self>) {
        let drawn = self.drawn.borrow();
        let top = drawn.start + ENDS;
        // A short conversation has free space above it. Then its first row goes to the top.
        let first =
            drawn.rows.iter().rfind(|(_, y)| *y <= top).or(drawn.rows.first()).filter(|_| keep).map(|&(ix, y)| {
                let item_ix = if ix < range.end {
                    ix.min(range.start + count.saturating_sub(1))
                } else {
                    ix - range.len() + count
                };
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
        if !self.newer {
            return self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        }
        self.read(Place::Latest, cx);
    }
}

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
            None if self.tail.sent.is_empty() => {
                return div()
                    .id("opening")
                    .role(Role::Status)
                    .aria_label("Opening the conversation")
                    .size_full()
                    .child(parts::shape("conversation", window, cx, shape))
                    .into_any_element();
            }
            Some(Err(e)) if empty => {
                let retry = parts::starts(parts::normal("retry", "Try again"), Lucide::RefreshCw, self.task.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh(cx);
                        cx.notify();
                    }));
                return changes_view::note(Some("The conversation cannot be read"), e.clone(), cx)
                    .child(retry.mt(theme::CLOSE))
                    .into_any_element();
            }
            Some(Ok(())) if empty && self.tail.sent.is_empty() => {
                return note(
                    if self.lead.is_some() {
                        "This agent has said nothing yet."
                    } else {
                        "Nothing was said in this session yet."
                    }
                    .into(),
                );
            }
            _ => {}
        }
        // The scroller tells only when it leaves or reaches its end. After an error that is soon enough to try again.
        if matches!(self.answer, Some(Ok(()))) {
            self.fill(cx);
        }
        self.now =
            self.shared.sessions.borrow().iter().find(|session| Some(&session.id) == self.session.as_ref()).cloned();
        self.prepare(cx);
        let rows = self.rows.clone();
        let view = cx.entity();
        let agent = self.agent;
        let partial = self.newer;
        // With only a part of the conversation, this is not its end.
        let (lead, end) = (self.lead, if partial { Rc::default() } else { self.tail.clone() });
        // The composer lies over the end of a session's conversation.
        let over = if lead.is_some() { px(0.) } else { theme::OVERLAP };
        let mut now = self.drawn.borrow_mut();
        now.rows.clear();
        now.words = None;
        drop(now);
        let drawn = self.drawn.clone();
        let place = self.drawn.clone();
        let all = self.drawn.clone();
        let seen_rows = self.rows.clone();
        let scroller = self.scroller.clone();
        let up = partial || scroller.read(cx).is_scrolled_up();
        let (above, ground) = (self.drawn.clone(), cx.theme().title_bar);
        let fade = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            // Beside the texts are the marks and the scrollbar.
            let (origin, size) =
                (area.origin + point(theme::BESIDE, px(0.)), area.size - size(theme::BESIDE * 2., over));
            let hidden = (above.borrow().above(), if up { Pixels::MAX } else { px(0.) });
            parts::paint_fades(Bounds::new(origin, size), hidden, ground, px(0.), window);
            if up {
                // Behind the round corners of the prompt box.
                let origin = origin + point(px(0.), size.height);
                window.paint_quad(fill(Bounds::new(origin, gpui_kit::size(size.width, over)), ground));
            }
        };
        let this = cx.entity();
        div()
            .relative()
            .size_full()
            .on_prepaint(move |bounds, _, _| {
                let mut place = place.borrow_mut();
                (place.left, place.start) = (bounds.left(), bounds.top());
            })
            .child(
                MessageScroller::new("conversation", self.scroller.clone(), move |ix, window, cx| match rows.get(ix) {
                    Some(_) => {
                        let drawn = drawn.clone();
                        let row = div()
                            .child(message(&rows, ix, (agent, lead), &view, window, cx))
                            .children(suggested::card(&rows, ix, &view, cx));
                        row.on_prepaint(move |bounds, _, _| drawn.borrow_mut().rows.push((ix, bounds.top())))
                            .into_any_element()
                    }
                    None => tail(&end, &rows, (agent, lead), &view, window, cx),
                })
                .jump_button(false)
                .with_list_style(StyleRefinement::default().px(theme::BESIDE).pt(ENDS).pb(over))
                .with_row_style(StyleRefinement::default().pb(px(0.)))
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
            .child(canvas(|_, _, _| (), fade).absolute().inset_0())
            // Not the kit's own button, which the edge would cover, and which cannot reach an end that is not loaded.
            .when(up, |d| {
                let look = theme::composer(cx.theme());
                d.child(
                    div().absolute().bottom(over + theme::APART).left_0().right_0().flex().justify_center().child(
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
