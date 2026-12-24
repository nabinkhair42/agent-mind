//! The composer: the box where a person writes to an agent. The follow-ups that wait or were not delivered stand on a
//! tray behind its top edge, so the box itself is only for writing. `shelf`, `field`, `writing`,
//! `problem`, `known` and `send_button` are shared with the New task page.

use super::icons::mark;
use super::{Shared, StopEditing, secret};
use crate::theme;
use agentmind_desktop::app::Followup;
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Size, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The queue changed, or this window knows too little about it.
pub struct Sent;

/// A waiting follow-up that is being given new words.
struct Edit {
    followup: i64,
    /// Its text before.
    was: String,
    now: String,
}

impl Edit {
    /// The agent took the follow-up before the change was saved: what the box holds now, and what the person has to know.
    /// New words are not lost and not sent either. They stand before the draft that waited, and the person decides.
    fn overtaken(self, failed: bool, draft: &str) -> (String, &'static str) {
        let changed = !self.now.trim().is_empty() && self.now.trim() != self.was.trim();
        let says = match (changed, failed) {
            (true, false) => "It went out with the old words before you saved your change. Your new text is still here.",
            (true, true) => "Sending it failed before you saved your change. Your new text is still here.",
            (false, false) => "It went out before you changed it.",
            (false, true) => "Sending it failed before you changed it.",
        };
        let texts = [changed.then_some(self.now.as_str()), Some(draft).filter(|d| !d.trim().is_empty())];
        (texts.into_iter().flatten().collect::<Vec<_>>().join("\n\n"), says)
    }
}

pub struct Composer {
    shared: Shared,
    session: Option<Arc<Session>>,
    queue: Vec<Followup>,
    /// The local date, to leave it out of today's times.
    today: String,
    /// The follow-ups in the queue that show all of their text.
    unfolded: Vec<i64>,
    scroll: ScrollHandle,
    /// One for each row, to know which one the keyboard is in.
    rows: Vec<FocusHandle>,
    reached: Option<usize>,
    /// By session. The draft waits meanwhile and comes back.
    edits: HashMap<String, Edit>,
    input: Entity<TextareaState>,
    sending: bool,
    checking: Task<()>,
    error: Option<String>,
    /// The keyboard brought the cursor here, so the box shows that it has it. After a click the caret is enough.
    ringed: bool,
    focused: bool,
    _watch: Subscription,
}

impl EventEmitter<Sent> for Composer {}

impl Composer {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Write a follow-up").submit_on_enter(true));
        let watch = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(session) = &this.session {
                    let text = input.read(cx).value().to_string();
                    match this.edits.get_mut(&session.id) {
                        Some(edit) => edit.now = text,
                        None => drop(this.shared.drafts.borrow_mut().insert(session.id.clone(), text)),
                    }
                }
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            _ => {}
        });
        Self {
            shared,
            session: None,
            queue: Vec::new(),
            today: String::new(),
            unfolded: Vec::new(),
            scroll: ScrollHandle::new(),
            rows: Vec::new(),
            reached: None,
            edits: HashMap::new(),
            input,
            sending: false,
            checking: Task::ready(()),
            error: None,
            ringed: false,
            focused: false,
            _watch: watch,
        }
    }

    pub fn show(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let other = self.session.as_ref().is_none_or(|s| s.id != session.id);
        let hint = match session.state {
            _ if session.needs_you.is_some() => "Write a follow-up for later".into(),
            State::Elsewhere => format!("Write a follow-up. It waits until {} is online", words::computer(&session).unwrap_or("its computer")),
            State::Working => format!("Write a follow-up for when {} finishes", words::speaker(session.agent)),
            _ => "Write a follow-up".to_string(),
        };
        self.input.update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        self.session = Some(session);
        if other {
            (self.queue, self.unfolded, self.error) = (Vec::new(), Vec::new(), None);
            self.scroll = ScrollHandle::new();
            self.fill(window, cx);
        }
        cx.notify();
    }

    /// Reads the queue again while something is in it. A follow-up can be taken and sent without any other trace in the
    /// session, and then its row must not stay.
    pub fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()).filter(|_| !self.queue.is_empty()) else { return };
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.checking = cx.spawn_in(window, async move |this, cx| {
            let Ok(detail) = cx.background_spawn(async move { backend.detail(&asked) }).await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session.as_ref().is_some_and(|s| s.id == id) {
                    this.show_queue(detail.queue, &detail.today, window, cx);
                }
            });
        });
    }

    pub fn show_queue(&mut self, queue: Vec<Followup>, today: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A new one is seen at once. Otherwise the first stays in view, because it goes out next.
        if !self.queue.is_empty() && queue.len() > self.queue.len() {
            self.scroll.scroll_to_item(queue.len() - 1);
        }
        (self.queue, self.today) = (queue, today.into());
        self.rows.resize_with(self.queue.len(), || cx.focus_handle());
        let Some(session) = self.session.as_ref().map(|s| s.id.clone()) else { return };
        if self.edits.get(&session).is_some_and(|edit| !self.queue.iter().any(|f| f.id == edit.followup && f.editable))
            && let Some(edit) = self.edits.remove(&session)
        {
            let failed = self.queue.iter().any(|f| f.id == edit.followup && f.failed.is_some());
            let mut drafts = self.shared.drafts.borrow_mut();
            let draft = drafts.entry(session).or_default();
            let (text, says) = edit.overtaken(failed, draft);
            *draft = text;
            drop(drafts);
            self.error = Some(says.into());
            self.fill(window, cx);
        }
        cx.notify();
    }

    /// Puts the text of this session into the box: the follow-up that is being changed, or else the draft.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let draft = || self.shared.drafts.borrow().get(&session.id).cloned().unwrap_or_default();
        let text = self.edits.get(&session.id).map_or_else(draft, |edit| edit.now.clone());
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    /// Whether the box takes text, and so should have the cursor.
    pub fn open(&self) -> bool {
        self.edit().is_some() || self.session.as_ref().is_some_and(|s| words::sending(s).is_ok())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn edit(&self) -> Option<&Edit> {
        self.edits.get(&self.session.as_ref()?.id)
    }

    fn start_editing(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref().map(|s| s.id.clone()) else { return };
        let Some(text) = self.queue.iter().find(|f| f.id == followup && f.editable).map(|f| f.text.clone()) else { return };
        self.edits.insert(session, Edit { followup, was: text.clone(), now: text });
        self.error = None;
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            self.edits.remove(&session.id);
        }
        self.error = None;
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()).filter(|_| self.open() && !self.sending) else { return };
        if text.trim().is_empty() {
            return;
        }
        let backend = self.shared.backend.clone();
        if let Some(edit) = self.edit() {
            if text == edit.was {
                return self.stop_editing(window, cx);
            }
            let (followup, was, to, words) = (edit.followup, edit.was.clone(), id.clone(), text.clone());
            let saved = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(shown) = this.queue.iter_mut().find(|f| f.id == followup) {
                    shown.text = text;
                }
                this.edits.remove(&id);
                if this.session.as_ref().is_some_and(|s| s.id == id) {
                    this.fill(window, cx);
                }
            };
            return self.hand_over("Your change was not saved.", window, cx, move || backend.reword(&to, followup, &was, &words), saved);
        }
        let (to, message) = (id.clone(), text.clone());
        self.hand_over(
            "Your follow-up was not queued.",
            window,
            cx,
            move || backend.send(&to, &message),
            move |this, window, cx| {
                // The text goes only once it is safely in the queue, and only if nobody typed on in the meantime.
                let same = this.shared.drafts.borrow().get(&id) == Some(&text);
                if same {
                    this.shared.drafts.borrow_mut().remove(&id);
                }
                if same && this.session.as_ref().is_some_and(|s| s.id == id) {
                    this.fill(window, cx);
                }
            },
        );
    }

    fn send_again(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()) else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("Your follow-up was not queued.", window, cx, move || backend.send_again(&id, followup), |_, _, _| {});
    }

    fn remove(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()) else { return };
        let backend = self.shared.backend.clone();
        let gone = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.queue.retain(|f| f.id != followup);
            // Its button is gone too, so the keyboard goes on from the box.
            if this.open() {
                this.focus(window, cx);
            }
        };
        self.hand_over("The follow-up was not removed.", window, cx, move || backend.remove_followup(&id, followup), gone);
    }

    /// Asks the engine in the background. `failed` begins the sentence for the person when it refuses.
    fn hand_over(
        &mut self,
        failed: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        ask: impl FnOnce() -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        (self.sending, self.error) = (true, None);
        let session = self.session.as_ref().map(|s| s.id.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_spawn(async move { ask() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match answer {
                    Ok(()) => done(this, window, cx),
                    // Another session has nothing to do with it. There the text still waits as it was.
                    Err(e) if this.session.as_ref().map(|s| &s.id) == session.as_ref() => this.error = Some(format!("{failed} {e}")),
                    Err(_) => {}
                }
                // Also after a refusal: the queue on the screen can be out of date.
                cx.emit(Sent);
                cx.notify();
            });
        })
        .detach();
    }

    /// One line of the queue: a mark that says what happens to it, its text, and what the person can do.
    fn followup(&self, followup: &Followup, row: &FocusHandle, place: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (theme, id, quiet) = (cx.theme(), followup.id, cx.theme().muted_foreground);
        let (open, edited) = (self.unfolded.contains(&id), self.edit().is_some_and(|edit| edit.followup == id));
        let state = self.session.as_ref().map_or(State::Ready, |s| s.state);
        let waits = words::waits(followup, state, &self.today);
        let (says, icon) = match &followup.failed {
            Some(why) => (if words::unsure(why) { "May not have arrived" } else { "Not delivered" }.to_string(), Icon::new(IconName::CircleAlert).text_color(theme::danger(theme)).into_any_element()),
            // What may have reached an offline computer can stay like that for days.
            None if followup.sending && (state != State::Elsewhere || followup.to.is_none()) => (waits.clone(), Spinner::new().icon(IconName::LoaderCircle).with_size(theme::SMALL_ICON).color(quiet).into_any_element()),
            None => (waits.clone(), Icon::new(assets::IconName::ListEnd).text_color(quiet).into_any_element()),
        };
        let icon = div().id("state").flex_none().size(theme::SMALL_ICON).text_size(theme::SMALL_ICON).child(icon).tooltip(hint(says.clone().into()));
        let sender = followup.from.as_ref().map(|name| div().flex_none().text_color(quiet).child(format!("From {name}")));
        let text = if open { secret::whole("followup", &followup.text, cx) } else { secret::line("followup", &followup.text.split_whitespace().collect::<Vec<_>>().join(" "), cx) };
        let from = followup.from.as_ref().map_or(String::new(), |name| format!(" from {name}"));
        let fixed = words::fixed(followup);
        let refusal = followup.failed.as_deref().map(words::refusal);
        let below = |color, words: String| div().w_full().whitespace_normal().text_left().text_size(theme::SMALL).text_color(color).child(words);
        let words = Button::new("text")
            .text()
            .h_auto()
            .flex_1()
            .min_w_0()
            .py_0()
            .px(theme::TIGHT)
            .aria_expanded(open)
            .accessibility_label(format!("{says}{from}, {place}: {} {}", followup.text, refusal.as_deref().or(fixed.as_ref().map(|(why, _)| why.as_str())).unwrap_or_default()))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .text_size(theme::BODY)
                    .line_height(theme::CODE_LINE)
                    .child(h_flex().w_full().min_w_0().items_start().gap(theme::CLOSE).children(sender).child(div().flex_1().min_w_0().whitespace_normal().text_left().child(text)))
                    // A long reason would push the other rows out of the tray, so all of it comes with the text.
                    .children(refusal.map(|why| below(theme::danger(theme), why).when(!open, |d| d.line_clamp(2).text_ellipsis())))
                    // Where it is matters most when it is not here. The mark says it too.
                    .children((open && followup.failed.is_none() && followup.to.is_some()).then(|| below(quiet, format!("{waits}.")))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                match this.unfolded.iter().position(|open| *open == id) {
                    Some(ix) => drop(this.unfolded.remove(ix)),
                    None => this.unfolded.push(id),
                }
                cx.notify();
            }));
        let act = |name: &'static str, icon: assets::IconName, words: &'static str| {
            Button::new(name).ghost().size(theme::WIDE).p_0().icon(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet)).accessibility_label(words).tooltip(words)
        };
        let again = followup.failed.is_some().then(|| {
            small_button("again", "Send again", cx).disabled(self.sending).on_click(cx.listener(move |this, _, window, cx| this.send_again(id, window, cx)))
        });
        let dimmed = |id: &'static str, icon: assets::IconName| {
            let (why, _) = fixed.as_ref()?;
            let icon = Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet.opacity(0.4));
            Some(div().id(id).size(theme::WIDE).flex().items_center().justify_center().child(icon).tooltip(hint(why.into())))
        };
        let removable = fixed.as_ref().map_or(!followup.sending, |(_, removable)| *removable);
        let (no_edit, no_remove) = (dimmed("no-edit", assets::IconName::Pencil), dimmed("no-remove", assets::IconName::Trash).filter(|_| !removable));
        let edit = followup.editable.then(|| {
            act("edit", assets::IconName::Pencil, "Edit the follow-up").on_click(cx.listener(move |this, _, window, cx| this.start_editing(id, window, cx)))
        });
        let remove = removable.then(|| {
            act("remove", assets::IconName::Trash, "Remove the follow-up").on_click(cx.listener(move |this, _, window, cx| this.remove(id, window, cx)))
        });
        // While it is edited the place of its buttons stays free, so its text does not move.
        let actions = h_flex().flex_none().justify_end().gap(theme::TIGHT).min_w(theme::WIDE * 2. + theme::TIGHT);
        let actions = actions.when(!edited, |d| d.children(again).children(no_edit).children(edit).children(no_remove).children(remove));
        // Everything stands on the first line, also when the row has more.
        let first = |d: Div| d.h(theme::QUEUE_ROW).flex().flex_none().items_center();
        h_flex()
            .id(("followup", id as u64))
            .role(Role::ListItem)
            .track_focus(row)
            .flex_none()
            .w_full()
            .min_h(theme::QUEUE_ROW)
            .items_start()
            .gap(theme::CLOSE)
            .pl(theme::CLOSE)
            .pr(theme::TIGHT)
            .rounded(theme::NEAR)
            .hover(|d| d.bg(theme.list_hover))
            .when(edited, |d| d.bg(theme.list_active))
            .child(first(div()).child(icon))
            // The text stands in line with the others, and the ring of the keyboard around it has some air.
            .child(div().flex_1().min_w_0().flex().mx(-theme::TIGHT).py(theme::ROW_SIDE).child(words))
            .child(first(div()).child(actions))
    }

    fn tray(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = self.queue.len();
        // The row that the keyboard comes to may be out of sight.
        let reached = self.rows.iter().position(|row| row.contains_focused(window, cx));
        if let Some(ix) = reached.filter(|_| reached != self.reached && window.last_input_was_keyboard()) {
            self.scroll.scroll_to_item(ix);
        }
        self.reached = reached;
        let rows: Vec<_> = self.queue.iter().zip(&self.rows).enumerate().map(|(ix, (f, row))| self.followup(f, row, format!("{} of {count}", ix + 1), cx).into_any_element()).collect();
        let list = v_flex()
            .id("queue")
            .role(Role::List)
            .aria_label("Follow-ups")
            .max_h(theme::QUEUE.min(window.viewport_size().height * theme::QUEUE_SHARE))
            .overflow_y_scroll()
            // Inside, so that a row that is cut off goes on behind the edges.
            .p(theme::TIGHT)
            .track_scroll(&self.scroll)
            .children(rows);
        (count > 0).then(|| shelf(cx).child(list))
    }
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

/// The box that a follow-up or a task is written in.
pub fn field(ringed: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let ring = BoxShadow { color: theme.ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.5), inset: false };
    v_flex()
        .w_full()
        .max_w(theme::MEASURE)
        // Nothing of the conversation behind it can be clicked through it.
        .occlude()
        .p(theme::CLOSE)
        .rounded(theme::COMPOSER_RADIUS)
        .bg(theme::composer(theme))
        .when(ringed, |d| d.shadow(vec![ring]))
}

/// The text itself, as high as the words that stand there when nobody can write.
pub fn writing(text: &Entity<TextareaState>) -> Textarea {
    Textarea::new(text).appearance(false).with_size(Size::XSmall).text_size(theme::READING).min_h(theme::CLOSED).px(theme::TEXT_SIDE).py(theme::TIGHT)
}

/// Why something was not sent, above the text.
pub fn problem(why: String, cx: &App) -> Stateful<Div> {
    div().id("send-error").role(Role::Alert).px(theme::ROW_SIDE).pt(theme::TIGHT).text_size(theme::SMALL).text_color(theme::danger(cx.theme())).child(why)
}

/// What the person should know now. It never adds a line, so the box keeps its height when it changes. `whole` is the
/// complete sentence, for the pointer, when it says more.
pub fn known(words: impl Into<SharedString>, whole: impl Into<SharedString>) -> impl IntoElement {
    let (words, whole) = (words.into(), whole.into());
    // shortcut: the length stands for the width, measure the real room if a cut sentence has no tooltip.
    let more = whole != words || whole.chars().count() > 70;
    let line = div().id("known").role(Role::Status).min_w_0().truncate().child(words);
    line.when(more, |d| d.tooltip(hint(whole)))
}

/// Whole sentences on hover, on more than one line when they are long.
fn hint(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
}

/// A small button beside the text. Its grey is see-through, so it is a button on the tray, on a lit row and in the box.
fn small_button(id: &'static str, label: &'static str, cx: &App) -> Button {
    Button::new(id).secondary().small().label(label).bg(theme::idle(cx.theme()))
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
        .tooltip(words)
        .disabled(!ready)
        .when(!ready, |b| b.bg(theme::idle(theme)).text_color(theme.muted_foreground))
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.clone() else { return div().into_any_element() };
        let (sentence, takes) = match words::sending(&session) {
            Ok(hint) => (hint, true),
            Err(why) => (Some(why), false),
        };
        let (tray, editing, open) = (self.tray(window, cx), self.edit().is_some(), self.open());
        let focused = self.input.focus_handle(cx).is_focused(window);
        if focused != self.focused {
            (self.focused, self.ringed) = (focused, focused && window.last_input_was_keyboard());
        }
        let empty = self.input.read(cx).value().trim().is_empty();
        let theme = cx.theme();
        // Who receives the text, and on which computer when it is not this one.
        let chip = || h_flex().min_w_0().gap(px(6.));
        let computer = words::computer(&session).map(|name| {
            // The line after it matters more than the end of a long name.
            let whole = SharedString::from(name.to_string());
            let name = div().id("computer").min_w_0().max_w(theme::COMPUTER).truncate().child(whole.clone()).when(whole.chars().count() > 20, |d| d.tooltip(hint(whole)));
            chip().child(Icon::new(assets::IconName::Laptop).with_size(theme::SMALL_ICON).flex_none()).child(name)
        });
        // What stands in the line, and all of it for the pointer.
        let (brief, whole) = match &sentence {
            _ if editing => ("Editing a waiting follow-up".into(), "Enter saves the change. Escape leaves the follow-up as it was.".into()),
            // Where the reason would stand is a text that was typed before.
            Some(why) if !takes && !empty => (why.clone(), why.clone()),
            _ => match (words::undelivered(&session, &self.queue), words::held_back(&session, &self.queue, &self.today)) {
                (Some(what), _) => (what.clone(), format!("{what}. Send again or remove what stands above.")),
                (_, Some(waits)) => waits,
                _ => (words::brief(&session), sentence.clone().unwrap_or_else(|| words::brief(&session))),
            },
        };
        let blue = (takes && !editing && session.needs_you.is_some()).then(|| div().flex_none().size(theme::DOT).rounded_full().bg(theme.link));
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            .gap(theme::APART)
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
            .child(chip().flex_none().child(mark(session.agent, cx)).children(words::agent(session.agent)))
            .children(computer)
            .child(chip().children(blue).child(known(brief, whole)));
        // Whoever comes here with a screen reader hears at once what the line below says.
        let label = match &sentence {
            _ if editing => "Edit the waiting follow-up".to_string(),
            Some(sentence) => format!("Follow-up. {sentence}"),
            None => "Follow-up".to_string(),
        };
        let text = if open || !empty {
            writing(&self.input).aria_label(label).readonly(!open).into_any_element()
        } else {
            // Nobody can write here now, so the reason stands where one would write.
            let why = div().id("closed").role(Role::Status).min_h(theme::CLOSED).px(theme::ROW_SIDE).py(theme::TIGHT);
            why.text_size(theme::READING).line_height(relative(theme::READING_LINES)).text_color(theme.muted_foreground).children(sentence).into_any_element()
        };
        let send = send_button(if editing { "Save the follow-up" } else { "Send the follow-up" }, open && !empty, cx)
            .when(editing, |b| b.icon(IconName::Check))
            .loading(self.sending && !empty)
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        let cancel = editing.then(|| small_button("stop-editing", "Cancel", cx).on_click(cx.listener(|this, _, window, cx| this.stop_editing(window, cx))));
        let field = field(self.ringed, cx)
            .children(self.error.clone().map(|e| problem(e, cx)))
            .child(text)
            .child(h_flex().w_full().pt(theme::ROW_SIDE).pl(theme::ROW_SIDE).gap(theme::CLOSE).child(receiver).children(cancel).child(send));
        let both = v_flex().w_full().max_w(theme::MEASURE).children(tray).child(field);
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
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_change_that_comes_too_late_stays_in_the_box() {
        let edit = |now: &str| Edit { followup: 1, was: "old".into(), now: now.into() };
        let (text, says) = edit("new").overtaken(false, "a draft");
        assert_eq!(text, "new\n\na draft");
        assert!(says.contains("went out with the old words"));
        assert_eq!(edit("new").overtaken(true, " ").0, "new");
        // Nothing was changed, so the old words do not come back and cannot go out twice.
        assert_eq!([edit("old ").overtaken(false, "a draft").0, edit("").overtaken(false, "").0], ["a draft", ""]);
    }
}
