//! The follow-up box. The follow-ups that wait or were not delivered are in it too, above the text.

use super::icons::mark;
use super::{Shared, secret};
use crate::theme;
use agentmind_desktop::app::Followup;
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// A follow-up was handed over: the queue changed.
pub struct Sent;

pub struct Composer {
    shared: Shared,
    session: Option<Arc<Session>>,
    queue: Vec<Followup>,
    input: Entity<TextareaState>,
    sending: bool,
    error: Option<String>,
    /// The keyboard brought the cursor here, so the box shows that it has it. After a click the caret is enough.
    ringed: bool,
    _watch: [Subscription; 2],
}

impl EventEmitter<Sent> for Composer {}

impl Composer {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Write a follow-up").submit_on_enter(true));
        let watch = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(session) = &this.session {
                    let text = input.read(cx).value().to_string();
                    this.shared.drafts.borrow_mut().insert(session.id.clone(), text);
                }
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            _ => {}
        });
        let entered = cx.on_focus(&input.focus_handle(cx), window, |this, window, cx| {
            this.ringed = window.last_input_was_keyboard();
            cx.notify();
        });
        Self { shared, session: None, queue: Vec::new(), input, sending: false, error: None, ringed: false, _watch: [watch, entered] }
    }

    pub fn show(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.as_ref().is_none_or(|s| s.id != session.id) {
            let draft = self.shared.drafts.borrow().get(&session.id).cloned().unwrap_or_default();
            // First the session, because changing the text saves it as the draft of the session shown.
            self.session = Some(session);
            self.input.update(cx, |input, cx| input.set_value(draft, window, cx));
            (self.queue, self.error) = (Vec::new(), None);
        } else {
            self.session = Some(session);
        }
        cx.notify();
    }

    pub fn show_queue(&mut self, queue: Vec<Followup>, cx: &mut Context<Self>) {
        self.queue = queue;
        cx.notify();
    }

    /// Whether the box takes text, and so should have the cursor.
    pub fn open(&self) -> bool {
        self.session.as_ref().is_some_and(|s| words::sending(s).is_ok())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()).filter(|_| self.open() && !self.sending) else { return };
        if text.trim().is_empty() {
            return;
        }
        let (backend, to, message) = (self.shared.backend.clone(), id.clone(), text.clone());
        self.hand_over(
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
                    this.input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            },
        );
    }

    fn send_again(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.as_ref().map(|s| s.id.clone()) else { return };
        let backend = self.shared.backend.clone();
        self.hand_over(window, cx, move || backend.send_again(&id, followup), |_, _, _| {});
    }

    fn hand_over(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        send: impl FnOnce() -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        (self.sending, self.error) = (true, None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let sent = cx.background_spawn(async move { send() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match sent {
                    Ok(()) => {
                        done(this, window, cx);
                        cx.emit(Sent);
                    }
                    Err(e) => this.error = Some(format!("Your follow-up was not queued: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn followup(&self, followup: &Followup, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (theme, id) = (cx.theme(), followup.id);
        let text = secret::line("followup", &followup.text.replace('\n', " "), cx);
        let row = h_flex()
            .id(("followup", id as u64))
            .role(Role::ListItem)
            .flex_none()
            .gap(theme::CLOSE)
            .px(theme::TIGHT)
            .py(theme::TIGHT)
            .text_size(theme::BODY);
        match &followup.failed {
            None => row
                .child(div().flex_none().text_color(theme.muted_foreground).child("Queued"))
                .child(div().flex_1().min_w_0().child(text)),
            Some(why) => row
                .items_start()
                .child(Icon::new(IconName::CircleAlert).small().mt(theme::MARKER).text_color(theme::danger(theme)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(text)
                        .child(div().text_size(theme::SMALL).text_color(theme::danger(theme)).child(format!("Not delivered. {why}"))),
                )
                .child(
                    Button::new("again")
                        .outline()
                        .small()
                        .label("Try again")
                        .disabled(self.sending)
                        .on_click(cx.listener(move |this, _, window, cx| this.send_again(id, window, cx))),
                ),
        }
    }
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
        .rounded(theme::BUBBLE_RADIUS)
        .bg(theme::composer(theme))
        .when(ringed, |d| d.shadow(vec![ring]))
}

/// Why something was not sent, above the text.
pub fn problem(why: String, cx: &App) -> Stateful<Div> {
    div().id("send-error").role(Role::Alert).p(theme::TIGHT).text_size(theme::SMALL).text_color(theme::danger(cx.theme())).child(why)
}

/// What the person should know now. It never adds a line, so the box keeps its height when it changes.
pub fn known(words: SharedString) -> impl IntoElement {
    let whole = words.clone();
    div().id("known").role(Role::Status).min_w_0().truncate().child(words).tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
}

pub fn send_button(words: &'static str) -> Button {
    Button::new("send").primary().icon(IconName::ArrowUp).size(theme::SEND).rounded(theme::SEND / 2.).accessibility_label(words).tooltip(words)
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.clone() else { return div().into_any_element() };
        let (hint, open) = match words::sending(&session) {
            Ok(hint) => (hint.map(SharedString::from), true),
            Err(why) => (Some(why.into()), false),
        };
        let queue: Vec<_> = self.queue.iter().map(|f| self.followup(f, cx).into_any_element()).collect();
        let focused = self.input.focus_handle(cx).is_focused(window);
        let empty = self.input.read(cx).value().trim().is_empty();
        let theme = cx.theme();
        let queue = (!queue.is_empty())
            .then(|| v_flex().id("queue").role(Role::List).aria_label("Follow-ups").max_h(theme::QUEUE).overflow_y_scroll().children(queue));
        // Who receives the text, and on which computer when it is not this one.
        let chip = || h_flex().min_w_0().gap(px(6.));
        let computer = words::computer(&session).map(|name| {
            let name = div().min_w_0().truncate().child(name.to_string());
            chip().child(Icon::new(assets::IconName::Laptop).with_size(theme::SMALL_ICON).flex_none()).child(name)
        });
        let known = hint.clone().map(|hint| {
            let blue = session.needs_you.is_some().then(|| div().flex_none().size(theme::DOT).rounded_full().bg(theme.link));
            chip().children(blue).child(known(hint))
        });
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            .gap(theme::APART)
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
            .child(chip().flex_none().child(mark(session.agent, cx)).children(words::agent(session.agent)))
            .children(computer)
            .children(known);
        let send = send_button("Send the follow-up")
            .loading(self.sending)
            .disabled(!open || empty)
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        // Whoever comes here with a screen reader hears at once what the line below says.
        let label = hint.map_or("Follow-up".to_string(), |hint| format!("Follow-up. {hint}"));
        let field = field(focused && self.ringed, cx)
            .child(v_flex().px(theme::TIGHT).children(queue).children(self.error.clone().map(|e| problem(e, cx))))
            .child(Textarea::new(&self.input).appearance(false).text_size(theme::READING).aria_label(label).disabled(!open))
            .child(h_flex().w_full().pl(theme::CLOSE).gap(theme::CLOSE).child(receiver).child(send));
        div().flex_none().w_full().flex().justify_center().mt(-theme::OVERLAP).px(theme::BESIDE).pb(theme::APART).child(field)
            .into_any_element()
    }
}
