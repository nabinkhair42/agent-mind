//! The follow-up box, with the follow-ups that wait or were not delivered above it.

use super::icons::mark;
use super::{Shared, secret};
use crate::theme;
use agentmind_desktop::app::Followup;
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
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
                    this.shared.drafts.borrow_mut().insert(session.id.clone(), text);
                }
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            _ => {}
        });
        Self { shared, session: None, queue: Vec::new(), input, sending: false, error: None, _watch: watch }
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
            .px(theme::NEAR)
            .py(theme::CLOSE)
            .text_size(theme::BODY);
        match &followup.failed {
            None => row
                .child(div().flex_none().text_color(theme.muted_foreground).child("Queued"))
                .child(div().flex_1().min_w_0().child(text)),
            Some(why) => row
                .items_start()
                .child(Icon::new(IconName::CircleAlert).small().mt(theme::MARKER).text_color(theme.danger))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(text)
                        .child(div().text_size(theme::SMALL).text_color(theme.danger).child(format!("Not delivered. {why}"))),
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

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.clone() else { return div().into_any_element() };
        let (hint, open) = match words::sending(&session) {
            Ok(hint) => (hint, true),
            Err(why) => (Some(why), false),
        };
        let queue: Vec<_> = self.queue.iter().map(|f| self.followup(f, cx).into_any_element()).collect();
        let focused = self.input.focus_handle(cx).is_focused(window);
        let empty = self.input.read(cx).value().trim().is_empty();
        let theme = cx.theme();
        let (line, blue) = (theme.border, theme::blue_on_tray(theme));
        let needs = words::asks_line(&session).map(|needs| {
            h_flex()
                .id("needs-you")
                .role(Role::Status)
                .pl(theme::TIGHT)
                .gap(theme::CLOSE)
                .text_size(theme::SMALL)
                .font_weight(FontWeight::MEDIUM)
                .text_color(blue)
                .child(div().flex_none().size(theme::DOT).rounded_full().bg(blue))
                .child(needs)
        });
        let queue = (!queue.is_empty()).then(|| {
            v_flex()
                .id("queue")
                .role(Role::List)
                .aria_label("Follow-ups")
                .max_h(theme::QUEUE)
                .overflow_y_scroll()
                .rounded(theme::RADIUS)
                .border_1()
                .border_color(line)
                .children(queue)
        });
        // Who receives the text, and on which computer when it is not this one.
        let chip = || h_flex().min_w_0().h(px(26.)).px(theme::CLOSE).gap(px(6.));
        let computer = words::computer(&session).map(|name| {
            let name = div().min_w_0().truncate().child(name.to_string());
            chip().child(Icon::new(assets::IconName::Laptop).with_size(theme::SMALL_ICON).flex_none()).child(name)
        });
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            .ml(-theme::TIGHT)
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
            .child(chip().flex_none().child(mark(session.agent, cx)).children(words::agent(session.agent)))
            .children(computer);
        let send = Button::new("send")
            .primary()
            .icon(IconName::ArrowUp)
            .size(theme::SEND)
            .rounded(theme::SEND / 2.)
            .accessibility_label("Send the follow-up")
            .tooltip("Send the follow-up")
            .loading(self.sending)
            .disabled(!open || empty)
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        let field = v_flex()
            .w_full()
            .pt(theme::TIGHT)
            .pb(px(10.))
            .pl(theme::CLOSE)
            .pr(theme::NEAR)
            .rounded(theme::BUBBLE_RADIUS)
            .border_1()
            .border_color(if focused { theme.ring } else { line })
            .bg(theme.background)
            .child(Textarea::new(&self.input).appearance(false).aria_label("Follow-up").disabled(!open))
            .child(h_flex().w_full().pl(theme::TIGHT).gap(theme::CLOSE).child(receiver).child(send));
        let small = |text: String, color| div().pl(theme::TIGHT).text_size(theme::SMALL).text_color(color).child(text);
        v_flex()
            .flex_none()
            .w_full()
            .items_center()
            .px(px(28.))
            .pb(theme::PAGE)
            .child(
                v_flex()
                    .w_full()
                    .max_w(theme::MEASURE)
                    .gap(theme::CLOSE)
                    .children(needs)
                    .children(queue)
                    .child(field)
                    .children(self.error.clone().map(|e| small(e, theme.danger)))
                    .children(hint.map(|hint| small(hint, theme.muted_foreground))),
            )
            .into_any_element()
    }
}
