//! The composer: the box where a person writes to an agent. The follow-ups that wait or were not delivered stand on a
//! tray behind its top edge, so the box itself is only for writing.

mod asking;
mod choice;
pub mod chooser;
mod drawn;
mod looks;
pub mod other;
mod permission;
mod pieces;
mod queue;
mod send;

use asking::Asking;
pub use asking::Unsent;
use chooser::{Chooser, Target};
use drawn::{NAMES, add_on};
pub use pieces::{field, known, problem, quiet_line, refused, send_button, shelf, tipped, writing};
use pieces::{hint, outside, small_button};
use queue::Lift;

use super::in_context::InContext;
use super::popup::Opener;
use super::{Shared, now};
use agentmind_desktop::app::{Allowance, Followup, Model, Modes, Reply, Usage};
use agentmind_desktop::drafts::{Look, Pending};
use agentmind_desktop::graph::{Agent, Paused, Permission, Session};
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::settings::change_add_on;
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub enum Did {
    /// A text left the box, so the conversation goes to its end.
    Left,
    /// The queue changed, or this window knows too little about it.
    Sent,
    Read,
    /// The work goes on in this session, with another agent.
    Moved(String),
    /// The person wants to see what stands in the context window.
    Asked,
    /// The person answers in a terminal, which this command opens there.
    Attached(String),
    /// The person wants the worktree of the session back.
    Restore,
    /// The person wants another account to go on, with the id that `Login` has.
    OtherAccount(Option<String>),
}

pub struct Composer {
    shared: Shared,
    session: Option<Arc<Session>>,
    /// All that wait or failed, as they were last read, and what `Drafts::newest` said before.
    all: Vec<Followup>,
    known: i64,
    /// Those on the tray.
    queue: Vec<Followup>,
    /// What the session used so far, for the ring beside the send button.
    pub usage: Option<Usage>,
    /// What stands in its context window, for the card of that ring.
    pub inside: Option<Entity<InContext>>,
    /// What is left of the subscription that the session uses.
    pub left: Option<Allowance>,
    /// The local date, to leave it out of today's times.
    today: String,
    unfolded: Vec<i64>,
    scroll: ScrollHandle,
    /// By the id of the follow-up, to know which one the keyboard is in, also after a move.
    rows: HashMap<i64, FocusHandle>,
    reached: Option<i64>,
    /// Where each row stands on the screen, for dragging, and what a screen reader hears after a move.
    places: Vec<Bounds<Pixels>>,
    said: SharedString,
    input: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    /// The models that this session can go on with, or why it keeps its own. None until its agent has said it.
    models: Option<Reply<Vec<Model>>>,
    asking: Task<()>,
    opener: Entity<Opener>,
    others: Vec<(Agent, Reply<Vec<Model>>)>,
    asking_other: Task<()>,
    pub seen: bool,
    /// The mode of this session, and those that it can go on with. None until its agent has said it.
    modes: Option<Modes>,
    asking_modes: Task<()>,
    mode_opener: Entity<Opener>,
    lift: Option<Lift>,
    /// The sessions with a follow-up that is being changed, moved or removed.
    busy: Vec<String>,
    /// The follow-up whose button began that. 0 is Continue, which is for all, and -1 is none.
    pressed: i64,
    checking: Task<()>,
    /// The turn that runs, when it can be stopped from here, and the one that the person stopped a moment ago: the session
    /// says it from then on.
    turn: Option<String>,
    /// Since when it has none. None while it has one.
    nameless: Option<Instant>,
    /// Looks again when it should have one.
    naming: Task<()>,
    stopping: Option<String>,
    /// The page saw the turn end, also while the session still counts as working.
    ended: bool,
    /// What the agent asks, and the question that the person has just answered.
    permission: Option<Permission>,
    answering: Option<String>,
    /// The engine says that this answer is on its way.
    answered: bool,
    /// How far the text of what it asks is scrolled.
    asked: ScrollHandle,
    /// The same when it asks in words, with what the person has said so far.
    asking_words: Option<Entity<Asking>>,
    /// Holds the follow-up that is being edited, and those behind it.
    holding: Task<()>,
    /// The keyboard brought the cursor here, so the box shows that it has it. After a click the caret is enough.
    ringed: bool,
    focused: bool,
    /// The box has no room for words beside the names.
    narrow: bool,
    /// The add-on of Claude Code is being added, which every open session of it waits for.
    adding: bool,
    _watch: Subscription,
}

impl EventEmitter<Did> for Composer {}

impl Composer {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Write a follow-up").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &input, window, cx));
        let watch = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(session) = &this.session {
                    let (text, mut drafts) = (this.chooser.read(cx).whole(cx), this.shared.drafts());
                    match drafts.edits.get_mut(&session.id) {
                        Some(edit) => edit.now = text,
                        None => drafts.write(&session.id, text),
                    }
                }
                this.shared.save_drafts(cx);
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.send(false, window, cx),
            _ => {}
        });
        Self {
            shared,
            session: None,
            all: Vec::new(),
            known: 0,
            queue: Vec::new(),
            usage: None,
            inside: None,
            left: None,
            today: String::new(),
            unfolded: Vec::new(),
            scroll: ScrollHandle::new(),
            rows: HashMap::new(),
            reached: None,
            places: Vec::new(),
            said: SharedString::default(),
            input,
            chooser,
            models: None,
            asking: Task::ready(()),
            opener: cx.new(Opener::new),
            others: Vec::new(),
            asking_other: Task::ready(()),
            seen: false,
            modes: None,
            asking_modes: Task::ready(()),
            mode_opener: cx.new(Opener::new),
            lift: None,
            busy: Vec::new(),
            pressed: -1,
            checking: Task::ready(()),
            turn: None,
            nameless: Some(Instant::now()),
            naming: Task::ready(()),
            stopping: None,
            ended: false,
            permission: None,
            answering: None,
            answered: false,
            asked: ScrollHandle::new(),
            asking_words: None,
            holding: Task::ready(()),
            ringed: false,
            focused: false,
            narrow: false,
            adding: false,
            _watch: watch,
        }
    }

    pub fn show(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let other = self.session.as_ref().is_none_or(|s| s.id != session.id);
        // What can be chosen depends on whether it is open.
        let failed = matches!(self.models, Some(Err(_)));
        let ask = other
            || self.session.as_ref().is_some_and(|s| {
                s.is_closed() != session.is_closed()
                    || failed && (s.state != session.state || s.needs_app != session.needs_app)
                    || keeper::can(s, Turn::Open).choose != keeper::can(&session, Turn::Open).choose
            });
        // A person can change the mode where the session runs, and its transcript shows that with the next turn.
        let moved = other || self.session.as_ref().is_some_and(|s| s.state != session.state);
        self.chooser.update(cx, |chooser, cx| chooser.aim(Some(Target::session(&session)), window, cx));
        if self.session.as_ref().is_some_and(|s| s.computer != session.computer) {
            self.others.clear(); // An agent can offer other models there.
        }
        let out = |session: &Session| matches!(session.paused, Some(Paused::Credit { .. }));
        let ran_out = out(&session) && (other || !self.session.as_ref().is_some_and(|session| out(session)));
        self.session = Some(session);
        if ran_out {
            self.ask_accounts(cx);
        }
        if other {
            self.all = Vec::new();
            self.queue = Vec::new();
            self.unfolded = Vec::new();
            self.lift = None;
            (self.usage, self.left) = (None, None);
            self.scroll = ScrollHandle::new();
            // The person can be writing while another agent goes on with the session.
            self.refill(window, cx);
            self.hold(cx);
            (self.models, self.modes) = (None, None);
            // What the session before is still asked for is not for this one.
            (self.asking, self.asking_modes) = (Task::ready(()), Task::ready(()));
        }
        if ask {
            self.ask_models(cx);
            self.ask_other(cx);
        }
        if moved {
            // A turn that has just begun is named a moment later.
            self.look_for_turn(cx);
            self.ask_modes(cx);
        }
        cx.notify();
    }

    /// Which other account has something left can have changed since somebody asked.
    fn ask_accounts(&self, cx: &mut Context<Self>) {
        if self.session.as_ref().is_none_or(|session| self.shared.other_accounts(session).is_empty()) {
            return;
        }
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            if cx.background_spawn(async move { backend.ask_limits() }).await {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    /// Which turn runs, as the live line has it, and whether that saw the last one end.
    pub fn works(&mut self, turn: Option<String>, ended: bool, cx: &mut Context<Self>) {
        if self.ended != ended {
            self.ended = ended;
            cx.notify();
        }
        if self.turn != turn {
            self.turn = turn;
            self.look_for_turn(cx);
        }
    }

    fn look_for_turn(&mut self, cx: &mut Context<Self>) {
        self.nameless = self.turn.is_none().then(Instant::now);
        self.naming = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NAMES).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        cx.notify();
    }

    /// Ends the turn that runs, and nothing after it.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some((id, turn)) = self.id().zip(self.turn.clone()) else { return };
        self.stopping = Some(turn.clone());
        let shared = self.shared.clone();
        shared.drafts().forgive(&id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let backend = shared.backend.clone();
            let session = id.clone();
            let name = turn.clone();
            // The session itself says how that ends.
            let _ = cx.background_spawn(async move { backend.stop_turn(&session, &name) }).await;
            let _ = this.update(cx, |this, cx| {
                this.stopping.take_if(|stopping| *stopping == turn);
                cx.notify();
            });
        })
        .detach();
    }

    fn id(&self) -> Option<String> {
        self.session.as_ref().map(|s| s.id.clone())
    }

    /// Reads the queue again while something is in it or on its way. A follow-up can be taken and sent without any other
    /// trace in the session, and then its row must not stay.
    pub fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let known = self.shared.drafts().newest(&id);
        if self.all.is_empty() && known == 0 {
            return;
        }
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.checking = cx.spawn_in(window, async move |this, cx| {
            let Ok(detail) = cx.background_spawn(async move { backend.detail(&asked) }).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.id().as_ref() == Some(&id) {
                    this.show_queue(detail.queue, known, &detail.today, window, cx);
                    cx.emit(Did::Read);
                }
            });
        });
    }

    /// `known` is what `Drafts::newest` said before the queue was read.
    pub fn show_queue(
        &mut self,
        queue: Vec<Followup>,
        known: i64,
        today: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.all = queue;
        self.known = known;
        self.today = today.into();
        let late = self.id().is_some_and(|id| self.shared.drafts().overtaken(&id, &self.all));
        if late {
            self.hold(cx);
            self.fill(window, cx);
        }
        cx.notify();
    }

    /// Puts each follow-up where it stands now, and returns those for the conversation. `asked` are the person's messages
    /// there.
    pub fn arrange(&mut self, asked: Option<&[(i64, Arc<str>)]>, cx: &mut Context<Self>) -> Vec<Pending> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        let picks = self.shared.backend.picks(&session.id);
        if picks.is_some_and(|picks| self.shared.drafts().follow(&session.id, picks)) {
            // The session can be in another mode when a chosen one is gone.
            self.ask_modes(cx);
            cx.notify();
        }
        let look =
            Look { session: &session, queue: &self.all, known: self.known, asked, today: &self.today, now: now() };
        let (tray, pending) = self.shared.drafts().look(&look);
        self.shared.share_picks();
        if tray != self.queue {
            // A new one is seen at once. Otherwise the first stays in view, because it goes out next.
            if !self.queue.is_empty() && tray.len() > self.queue.len() {
                self.scroll.scroll_to_item(tray.len() - 1);
            }
            self.queue = tray;
            cx.notify();
        }
        pending
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let text = {
            let drafts = self.shared.drafts();
            drafts.edits.get(&id).map_or_else(|| drafts.text(&id).to_string(), |edit| edit.now.clone())
        };
        let (content, end) = self.chooser.update(cx, |chooser, cx| chooser.show(&text, cx));
        self.input.update(cx, |input, cx| {
            input.set_value(content, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    /// The same when a text came back before what the person writes now. The caret stays where it was in the words.
    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (before, caret) = (self.input.read(cx).value(), self.input.read(cx).selected_range());
        self.fill(window, cx);
        self.input.update(cx, |input, cx| {
            let now = input.value();
            if now.ends_with(before.as_ref()) {
                let more = now.len() - before.len();
                input.set_selected_range(caret.start + more..caret.end + more, cx);
            }
        });
    }

    /// Whether the box takes text, and so should have the cursor.
    pub fn open(&self) -> bool {
        let starts = self.session.as_ref().is_some_and(|s| self.shared.drafts().starting(&s.id).is_some());
        self.edited().is_some()
            || starts
            || self.other().is_some()
            || self.session.as_ref().is_some_and(|s| words::sending(s).is_ok())
    }

    /// The page around the box, where files can be dropped too.
    pub fn takes_files(&self, page: Div) -> Div {
        chooser::page(&self.chooser, self.open(), page)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn add(&mut self, change: AddOn, cx: &mut Context<Self>) {
        let Some(id) = self.session.as_ref().map(|session| add_on(session.as_ref())) else { return };
        self.adding = true;
        self.shared.drafts().forgive(&id);
        cx.notify();
        let shared = self.shared.clone();
        cx.spawn(async move |this, cx| {
            let backend = shared.backend.clone();
            if let Err(why) = cx.background_spawn(async move { change_add_on(&backend, change) }).await {
                shared.drafts().trouble(&id, words::plainly(&why));
            }
            let _ = this.update(cx, |this, cx| {
                this.adding = false;
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
