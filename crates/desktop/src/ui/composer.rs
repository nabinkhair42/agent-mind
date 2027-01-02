//! The box where a person writes to an agent. What waits or was not delivered stands on a tray behind its top edge.

mod aside;
mod asking;
mod blocked;
mod choice;
pub mod chooser;
mod drawn;
mod looks;
pub mod other;
mod permission;
mod pieces;
mod question;
mod queue;
mod send;
mod wish;

pub use asking::Unsent;
use chooser::{Chooser, Target};
use drawn::{NAMES, add_on};
use other::Switch;
pub use pieces::{field, known, problem, quiet_line, refused, send_button, shelf, small_button, tipped, writing};
use pieces::{hint, outside};
pub use question::{Around, Question, Went};
use queue::Lift;
pub use queue::refusal;
pub use send::allow_once;

use super::in_context::InContext;
use super::popup::Opener;
use super::small::Small;
use super::{Shared, now};
use agentmind_desktop::app::Choice;
use agentmind_desktop::app::{Allowance, Followup, Model, Modes, Reply, Stopped, Usage};
use agentmind_desktop::drafts::{Another, Asked, Known, Look, Mentioned, Named, Next, Pending};
use agentmind_desktop::graph::{Agent, Blocked, Paused, Permission, Session};
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::mention;
use agentmind_desktop::settings::change_add_on;
use agentmind_desktop::words::{self, AddOn};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Begins the sentence when "Stop and send" could not stop the turn.
const NOT_STOPPED: &str = "It waits, because the turn could not be stopped.";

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
    /// The person wants to sign in to an agent, which the page Providers of the settings does.
    SignIn,
    /// The person wants the worktree of the session back.
    Restore,
    /// The folder of the session is gone, and the person puts it away.
    Archive,
    /// The id that `Login` has.
    OtherAccount(Option<String>),
    /// The person asks this beside the session, and names these. Empty when they only want to see that tab.
    Aside(String, Vec<Mentioned>),
}

/// Set when texts came back into the drafts after a restart, see `Shared::come_back`. Each open box shows them at once.
pub struct CameBack;

impl Global for CameBack {}

pub struct Composer {
    shared: Shared,
    session: Option<Arc<Session>>,
    /// All that wait or failed, as they were last read, and what `Drafts::newest` said before.
    all: Vec<Followup>,
    sent: Vec<i64>,
    known: Known,
    queue: Vec<Followup>,
    small: Entity<Small>,
    pub usage: Option<Usage>,
    /// Another agent went on in this session a moment ago, and its record does not say yet with what.
    came: bool,
    /// The chosen agent is asked whether it can start.
    looks: bool,
    /// What stands in its context window, for the card of that ring.
    pub inside: Option<Entity<InContext>>,
    pub left: Option<Allowance>,
    today: String,
    unfolded: Vec<i64>,
    scroll: ScrollHandle,
    /// By the id of the follow-up.
    rows: HashMap<i64, FocusHandle>,
    reached: Option<i64>,
    /// Where each row stands on the screen, for dragging, and what a screen reader hears after a move.
    places: Vec<Bounds<Pixels>>,
    said: SharedString,
    input: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    /// None until its agent has said it. The error says why the session keeps its own.
    models: Option<Reply<Vec<Model>>>,
    asking: Task<()>,
    opener: Entity<Opener>,
    /// By agent and account.
    others: Vec<(Agent, Option<String>, Reply<Vec<Model>>)>,
    /// Those that were chosen before, with their model and mode, for when the person comes back to one.
    were: HashMap<(&'static str, Option<String>), Another>,
    asking_other: Task<()>,
    /// The chosen account goes on without the person's own instructions.
    lacks: bool,
    /// Another account goes on with the session itself, see `App::goes_whole`.
    whole: bool,
    pub seen: bool,
    /// None until its agent has said it.
    modes: Option<Modes>,
    /// The session is asked to take the mode that the person has just chosen.
    switching: bool,
    asking_modes: Task<()>,
    /// How far the record was when the modes were asked for again: its time, and the person's last message.
    record: (i64, Option<i64>),
    mode_opener: Entity<Opener>,
    lift: Option<Lift>,
    /// The sessions with a follow-up that is being changed, moved or removed.
    busy: Vec<String>,
    /// The follow-up whose button began that. 0 is Continue, which is for all, and -1 is none.
    pressed: i64,
    checking: Task<()>,
    /// The turn that runs, when it can be stopped from here. `stopping` is the one that the person just stopped.
    turn: Option<String>,
    /// Since when it has none. None while it has one.
    nameless: Option<Instant>,
    naming: Task<()>,
    stopping: Option<String>,
    /// After "Switch now": who goes on with the session by itself once its turn has stopped, and what the stop said.
    goes_on_as: Option<Switch>,
    /// Looks again once the record has had its moment to say that a stopped turn was cut off.
    after_stop: Task<()>,
    /// The page saw the turn end, also while the session still counts as working.
    ended: bool,
    question: Entity<Question>,
    holding: Task<()>,
    /// The keyboard brought the cursor here. After a click the caret is enough.
    ringed: bool,
    focused: bool,
    narrow: bool,
    /// The add-on of Claude Code.
    adding: bool,
    /// When the program of a session was last asked to be ready.
    readied: Option<(String, Instant)>,
    /// A key of Enter is held down now, so that it sends nothing from an empty box.
    enter_held: bool,
    /// When an Enter put a message on the tray: the next one within half a second is a double press.
    left_at: Option<Instant>,
    /// The empty box says "Enter again to send it now".
    again: bool,
    _watch: [Subscription; 5],
}

impl EventEmitter<Did> for Composer {}
impl EventEmitter<crate::ui::OpenSkill> for Composer {}

impl Composer {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Write a follow-up").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &input, window, cx));
        let watch = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(session) = &this.session {
                    this.shared.drafts().reworded(&session.id, &this.chooser.read(cx).whole(cx));
                }
                let typed = this.chooser.update(cx, |chooser, cx| chooser.typed(cx));
                // The program of the session is of no use to another agent that gets the next message.
                let own = this.other().is_none();
                if let Some((session, text)) = this.session.as_ref().zip(typed) {
                    let mut drafts = this.shared.drafts();
                    match drafts.edits.get_mut(&session.id) {
                        Some(edit) => edit.now = text,
                        None => {
                            // While the person writes, so that a long text or an old draft has its program at Enter.
                            let due = this.readied.as_ref().is_none_or(|(id, at)| {
                                *id != session.id || at.elapsed() > std::time::Duration::from_secs(60)
                            });
                            if due && own && !text.is_empty() && drafts.starting(&session.id).is_none() {
                                this.readied = Some((session.id.clone(), Instant::now()));
                                let (backend, id) = (this.shared.backend.clone(), session.id.clone());
                                cx.background_spawn(async move { backend.ready(&id) }).detach();
                            }
                            drafts.write(&session.id, text);
                        }
                    }
                }
                this.shared.save_drafts(cx);
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.pressed_enter(window, cx),
            _ => {}
        });
        // The person may come back from a terminal, where they signed in or installed it.
        let back = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.seen && this.cannot().is_some() {
                this.ask_other(cx);
            }
        });
        let skill = cx.subscribe(&chooser, |_, _, open: &crate::ui::OpenSkill, cx| cx.emit(open.clone()));
        let came_back = cx.observe_global_in::<CameBack>(window, |this, window, cx| this.refill(window, cx));
        let question = cx.new(|_| Question::new(shared.clone()));
        let went = cx.subscribe_in(&question, window, |this, _, went: &Went, window, cx| match went {
            Went::AllowOnce(text) => this.allow_once(text.clone(), window, cx),
            Went::GaveBack => this.focus(window, cx),
            Went::Answered(_) => {}
        });
        let small = cx.new(|_| Small::new(shared.backend.clone()));
        cx.observe(&small, |_, _, cx| cx.notify()).detach();
        Self {
            shared,
            session: None,
            all: Vec::new(),
            sent: Vec::new(),
            known: Known::default(),
            queue: Vec::new(),
            small,
            usage: None,
            came: false,
            looks: false,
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
            were: HashMap::new(),
            asking_other: Task::ready(()),
            lacks: false,
            whole: true,
            seen: false,
            modes: None,
            asking_modes: Task::ready(()),
            record: (0, None),
            mode_opener: cx.new(Opener::new),
            lift: None,
            busy: Vec::new(),
            pressed: -1,
            checking: Task::ready(()),
            turn: None,
            enter_held: false,
            left_at: None,
            again: false,
            nameless: Some(Instant::now()),
            naming: Task::ready(()),
            stopping: None,
            goes_on_as: None,
            after_stop: Task::ready(()),
            ended: false,
            question,
            holding: Task::ready(()),
            ringed: false,
            focused: false,
            narrow: false,
            switching: false,
            adding: false,
            readied: None,
            _watch: [watch, back, skill, came_back, went],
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
                    || s.comes() != session.comes()
            });
        // A person can change the mode where the session runs, and its transcript shows that with the next turn.
        let moved =
            other || self.session.as_ref().is_some_and(|s| s.state != session.state || s.comes() != session.comes());
        self.chooser.update(cx, |chooser, cx| chooser.aim(Some(Target::session(&session)), window, cx));
        if self.session.as_ref().is_some_and(|s| s.computer != session.computer) {
            self.others.clear(); // An agent can offer other models there.
        }
        let out = |session: &Session| matches!(session.paused, Some(Paused::Credit { .. }));
        let ran_out = out(&session) && (other || !self.session.as_ref().is_some_and(|session| out(session)));
        self.question.update(cx, |question, _| question.of(&session));
        self.session = Some(session);
        if ran_out {
            self.ask_accounts(cx);
        }
        if other {
            self.were.clear();
            self.all = Vec::new();
            self.queue = Vec::new();
            self.read_small(cx);
            self.unfolded = Vec::new();
            self.lift = None;
            (self.usage, self.left) = (None, None);
            self.came = self.session.as_ref().is_some_and(|new| {
                new.model.as_ref().is_none_or(String::is_empty) && self.shared.drafts().came(&new.id).is_some()
            });
            self.scroll = ScrollHandle::new();
            // The person can be writing while another agent goes on with the session.
            self.refill(window, cx);
            self.hold(cx);
            (self.models, self.modes, self.switching) = (None, None, false);
            // What the session before is still asked for is not for this one.
            (self.asking, self.asking_modes) = (Task::ready(()), Task::ready(()));
        }
        if other {
            self.goes_on_as = None;
        }
        self.switched(window, cx);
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
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.in_vscode || self.shared.other_accounts(session).is_empty())
        {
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

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, turn)) = self.id().zip(self.turn.clone()) else { return };
        self.stopping = Some(turn.clone());
        let shared = self.shared.clone();
        shared.drafts().forgive(&id);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let backend = shared.backend.clone();
            let session = id.clone();
            let name = turn.clone();
            // The session itself says how that ends.
            let said = cx.background_spawn(async move { backend.stop_turn(&session, &name) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.stopping.take_if(|stopping| *stopping == turn);
                // Then nothing goes first: the row waits on in its place.
                if let Err(why) = &said
                    && this.sends_first().is_some()
                {
                    this.goes_on_as = None;
                    this.shared.drafts().trouble(&id, format!("{NOT_STOPPED} {}", words::plainly(why)));
                }
                // A stop that failed cut nothing off, and the turn goes on to its end.
                this.stopped(said.unwrap_or(Stopped::Over), window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn id(&self) -> Option<String> {
        self.session.as_ref().map(|s| s.id.clone())
    }

    /// A follow-up can be taken and sent without any other trace in the session, and then its row must not stay.
    pub fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let known = self.shared.drafts().known(&id);
        if self.all.is_empty() && known.newest == 0 {
            return;
        }
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.checking = cx.spawn_in(window, async move |this, cx| {
            let Ok(detail) = cx.background_spawn(async move { backend.detail(&asked) }).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.id().as_ref() == Some(&id) {
                    this.show_queue((detail.queue, detail.sent), known, &detail.today, window, cx);
                    cx.emit(Did::Read);
                }
            });
        });
    }

    /// `known` is what `Drafts::known` said before the queue was read.
    pub fn show_queue(
        &mut self,
        (queue, sent): (Vec<Followup>, Vec<i64>),
        known: Known,
        today: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.all = queue;
        (self.sent, self.known) = (sent, known);
        self.today = today.into();
        let late = self.id().is_some_and(|id| self.shared.drafts().overtaken(&id, &self.all));
        if late {
            self.hold(cx);
            self.fill(window, cx);
        }
        cx.notify();
    }

    /// Returns those for the conversation. `asked` are the person's messages there.
    pub fn arrange(&mut self, asked: Option<&[Asked]>, cx: &mut Context<Self>) -> Vec<Pending> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        let picks = self.shared.backend.picks(&session.id);
        if picks.is_some_and(|picks| self.shared.drafts().follow(&session.id, picks)) {
            // The session can be in another mode when a chosen one is gone.
            self.ask_modes(cx);
            cx.notify();
        }
        let look = Look {
            session: &session,
            queue: &self.all,
            sent: &self.sent,
            known: self.known,
            asked,
            today: &self.today,
            now: now(),
        };
        let (tray, mut pending) = self.shared.drafts().look(&look);
        pending.iter_mut().for_each(|p| p.local = self.shared.local(p.at));
        // Words of an agent are in no queue of the person, so the way out stands in their own line, in the words that
        // their row on the tray used to have (issue 118).
        for waits in pending.iter_mut().filter_map(|p| p.waits.as_mut()) {
            let Some(row) = self.all.iter().find(|q| q.id == waits.id) else { continue };
            waits.says = match &row.failed {
                Some(why) => self.refusal(why),
                None => self.seen().map_or_else(String::new, |session| words::waits(row, &session, &self.today)),
            };
        }
        self.shared.share_picks();
        // The mode is asked for when the session begins to work, and some agents write it down only seconds later. A turn
        // on somebody else's words ends what the person chose in the one before, perhaps with no rest in between.
        let record = (session.at, asked.and_then(|asked| Some(asked.last()?.0)));
        let chosen = session.works() && self.mode().is_some();
        if (chosen || self.shared.drafts().turned(&session.id).is_some()) && self.record != record {
            self.record = record;
            self.ask_modes(cx);
        }
        if self.shared.drafts().in_doubt(&session.id, &self.all) {
            cx.emit(Did::Sent);
        }
        if tray != self.queue {
            // A new one is seen at once. Otherwise the first stays in view, because it goes out next.
            if !self.queue.is_empty() && tray.len() > self.queue.len() {
                self.scroll.scroll_to_item(tray.len() - 1);
            }
            self.queue = tray;
            self.read_small(cx);
            cx.notify();
        }
        pending
    }

    fn read_small(&self, cx: &mut Context<Self>) {
        self.small.update(cx, |small, cx| small.show(self.queue.iter().map(|followup| &*followup.text), cx));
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

    /// A path that the person chose in the window goes into the box as the chip after `@`. Nothing is sent.
    pub fn name_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let name = mention::mention(path);
        self.shared.drafts().named.insert(name.clone(), Named::File(path.into()));
        self.shared.drafts().add_beside(&id, &name);
        self.refill(window, cx);
        self.shared.save_drafts(cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Whether the box takes text.
    pub fn open(&self) -> bool {
        let starts = self.session.as_ref().is_some_and(|s| self.shared.drafts().starting(&s.id).is_some());
        self.edited().is_some()
            || starts
            || self.other().is_some()
            || self.session.as_ref().is_some_and(|s| words::sending(s).is_ok())
    }

    pub fn takes_files(&self, page: Div) -> Div {
        chooser::page(&self.chooser, self.open(), page)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn asks(&mut self, permission: Option<Permission>, answering: bool, cx: &mut Context<Self>) {
        self.question.update(cx, |question, cx| question.asks(permission, answering, cx));
    }

    pub fn blocks(&mut self, blocked: Option<Blocked>, cx: &mut Context<Self>) {
        self.question.update(cx, |question, cx| question.blocks(blocked, cx));
    }

    /// What the agent's check stopped goes as a follow-up. What stands in the box stays there.
    fn allow_once(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let written = self.shared.drafts().text(&id).to_string();
        let next = Next { text, named: Vec::new(), now: false, choice: Choice::default() };
        self.leave(id.clone(), next, window, cx);
        self.shared.drafts().write(&id, written);
        self.fill(window, cx);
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
