//! The composer: the box where a person writes to an agent. The follow-ups that wait or were not delivered stand on a
//! tray behind its top edge, so the box itself is only for writing. `shelf`, `field`, `writing`,
//! `problem`, `refused`, `known`, `send_button` and the `chooser` are shared with the New task page.

mod choice;
pub mod chooser;
mod looks;
mod other;
mod permission;
mod pieces;
mod queue;
mod send;

use choice::mode_rows;
use chooser::{Chooser, Target};
use other::rows;
pub use pieces::{field, known, problem, refused, send_button, shelf, tipped, writing};
use pieces::{hint, outline, outside, ring, small_button};
use queue::Lift;

use super::in_context::InContext;
use super::model_menu;
use super::popup::{Opener, Opens};
use super::parts::{self, Tone};
use super::{SendNow, Shared, StopEditing, folder, icons, now, picker, session_menu};
use crate::theme;
use agentmind_desktop::app::{Allowance, Followup, Model, Modes, Reply, Usage};
use agentmind_desktop::drafts::{Look, Pending};
use agentmind_desktop::graph::{Agent, Permission, Session, State};
use agentmind_desktop::settings::change_add_on;
use agentmind_desktop::task::Picked;
use agentmind_desktop::words::{self, AddOn, Step};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// How long a turn has to end after a stop. One that still runs then can be stopped again.
const STOPS: Duration = Duration::from_secs(10);

/// What the page of the session has to know.
pub enum Did {
    /// A text left the box, so the conversation goes to its end.
    Left,
    /// The queue changed, or this window knows too little about it.
    Sent,
    /// The queue was read again.
    Read,
    /// The work goes on in this session, with another agent.
    Moved(String),
    /// The person wants to see what stands in the context window.
    Asked,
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
    /// The follow-ups in the queue that show all of their text.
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
    /// The models of the other agents, as far as they said them.
    others: Vec<(Agent, Reply<Vec<Model>>)>,
    asking_other: Task<()>,
    /// The session whose text starts another agent now.
    starting: Option<(String, Agent)>,
    /// The mode of this session, and those that it can go on with. None until its agent has said it.
    modes: Option<Modes>,
    asking_modes: Task<()>,
    mode_opener: Entity<Opener>,
    /// The follow-up that is being dragged to another place.
    lift: Option<Lift>,
    /// The sessions with a follow-up that is being changed, moved or removed.
    busy: Vec<String>,
    /// The follow-up whose button began that. 0 is Continue, which is for all, and -1 is none.
    pressed: i64,
    checking: Task<()>,
    /// The turn that runs, when it can be stopped from here, and the one that the person stops.
    turn: Option<String>,
    stopping: Option<String>,
    /// What the agent asks, and the question that the person has just answered.
    permission: Option<Permission>,
    answering: Option<String>,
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
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Write a follow-up").submit_on_enter(true));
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
            starting: None,
            modes: None,
            asking_modes: Task::ready(()),
            mode_opener: cx.new(Opener::new),
            lift: None,
            busy: Vec::new(),
            pressed: -1,
            checking: Task::ready(()),
            turn: None,
            stopping: None,
            permission: None,
            answering: None,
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
        let ask = other || self.session.as_ref().is_some_and(|s| (s.state == State::Finished) != (session.state == State::Finished) || failed && (s.state != session.state || s.needs_app != session.needs_app));
        // A person can change the mode where the session runs, and its transcript shows that with the next turn.
        let moved = other || self.session.as_ref().is_some_and(|s| s.state != session.state);
        self.chooser.update(cx, |chooser, cx| chooser.aim(Some(Target::session(&session)), window, cx));
        self.session = Some(session);
        if other {
            (self.all, self.queue, self.unfolded, self.lift) = (Vec::new(), Vec::new(), Vec::new(), None);
            (self.usage, self.left) = (None, None);
            self.scroll = ScrollHandle::new();
            self.fill(window, cx);
            self.hold(cx);
            (self.models, self.modes) = (None, None);
        }
        if ask {
            self.ask_models(cx);
            self.ask_other(cx);
        }
        if moved {
            self.ask_modes(cx);
        }
        cx.notify();
    }

    /// Which turn runs, as the live line has it.
    pub fn works(&mut self, turn: Option<String>, cx: &mut Context<Self>) {
        if self.turn != turn {
            self.turn = turn;
            cx.notify();
        }
    }

    /// Ends the turn that runs, and nothing after it.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some((id, turn)) = self.id().zip(self.turn.clone()) else { return };
        self.stopping = Some(turn.clone());
        let shared = self.shared.clone();
        shared.drafts().forgive(&id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (backend, session, name) = (shared.backend.clone(), id.clone(), turn.clone());
            match cx.background_spawn(async move { backend.stop_turn(&session, &name) }).await {
                Ok(()) => cx.background_executor().timer(STOPS).await,
                Err(why) => shared.drafts().trouble(&id, format!("It still works. {}", words::plainly(&why))),
            }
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
    pub fn show_queue(&mut self, queue: Vec<Followup>, known: i64, today: &str, window: &mut Window, cx: &mut Context<Self>) {
        (self.all, self.known, self.today) = (queue, known, today.into());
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
        let look = Look { session: &session, queue: &self.all, known: self.known, asked, today: &self.today, now: now() };
        let (tray, pending) = self.shared.drafts().look(&look);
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

    /// Puts the text of this session into the box: the follow-up that is being changed, or else the draft.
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
        let starts = self.starting.as_ref().map(|(id, _)| id) == self.session.as_ref().map(|s| &s.id);
        self.edited().is_some() || !starts && (self.other().is_some() || self.session.as_ref().is_some_and(|s| words::sending(s).is_ok()))
    }

    /// The page around the box, where files can be dropped too.
    pub fn takes_files(&self, page: Div) -> Div {
        chooser::page(&self.chooser, self.open(), page)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Adds the add-on to Claude Code, or switches it on.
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

    /// The button for the one thing that can be done about what the line says.
    fn step_button(&self, step: Step, session: &Session, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = session.folder.clone().filter(|_| session.computer.is_none());
        Some(match step {
            Step::Continue => parts::starts(small_button("go-on", "Continue", cx), IconName::Play, self.runs(0)).disabled(self.is_busy() && !self.runs(0)).on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))).into_any_element(),
            Step::AddOn(change) => {
                parts::starts(small_button("add-on", change.name(), cx), if change == AddOn::Remove { IconName::Close } else { IconName::Plus }, self.adding).on_click(cx.listener(move |this, _, _, cx| this.add(change, cx))).into_any_element()
            }
            Step::OpenIn => {
                let path = path?;
                Opens::new("open-in", "Open in", &cx.entity(), move |_, _| session_menu::places(&path), small_button("open-in", "Open in", cx)).into_any_element()
            }
            Step::OpenCode => {
                let path = path.filter(|_| folder::has_code())?;
                small_button("open-code", "Open VS Code", cx).on_click(move |_, window, cx| folder::open_in_code(path.clone(), window, cx)).into_any_element()
            }
        })
    }
}

/// Where the drafts keep why the add-on could not be added. It is old once something else is missing, or nothing.
fn add_on(session: &Session) -> String {
    format!("{} {}", session.id, session.blocked.as_deref().unwrap_or_default())
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.clone() else { return div().into_any_element() };
        let mode = self.mode().or_else(|| self.modes.as_ref()?.now.clone());
        // The mode says what the session may do, also when the person has just chosen another.
        let session = if mode.is_some() && session.rights.is_some() { Arc::new(Session { rights: None, ..(*session).clone() }) } else { session };
        let (sentence, takes) = match words::sending(&session) {
            Ok(hint) => (hint, true),
            Err(why) => (Some(why), false),
        };
        let (editing, open) = (self.edited().is_some(), self.open());
        let starting = self.starting.as_ref().filter(|(id, _)| *id == session.id).map(|(_, agent)| format!("Starting {}", words::agent(Some(*agent)).unwrap_or_default()));
        let other = self.other().filter(|_| !editing);
        // What the present agent waits for or cannot do does not matter to the next one.
        let (sentence, takes) = match &starting {
            Some(starting) => (Some(starting.clone()), false),
            None if other.is_some() => (None, true),
            None => (sentence, takes),
        };
        let held = words::held(&session, &self.queue, &self.today);
        // Nothing is said twice.
        let notice = words::notice(&session).filter(|_| other.is_none() && starting.is_none()).filter(|notice| notice.step.is_some() || held.is_none());
        // The answers stand above the box.
        let notice = notice.filter(|_| !self.permission.as_ref().is_some_and(|asked| asked.open));
        let trouble = {
            let drafts = self.shared.drafts();
            drafts.problem(&session.id).or_else(|| drafts.problem(&add_on(&session))).cloned()
        };
        let question = self.question(&session, window, cx);
        let (tray, add) = (self.tray(question, held, trouble, window, cx), chooser::add_button(&self.chooser, open, cx));
        let focused = self.input.focus_handle(cx).is_focused(window);
        if focused != self.focused {
            (self.focused, self.ringed) = (focused, focused && window.last_input_was_keyboard());
        }
        let (empty, note) = (self.chooser.read(cx).whole(cx).trim().is_empty(), self.chooser.read(cx).note());
        let stopping = self.turn.is_some() && self.stopping == self.turn;
        // A few words in the line below the text, all of it for the pointer, and what can be done about it.
        let line = match notice {
            _ if note.is_some() => note.clone().map(|note| (note.to_string(), note.to_string(), None)),
            _ if stopping => Some(("Stopping".to_string(), "Stopping".to_string(), None)),
            _ if editing => Some(("Editing a waiting follow-up".to_string(), "It is not sent while you edit it. Enter saves the change. Escape leaves the follow-up as it was.".to_string(), None)),
            Some(notice) => Some((notice.short, notice.whole, notice.step)),
            // Where the reason would stand is a text that was typed before.
            None => sentence.clone().filter(|_| !takes && !empty).map(|why| (words::brief(&why), why, None)),
        };
        let step = line.as_ref().and_then(|(.., step)| *step).and_then(|step| self.step_button(step, &session, cx));
        let theme = cx.theme();
        // Who receives the text, and on which computer when it is not this one.
        let chip = || h_flex().min_w_0().gap(px(6.));
        let named = |id: &'static str, whole: SharedString, long: usize| {
            div().id(id).min_w_0().truncate().child(whole.clone()).when(whole.chars().count() > long, |d| outside(d, whole))
        };
        let computer = words::computer(&session).map(|name| {
            let name = named("computer", name.to_string().into(), 20).max_w(theme::COMPUTER);
            // Where there is no room for all, this name gives way first, then that of the model, and the line after them last.
            chip().flex_shrink(1000.).child(icons::computer(false).with_size(theme::SMALL_ICON).flex_none()).child(name)
        });
        let picked = self.picked();
        let some = matches!(&self.models, Some(Ok(models)) if open && !models.is_empty()) || !self.others().is_empty();
        let doer = match &self.models {
            _ if some && !editing && starting.is_none() => {
                let (agent, own) = (other.as_ref().map(|(agent, _)| *agent), || picked.unwrap_or_else(|| Picked { effort: session.effort.clone(), ..Picked::default() }));
                let shown = other.as_ref().map_or_else(own, |(_, picked)| picked.clone());
                let name = shown.model.map(|model| model.name).or_else(|| session.model.clone().filter(|_| agent.is_none()));
                // Without a model the agent decides.
                let name = name.as_deref().map(words::model).or(words::agent(agent.or(session.agent))).unwrap_or("Model").to_string();
                let effort = shown.effort.as_deref().map(words::effort);
                let label = format!("Model: {name}{}", effort.as_ref().map(|effort| format!(", effort: {effort}")).unwrap_or_default());
                let words = model_menu::label(name, effort, cx);
                let button = picker::button("Model", icons::agent(agent.or(session.agent)), words, false, true, self.opener.read(cx).is_open(), false, cx).accessibility_label(label);
                Some(div().min_w_0().flex_shrink(30.).ml(-theme::CLOSE).child(Opens::new("model", "Model", &cx.entity(), rows, button).opener(&self.opener).anchor(Anchor::BottomLeft).aside()).into_any_element())
            }
            models => {
                let shown = picked.map_or_else(|| session.clone(), |picked| Arc::new(Session { model: picked.model.map(|model| model.name), effort: picked.effort, ..(*session).clone() }));
                // Nobody knows the agent of some sessions of a teammate.
                Some(words::doer(&shown)).filter(|doer| !doer.is_empty()).map(|doer| {
                    let why = models.as_ref().filter(|_| open && !editing).and_then(|models| models.as_ref().err());
                    // The name is said again only where the box cuts it.
                    let cut = doer.chars().count() > 30;
                    let whole = [cut.then(|| doer.clone()), why.map(|why| words::plainly(why))].into_iter().flatten().collect::<Vec<_>>().join(". ");
                    let more = !whole.is_empty();
                    let doer = div().id("doer").min_w_0().truncate().child(doer).when(more, |d| outside(d, whole.into()));
                    chip().flex_shrink(30.).child(icons::agent(session.agent).with_size(theme::MARK).flex_none()).child(doer).into_any_element()
                })
            }
        };
        let can = open && !editing && other.is_none() && self.modes.as_ref().is_some_and(|modes| !modes.all.is_empty());
        let mode = (other.is_none() && (can || mode.is_some())).then(|| {
            let (id, name) = mode.map_or((None, "Mode".to_string()), |mode| (Some(mode.id), mode.name));
            if can {
                return model_menu::mode_button(&self.mode_opener, &cx.entity(), mode_rows, id.as_deref(), name, self.narrow, false, cx).into_any_element();
            }
            let whole = SharedString::from(format!("Mode: {name}"));
            let words = div().min_w_0().truncate().child(name);
            let quiet = chip().id("mode").flex_none().max_w(theme::COMPUTER).text_size(theme::SMALL).text_color(theme.muted_foreground).role(Role::Status).aria_label(whole.clone());
            let quiet = quiet.child(icons::mode(id.as_deref()).with_size(theme::SMALL_ICON).flex_none());
            if self.narrow { outside(quiet, whole).into_any_element() } else { quiet.child(words).into_any_element() }
        });
        let line = line.map(|(short, whole, _)| {
            let words = match self.narrow && note.is_none() {
                // Cut words would say less than none.
                true => {
                    let dot = div().flex_none().child(parts::sign(Tone::Calm, cx));
                    outside(dot.id("known").role(Role::Status).aria_label(whole.clone()), whole.into()).into_any_element()
                }
                false => known(short, whole).into_any_element(),
            };
            h_flex().min_w_0().gap(theme::CLOSE).child(words).children(step)
        });
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            // The icon of the model's button stands where that of the words does, and its left edge is not cut off.
            .ml(-theme::CLOSE)
            .pl(theme::CLOSE)
            .gap(theme::APART)
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
            // Nobody knows the agent of some sessions of a teammate.
            .children(doer)
            .children(computer)
            .children(line);
        // Whoever comes here with a screen reader hears at once what the line below says.
        let label = match &sentence {
            _ if editing => "Edit the waiting follow-up".to_string(),
            Some(sentence) => format!("Follow-up. {sentence}"),
            None => "Follow-up".to_string(),
        };
        let text = if open || !empty {
            writing(&self.input, &self.chooser, open).aria_label(label).readonly(!open).into_any_element()
        } else {
            // Nobody can write here now, so the reason stands where one would write.
            let why = div().id("closed").min_h(theme::CLOSED).px(theme::ROW_SIDE).py(theme::TIGHT);
            why.text_size(theme::READING).line_height(relative(theme::READING_LINES)).text_color(theme.muted_foreground).children(sentence.map(|why| known(words::brief(&why), why))).into_any_element()
        };
        let (adding, stops) = (self.chooser.read(cx).adding(), self.turn.is_some() && empty && !editing);
        // It works, and nobody can stop it from here.
        let kept = !stops && empty && open && !editing && other.is_none() && (session.state == State::Working || session.needs_you.is_some());
        let sends: SharedString = match &other {
            _ if stops => "Stop the agent".into(),
            _ if kept => words::stop_there(&session).into(),
            _ if editing => "Save the follow-up".into(),
            Some((agent, _)) => format!("Go on with {}", words::agent(Some(*agent)).unwrap_or_default()).into(),
            None => "Send the follow-up".into(),
        };
        let send = send_button(sends.clone(), if stops { !stopping } else { open && !empty && !adding }, cx)
            .when(editing, |b| b.icon(IconName::Check))
            .when(stops || kept, |b| b.icon(Icon::empty().path("stop.svg")))
            .on_click(cx.listener(move |this, _, window, cx| if stops { this.stop(cx) } else { this.send(false, window, cx) }));
        let cancel = editing.then(|| small_button("stop-editing", "Cancel", cx).on_click(cx.listener(|this, _, window, cx| this.stop_editing(window, cx))));
        let field = chooser::boxed(&self.chooser, open, field(self.ringed, cx), cx)
            .children(chooser::pictures_row(&self.chooser, open, window, cx))
            .child(text)
            .child(h_flex().w_full().pt(theme::ROW_SIDE).gap(theme::CLOSE).child(add).child(receiver).children(self.usage.as_ref().map(|usage| ring(usage, &session, self.inside.as_ref(), self.left.as_ref(), cx.listener(|_, _, _, cx| cx.emit(Did::Asked)), cx))).children(cancel).children(mode).child(tipped(sends, send)));
        let (joins, this) = (session.joinable && !editing, cx.entity());
        let field = field.on_prepaint(move |bounds, _, cx| {
            let narrow = bounds.size.width < theme::NARROW_BOX;
            // Later, because a page is drawn at this moment.
            if this.read(cx).narrow != narrow {
                let this = this.clone();
                cx.defer(move |cx| this.update(cx, |this, cx| {
                    this.narrow = narrow;
                    cx.notify();
                }));
            }
        });
        let both = v_flex()
            .key_context("Prompt")
            .when(joins, |d| d.on_action(cx.listener(|this, _: &SendNow, window, cx| this.send(true, window, cx))))
            .w_full()
            .max_w(theme::MEASURE)
            .on_prepaint(|bounds, window, cx| parts::keep_clear(Some(bounds), window, cx))
            .children(tray)
            .child(chooser::with_list(&self.chooser, field));
        div()
            .when(editing, |d| d.key_context("Editing").on_action(cx.listener(|this, _: &StopEditing, window, cx| this.stop_editing(window, cx))))
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .mt(-theme::OVERLAP)
            .px(theme::BESIDE)
            .pb(theme::APART)
            .child(both)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
