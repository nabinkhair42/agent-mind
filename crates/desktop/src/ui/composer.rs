//! The composer: the box where a person writes to an agent. The follow-ups that wait or were not delivered stand on a
//! tray behind its top edge, so the box itself is only for writing. `shelf`, `field`, `writing`,
//! `problem`, `known`, `send_button` and the `chooser` are shared with the New task page.

pub mod chooser;
mod looks;
mod queue;

use super::model_menu;
use super::popup::{Opener, Opens, Row};
use super::parts::{self, Tone};
use super::{SendNow, Shared, StopEditing, folder, icons, now, picker, session_menu};
use chooser::{Chooser, Target};
use queue::Lift;
use crate::theme;
use agentmind_desktop::app::{Choice, Followup, Mode, Model, Modes, Reply, Usage, from_computer};
use agentmind_desktop::drafts::{Edit, Look, Pending, Sessions, whole};
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::settings::change_add_on;
use agentmind_desktop::task::{Picked, works_with};
use agentmind_desktop::words::{self, AddOn, Step};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, Size, WindowExt as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// How often a follow-up is held while somebody edits it. It ends by itself after 30 seconds.
const HOLD: Duration = Duration::from_secs(10);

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
            modes: None,
            asking_modes: Task::ready(()),
            mode_opener: cx.new(Opener::new),
            lift: None,
            busy: Vec::new(),
            pressed: -1,
            checking: Task::ready(()),
            turn: None,
            stopping: None,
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
            self.usage = None;
            self.scroll = ScrollHandle::new();
            self.fill(window, cx);
            self.hold(cx);
            (self.models, self.modes) = (None, None);
        }
        if ask {
            self.ask_models(cx);
        }
        if moved {
            self.ask_modes(cx);
        }
        cx.notify();
    }

    fn ask_models(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.asking = cx.spawn(async move |this, cx| {
            let models = cx.background_spawn(async move { backend.session_models(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.models = Some(models);
                cx.notify();
            });
        });
    }

    fn ask_modes(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.asking_modes = cx.spawn(async move |this, cx| {
            // Without an answer nothing is known, and then nothing stands there.
            let modes = cx.background_spawn(async move { backend.session_modes(&asked) }).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.shared.drafts().is_in(&id, modes.now.as_ref());
                this.modes = Some(modes);
                cx.notify();
            });
        });
    }

    /// The mode that the person chose and that the session is not in yet.
    fn mode(&self) -> Option<Mode> {
        self.shared.drafts().mode(&self.session.as_ref()?.id, self.modes.as_ref())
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

    /// The model that the person chose and that the session does not show yet.
    fn picked(&self) -> Option<Picked> {
        self.shared.drafts().chosen(&self.session.as_ref()?.id, self.models.as_ref())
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
        self.edited().is_some() || self.session.as_ref().is_some_and(|s| words::sending(s).is_ok())
    }

    /// The page around the box, where files can be dropped too.
    pub fn takes_files(&self, page: Div) -> Div {
        chooser::page(&self.chooser, self.open(), page)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The follow-up whose text is in the box.
    fn edited(&self) -> Option<i64> {
        self.shared.drafts().edits.get(&self.session.as_ref()?.id).map(|edit| edit.followup)
    }

    /// Nobody may take the follow-up that is being edited, nor one behind it.
    fn hold(&mut self, cx: &mut Context<Self>) {
        let Some((id, followup)) = self.id().zip(self.edited()) else {
            self.holding = Task::ready(());
            return;
        };
        let backend = self.shared.backend.clone();
        self.holding = cx.spawn(async move |_, cx| {
            loop {
                let (backend, id) = (backend.clone(), id.clone());
                // When it cannot be held it can go out meanwhile, and then the box says so.
                let _ = cx.background_spawn(async move { backend.hold_followup(&id, followup, true) }).await;
                cx.background_executor().timer(HOLD).await;
            }
        });
    }

    fn start_editing(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if self.edited() == Some(followup) {
            return self.focus(window, cx);
        }
        let Some(text) = self.queue.iter().find(|f| f.id == followup && f.editable).map(|f| f.text.clone()) else { return };
        {
            let mut drafts = self.shared.drafts();
            if drafts.edits.get(&id).is_some_and(|edit| edit.changed()) {
                drafts.trouble(&id, "Save or cancel your change first.".into());
                return cx.notify();
            }
            let was = drafts.sentence(&text);
            drafts.edits.insert(id.clone(), Edit { followup, whole: text, now: was.clone(), was });
            drafts.forgive(&id);
        }
        self.hold(cx);
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let edit = {
            let mut drafts = self.shared.drafts();
            drafts.forgive(&id);
            drafts.edits.remove(&id)
        };
        if let Some(edit) = edit {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.hold_followup(&id, edit.followup, false) }).detach();
        }
        self.hold(cx);
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Enter. The box is empty at once, also while an earlier text is still on its way to the queue. With `at_once` the text
    /// goes into the running turn.
    fn send(&mut self, at_once: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chooser.read(cx).whole(cx);
        let Some(id) = self.id().filter(|_| self.open() && !text.trim().is_empty() && !self.chooser.read(cx).adding()) else { return };
        let named = self.chooser.read(cx).named(cx);
        let edit = self.shared.drafts().edits.get(&id).cloned();
        if let Some(edit) = edit {
            if text == edit.was {
                return self.stop_editing(window, cx);
            }
            return self.reword(id, Edit { now: text, ..edit }, named, window, cx);
        }
        let choice = Choice { mode: self.mode().map(|mode| mode.id), ..self.picked().unwrap_or_default().choice() };
        let first = self.shared.drafts().leave(&id, text, named, at_once, choice, now());
        self.fill(window, cx);
        self.shared.save_drafts(cx);
        cx.emit(Did::Left);
        cx.notify();
        if first {
            self.bring(id, window, cx);
        }
    }

    /// Brings the texts that left the box to the queue, one after the other. It goes on when this page or the window closes.
    fn bring(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Some((text, named, at_once, choice)) = shared.drafts().next(&id) else { return };
                let (backend, to) = (shared.backend.clone(), id.clone());
                let answer = cx
                    .background_spawn(async move {
                        let whole = whole(&text, &named, |id| backend.mention(id, from_computer(&to).is_none()))?;
                        let queued = backend.send(&to, &whole, &choice)?;
                        // It is safe in the queue now. What cannot go at once waits like any other.
                        let late = if at_once { backend.send_now(&to, queued).err() } else { None };
                        Ok::<_, String>((queued, whole, late))
                    })
                    .await;
                let refused = answer.is_err();
                {
                    let mut drafts = shared.drafts();
                    match answer {
                        Ok((queued, whole, late)) => {
                            drafts.queued(&id, queued, &whole);
                            if let Some(why) = late {
                                drafts.trouble(&id, format!("It waits, because it could not be sent now. {}", words::plainly(&why)));
                            }
                        }
                        Err(why) => drafts.came_back(&id, format!("Your follow-up was not queued. {}", words::plainly(&why))),
                    }
                }
                let _ = cx.update(|_, cx| shared.save_drafts(cx));
                let _ = this.update_in(cx, |this, window, cx| {
                    if refused && this.id().as_ref() == Some(&id) {
                        this.refill(window, cx);
                    }
                    cx.emit(Did::Sent);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Saves the new words of a waiting follow-up. The box goes back to the draft at once, and when they are refused, to them.
    fn reword(&mut self, id: String, edit: Edit, named: Sessions, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.drafts().edits.remove(&id);
        self.hold(cx);
        self.fill(window, cx);
        if let Some(shown) = self.all.iter_mut().find(|f| f.id == edit.followup) {
            shown.text = edit.now.clone();
        }
        cx.emit(Did::Read);
        let (backend, to, new, back) = (self.shared.backend.clone(), id.clone(), edit.now.clone(), edit.clone());
        let ask = move || {
            backend.reword(&to, edit.followup, &edit.whole, &whole(&new, &named, |id| backend.mention(id, from_computer(&to).is_none()))?)?;
            // Without this answer it ends a little later.
            let _ = backend.hold_followup(&to, edit.followup, false);
            Ok(())
        };
        let refused = move |shared: &Shared| {
            let mut drafts = shared.drafts();
            let another = drafts.edits.contains_key(&id);
            if another {
                drafts.give_back(&id, &back.now);
            } else {
                drafts.edits.insert(id, back);
            }
        };
        self.hand_over("Your change was not saved.", window, cx, ask, |_, _, _| {}, refused);
    }

    fn send_again(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("Your follow-up was not queued.", window, cx, move || backend.send_again(&id, followup), |_, _, _| {}, |_| {});
        self.pressed = followup;
    }

    fn send_now(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("It waits, because it could not be sent now.", window, cx, move || backend.send_now(&id, followup), |_, _, _| {}, |_| {});
        self.pressed = followup;
    }

    /// Lets a queue go on that stopped with its agent.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("Your follow-ups still wait.", window, cx, move || backend.go_on(&id), |_, _, _| {}, |_| {});
        self.pressed = 0;
    }

    fn ask_to_remove(&self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let this = this.clone();
            parts::asking_to_lose(alert, "Remove this follow-up?", "Its text and pictures are gone for good.", "Remove", cx).on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.remove(followup, window, cx));
                true
            })
        });
    }

    fn remove(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let (backend, to) = (self.shared.backend.clone(), id.clone());
        let gone = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.shared.drafts().forget(&id, followup);
            if this.id().as_ref() != Some(&id) {
                return;
            }
            this.all.retain(|f| f.id != followup);
            cx.emit(Did::Read);
            // Its button is gone too, so the keyboard goes on from the box.
            if this.open() {
                this.focus(window, cx);
            }
        };
        self.hand_over("The follow-up was not removed.", window, cx, move || backend.remove_followup(&to, followup), gone, |_| {});
    }

    /// The button that was pressed for this follow-up, or for all of them, is at work.
    fn runs(&self, followup: i64) -> bool {
        self.is_busy() && self.pressed == followup
    }

    fn is_busy(&self) -> bool {
        self.session.as_ref().is_some_and(|s| self.busy.contains(&s.id))
    }

    /// Asks the engine in the background. `failed` begins the sentence for the person when it refuses, and `refused` puts back
    /// what must not be lost, also without a window.
    fn hand_over(
        &mut self,
        failed: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        ask: impl FnOnce() -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        refused: impl FnOnce(&Shared) + 'static,
    ) {
        let Some(id) = self.id() else { return };
        self.busy.push(id.clone());
        self.pressed = -1;
        self.shared.drafts().forgive(&id);
        cx.notify();
        let shared = self.shared.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_spawn(async move { ask() }).await;
            let good = answer.is_ok();
            if let Err(why) = answer {
                refused(&shared);
                shared.drafts().trouble(&id, format!("{failed} {}", words::plainly(&why)));
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(ix) = this.busy.iter().position(|busy| *busy == id) {
                    this.busy.swap_remove(ix);
                }
                if good {
                    done(this, window, cx);
                } else if this.id().as_ref() == Some(&id) {
                    this.refill(window, cx);
                    this.hold(cx);
                }
                // Also after a refusal: the queue on the screen can be out of date.
                cx.emit(Did::Sent);
                cx.notify();
            });
        })
        .detach();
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

fn mode_rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(id), Some(modes)) = (composer.id(), composer.modes.clone()) else { return Vec::new() };
    let now = composer.mode().or(modes.now.clone());
    let this = this.clone();
    let pick = move |mode: Option<Mode>, cx: &mut App| {
        this.update(cx, |this, cx| {
            if let Some(mode) = mode {
                this.shared.drafts().choose_mode(&id, mode, modes.now.as_ref());
            }
            this.shared.save_drafts(cx);
            cx.notify();
        });
    };
    model_menu::modes(&modes.all, now.as_ref().map(|mode| mode.id.as_str()), None, Rc::new(pick))
}

fn rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(session), Some(Ok(models))) = (composer.session.clone(), composer.models.clone()) else { return Vec::new() };
    let now = composer.picked().unwrap_or_else(|| works_with(&session, &models));
    let this = this.clone();
    let pick = move |picked: Picked, cx: &mut App| {
        this.update(cx, |this, cx| {
            this.shared.drafts().choose(&session, picked);
            this.shared.save_drafts(cx);
            cx.notify();
        });
    };
    model_menu::models(&models, &now, Rc::new(pick))
}

/// Where the drafts keep why the add-on could not be added. It is old once something else is missing, or nothing.
fn add_on(session: &Session) -> String {
    format!("{} {}", session.id, session.blocked.as_deref().unwrap_or_default())
}

/// The tray behind the top edge of the box.
pub fn shelf(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .occlude()
        .mx(theme::TRAY_INSET)
        .pb(theme::OVERLAP)
        .mb(-theme::OVERLAP)
        .rounded_t(theme::BUBBLE_RADIUS)
        .border_1()
        .border_b_0()
        .border_color(theme.border)
        .bg(theme::tray(theme))
}

/// Around the box when the keyboard is in it, or files are held over it.
fn outline(cx: &App) -> BoxShadow {
    BoxShadow { color: cx.theme().ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.5), inset: false }
}

/// The box that a follow-up or a task is written in.
pub fn field(ringed: bool, cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .max_w(theme::MEASURE)
        // Nothing of the conversation behind it can be clicked through it.
        .occlude()
        .p(theme::CLOSE)
        .rounded(theme::COMPOSER_RADIUS)
        .bg(theme::composer(theme))
        .when(ringed, |d| d.shadow(vec![outline(cx)]))
}

/// The text itself, as high as the words that stand there when nobody can write. It takes pictures and files while it is
/// `open`.
pub fn writing(text: &Entity<TextareaState>, chooser: &Entity<Chooser>, open: bool) -> Textarea {
    let (field, to, into) = (chooser::with_chips(Textarea::new(text), chooser), chooser.clone(), text.clone());
    let field = field.on_paste(move |item, window, cx| {
        let sources = if open { chooser::pasted(item) } else { Vec::new() };
        if sources.is_empty() {
            return looks::paste(&into, item, window, cx);
        }
        // Later, because the text is busy with this key.
        let to = to.clone();
        window.defer(cx, move |window, cx| to.update(cx, |chooser, cx| chooser.add(sources, window, cx)));
        true
    });
    field.appearance(false).with_size(Size::XSmall).text_size(theme::READING).min_h(theme::CLOSED).px(theme::TEXT_SIDE).py(theme::TIGHT)
}

/// Why something was not sent, in one line on the tray or above it. All of it comes with the pointer.
pub fn problem(why: String, cx: &App) -> impl IntoElement {
    let color = theme::danger(cx.theme());
    h_flex()
        .id("send-error")
        .role(Role::Alert)
        .h(theme::QUEUE_ROW)
        .px(theme::NEAR)
        .gap(theme::CLOSE)
        .text_size(theme::SMALL)
        .text_color(color)
        .child(Icon::new(IconName::CircleAlert).with_size(theme::SMALL_ICON).flex_none())
        .child(div().flex_1().min_w_0().truncate().child(why.clone()))
        .tooltip(hint(why.into()))
}

/// What the person should know now. It never adds a line, so the box keeps its height when it changes. `whole` is the
/// complete sentence, for the pointer, when it says more.
pub fn known(words: impl Into<SharedString>, whole: impl Into<SharedString>) -> impl IntoElement {
    let (words, whole) = (words.into(), whole.into());
    // shortcut: the length stands for the width, measure the real room if a cut sentence has no tooltip.
    let more = whole != words || whole.chars().count() > 70;
    let line = div().id("known").role(Role::Status).min_w_0().truncate().child(words);
    line.when(more, |d| outside(d, whole))
}

/// Whole sentences on hover, on more than one line when they are long.
fn hint(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
}

/// The same for a part of the box. It stands right above that part, in the middle: at the pointer it would lie over the text.
fn outside(part: Stateful<Div>, words: SharedString) -> Stateful<Div> {
    above(part, move || Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH))
}

fn above(part: Stateful<Div>, tip: impl Fn() -> Tooltip + 'static) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let now = place.clone();
    part.on_prepaint(move |bounds, _, _| now.set(bounds)).tooltip(move |window, cx| {
        let (tip, at) = (tip().m(px(0.)).build(window, cx), place.get().top_center() - point(px(0.), theme::TIGHT));
        cx.new(|_| Outside { tip, at }).into()
    })
}

/// A ring that fills with the context window of a session, and all else in its card. It is dashed while nobody knows the
/// size of the window, because an empty ring would say that there is room.
fn ring(usage: &Usage, cx: &App) -> impl IntoElement + use<> {
    let (theme, full) = (cx.theme(), usage.window.as_ref().and_then(words::full));
    let color = if full.is_some_and(|full| full >= theme::ALMOST_FULL) { theme::danger(theme) } else { theme.muted_foreground };
    let ring = match full {
        Some(full) => ProgressCircle::new("context").with_size(theme::RING).color(color).value(full as f32).into_any_element(),
        None => Icon::new(assets::IconName::CircleDashed).with_size(theme::RING).text_color(color).into_any_element(),
    };
    let (says, total) = (usage.window.as_ref().map(|window| SharedString::from(words::window(window))), usage.total);
    let used = (total.total() > 0).then(|| format!("This session: {}", words::all_tokens(total.total())));
    let label = says.iter().map(|says| says.to_string()).chain(used).collect::<Vec<_>>().join(". ");
    above(div().id("usage").role(Role::Image).aria_label(label).flex_none().child(ring), move || {
        let says = says.clone();
        Tooltip::element(move |_, cx| {
            let track = |full: i64| div().h(theme::TIGHT).rounded_full().bg(cx.theme().muted).child(div().h_full().rounded_full().bg(color).w(relative(full as f32 / 100.)));
            let window = says.clone().map(|says| v_flex().gap(theme::CLOSE).child(div().font_weight(FontWeight::MEDIUM).child(says)).children(full.map(track)));
            let used = (total.total() > 0).then(|| parts::tokens("This session", &total, cx));
            v_flex().py(theme::TIGHT).gap(theme::NEAR).font_features(theme::numbers()).children(window).children(used)
        })
    })
    .test_support()
}

struct Outside {
    tip: AnyView,
    at: Point<Pixels>,
}

impl Render for Outside {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(anchored().anchor(Anchor::BottomCenter).position(self.at).snap_to_window_with_margin(theme::CLOSE).child(self.tip.clone()))
    }
}

/// A button of the box that is only an icon, with its words above it.
pub fn tipped(words: &'static str, button: impl IntoElement) -> impl IntoElement {
    outside(div().id(words).flex_none().child(button), words.into())
}

/// A small button beside the text. Its grey is see-through, so it is a button on the tray, on a lit row and in the box.
fn small_button(id: &'static str, label: &'static str, _: &App) -> Button {
    parts::small(parts::normal(id, label))
}

/// The round button at the end of the box. Grey while there is nothing to send, but always a button.
pub fn send_button(words: &'static str, ready: bool, cx: &App) -> Button {
    let theme = cx.theme();
    Button::new("send")
        .primary()
        .icon(IconName::ArrowUp)
        .size(theme::SEND)
        .rounded(theme::SEND / 2.)
        .accessibility_label(words)
        .disabled(!ready)
        .when(!ready, |b| b.bg(theme::idle(theme)).text_color(theme.muted_foreground))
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
        let held = words::held(&session, &self.queue, &self.today);
        // Nothing is said twice.
        let notice = words::notice(&session).filter(|notice| notice.step.is_some() || held.is_none());
        let trouble = {
            let drafts = self.shared.drafts();
            drafts.problem(&session.id).or_else(|| drafts.problem(&add_on(&session))).cloned()
        };
        let (tray, add) = (self.tray(held, trouble, window, cx), chooser::add_button(&self.chooser, open, cx));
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
            // The line after it matters more than the end of a long name.
            let name = named("computer", name.to_string().into(), 20).max_w(theme::COMPUTER);
            chip().child(icons::computer(false).with_size(theme::SMALL_ICON).flex_none()).child(name)
        });
        let picked = self.picked();
        let doer = match &self.models {
            Some(Ok(models)) if open && !editing && !models.is_empty() => {
                let shown = picked.unwrap_or_else(|| Picked { effort: session.effort.clone(), ..Picked::default() });
                let name = shown.model.map(|model| model.name).or(session.model.clone());
                let name = name.as_deref().map_or("Model", words::model).to_string();
                let effort = shown.effort.as_deref().map(words::effort);
                let label = format!("Model: {name}{}", effort.as_ref().map(|effort| format!(", effort: {effort}")).unwrap_or_default());
                let words = model_menu::label(name, effort, cx);
                let button = picker::button("Model", icons::agent(session.agent), words, false, true, self.opener.read(cx).is_open(), false, cx).accessibility_label(label);
                Some(div().min_w_0().ml(-theme::CLOSE).child(Opens::new("model", "Model", &cx.entity(), rows, button).opener(&self.opener).anchor(Anchor::BottomLeft).aside()).into_any_element())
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
                    chip().child(icons::agent(session.agent).with_size(theme::MARK).flex_none()).child(doer).into_any_element()
                })
            }
        };
        let can = open && !editing && self.modes.as_ref().is_some_and(|modes| !modes.all.is_empty());
        let mode = (can || mode.is_some()).then(|| {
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
        let sends = match () {
            _ if stops => "Stop the agent",
            _ if editing => "Save the follow-up",
            _ => "Send the follow-up",
        };
        let send = send_button(sends, if stops { !stopping } else { open && !empty && !adding }, cx)
            .when(editing, |b| b.icon(IconName::Check))
            .when(stops, |b| b.icon(Icon::empty().path("stop.svg")))
            .on_click(cx.listener(move |this, _, window, cx| if stops { this.stop(cx) } else { this.send(false, window, cx) }));
        let cancel = editing.then(|| small_button("stop-editing", "Cancel", cx).on_click(cx.listener(|this, _, window, cx| this.stop_editing(window, cx))));
        let field = chooser::boxed(&self.chooser, open, field(self.ringed, cx), cx)
            .children(chooser::pictures_row(&self.chooser, open, window, cx))
            .child(text)
            .child(h_flex().w_full().pt(theme::ROW_SIDE).gap(theme::CLOSE).child(add).child(receiver).children(self.usage.as_ref().map(|usage| ring(usage, cx))).children(cancel).children(mode).child(tipped(sends, send)));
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
mod tests {
    use super::*;
    use crate::ui::updates::Updates;
    use agentmind_desktop::app::App as Backend;
    use agentmind_desktop::graph::Latest;
    use gpui_kit::test::TestWindowExt as _;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn an_empty_box_stops_the_turn_that_runs_and_one_with_text_sends(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-stop-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let backend = Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
        // `saving` keeps the drafts of this test out of the person's own folder.
        let shared = Shared { backend, drafts: Default::default(), saving: Rc::new(Cell::new(true)), busy: Rc::default(), layout: Rc::default(), listed: Rc::default(), starters: Rc::default(), name: Rc::default(), last: Rc::default(), sessions: Rc::default(), kept: Default::default(), gone: Rc::default(), updates: cx.new(|cx| Updates::new(Rc::default(), cx)) };
        cx.update(gpui_kit::init);
        let session = Session {
            id: "session:a".into(), title: "Count".into(), project: "shop".into(), at: 0, agent: None, computer: None, state: State::Working, needs_you: None,
            blocked: None, folder: None, worktree: None, latest: Latest::default(), agents_working: 0, queued: 0, failed: None, followup: None, model: None,
            effort: None, was_open: false, goes_on: false, needs_app: false, joinable: false, paused: None, rights: None,
        };
        let (composer, cx) = cx.add_window_view(|window, cx| {
            let mut composer = Composer::new(shared, window, cx);
            composer.show(Arc::new(session), window, cx);
            composer
        });
        let mut button = |turn: Option<&str>, text: &str| {
            composer.update_in(cx, |composer, window, cx| {
                composer.works(turn.map(String::from), cx);
                composer.input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
            });
            cx.run_until_parked();
            cx.update(|window, _| window.find_all("send")[0].label().unwrap().to_string())
        };
        assert_eq!([button(None, ""), button(Some("t"), ""), button(Some("t"), "And the coupon?")], ["Send the follow-up", "Stop the agent", "Send the follow-up"]);
        assert!(icons::Icons.load("stop.svg").unwrap().is_some());
        std::fs::remove_dir_all(data).unwrap();
    }
}
