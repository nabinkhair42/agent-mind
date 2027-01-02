//! The page Needs you: one card for each session that asks, with what the page of that session shows for it.

use super::composer::{self, Around, Question, Went};
use super::preview::here;
use super::{Down, Open, OpenSession, Shared, Up, header, now, panel, parts, secret};
use crate::theme;
use agentmind_desktop::board::{self, Column};
use agentmind_desktop::graph::{Doing, Session, State};
use agentmind_desktop::live::Live;
use agentmind_desktop::needs_you::{Chosen, SEE, asking};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Once it is not on screen: nothing is followed any more.
pub struct NeedsYou {
    shared: Shared,
    focus: FocusHandle,
    /// Those of the board's column, as the window knows them.
    sessions: Vec<Arc<Session>>,
    cards: HashMap<String, Card>,
    /// Their order on the page: of `sessions`, without those answered here.
    shown: Vec<String>,
    chosen: Chosen,
    /// What the person answered here, by session. Its card stays away until the session asks something else.
    answered: HashMap<String, String>,
    seen: bool,
    /// Sessions of other devices are there, see `Board::device`.
    several: bool,
    scroll: ScrollHandle,
    /// Draws the page again once the chosen card may take a key.
    waking: Task<()>,
}

struct Card {
    question: Entity<Question>,
    /// At the start of the chosen card, so that Tab goes on into it.
    entry: FocusHandle,
    _following: Task<()>,
    _went: Subscription,
}

impl EventEmitter<OpenSession> for NeedsYou {}

impl Focusable for NeedsYou {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NeedsYou {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            focus: cx.focus_handle().tab_stop(true),
            sessions: Vec::new(),
            cards: HashMap::new(),
            shown: Vec::new(),
            chosen: Chosen::default(),
            answered: HashMap::new(),
            seen: false,
            several: false,
            scroll: ScrollHandle::new(),
            waking: Task::ready(()),
        }
    }

    /// `listed` are the sessions of the sidebar and the board.
    pub fn show(&mut self, listed: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        self.sessions = asking(listed, now());
        self.several = listed.iter().any(|s| s.computer.is_some());
        self.answered.retain(|id, _| self.sessions.iter().any(|s| s.id == *id));
        if self.seen {
            self.follow(window, cx);
        }
        self.arrange(cx);
    }

    /// The person came to the page, or left it. Only then are the sessions followed.
    pub fn watch(&mut self, seen: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.seen == seen {
            return;
        }
        self.seen = seen;
        if !seen {
            self.cards.clear();
            self.answered.clear();
            self.shown.clear();
            return cx.notify();
        }
        self.follow(window, cx);
        self.arrange(cx);
        let first = self.shown.first().cloned();
        let asks = first.as_ref().and_then(|id| self.asks(id, cx));
        self.chosen.choose(first, asks, Some(Instant::now()));
        self.changed(cx);
    }

    /// Reads what each card needs in the background, for the sessions that ask only.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cards.retain(|id, _| self.sessions.iter().any(|s| s.id == *id));
        for session in &self.sessions {
            if let Some(card) = self.cards.get(&session.id) {
                card.question.update(cx, |question, _| question.of(session));
                continue;
            }
            let question = cx.new(|_| Question::new(self.shared.clone()));
            question.update(cx, |question, _| question.of(session));
            let id = session.id.clone();
            let went = cx.subscribe_in(&question, window, move |this, _, went: &Went, window, cx| match went {
                Went::Answered(asked) => this.gone(&id, asked.clone(), cx),
                Went::AllowOnce(text) => composer::allow_once(&this.shared, id.clone(), text.clone(), window, cx),
                Went::GaveBack => this.focus.focus(window, cx),
            });
            let (backend, id, weak) = (self.shared.backend.clone(), session.id.clone(), question.downgrade());
            let following = cx.spawn(async move |_, cx| {
                let (tell, told) = async_channel::unbounded();
                let _following = backend.follow(&id, move |live| drop(tell.try_send(live)));
                while let Ok(mut live) = told.recv().await {
                    while let Ok(newer) = told.try_recv() {
                        live = newer;
                    }
                    let shown = weak.update(cx, |question, cx| take(question, live, cx));
                    if shown.is_err() {
                        return;
                    }
                }
            });
            cx.observe(&question, |this, _, cx| this.changed(cx)).detach();
            let entry = cx.focus_handle().tab_stop(true);
            self.cards.insert(session.id.clone(), Card { question, entry, _following: following, _went: went });
        }
    }

    /// The person answered this here: its card goes, and the next one is chosen.
    fn gone(&mut self, id: &str, asked: String, cx: &mut Context<Self>) {
        self.answered.insert(id.into(), asked);
        self.arrange(cx);
    }

    fn asks(&self, id: &str, cx: &App) -> Option<String> {
        self.cards.get(id)?.question.read(cx).now_asks().map(str::to_string)
    }

    fn hidden(&self, id: &str, cx: &App) -> bool {
        self.answered.get(id).is_some_and(|asked| self.asks(id, cx).is_none_or(|now| now == *asked))
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let new: Vec<String> = self.sessions.iter().map(|s| s.id.clone()).filter(|id| !self.hidden(id, cx)).collect();
        self.chosen.follow(&self.shown, &new, Instant::now());
        self.shown = new;
        self.changed(cx);
    }

    /// A card shows something else: when it is the chosen one, it waits to be seen.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let answered = self.shown.iter().any(|id| self.hidden(id, cx));
        if answered {
            return self.arrange(cx);
        }
        let asks = self.chosen.id.clone().and_then(|id| self.asks(&id, cx));
        self.chosen.asks(asks.as_deref(), Instant::now());
        self.cards.iter().for_each(|(id, card)| {
            let chosen = self.chosen.id.as_ref() == Some(id);
            card.question.update(cx, |question, cx| question.choose(chosen, cx));
        });
        self.wake(cx);
        cx.notify();
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if self.chosen.takes_keys(Instant::now()) {
            return;
        }
        self.waking = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEE).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        });
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let at = self.chosen.id.as_ref().and_then(|id| self.shown.iter().position(|one| one == id));
        let next = match at {
            Some(at) => at.checked_add_signed(by).filter(|next| *next < self.shown.len()),
            None => (!self.shown.is_empty()).then_some(0),
        };
        let Some(next) = next else { return };
        let id = self.shown[next].clone();
        let asks = self.asks(&id, cx);
        self.chosen.choose(Some(id), asks, None);
        self.scroll.scroll_to_item(next);
        self.changed(cx);
    }

    /// Enter does what the blue button of the chosen card does, once it may take a key.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chosen.id.clone().filter(|_| self.chosen.takes_keys(Instant::now())) else { return };
        let (Some(session), Some(card)) = (self.session(&id), self.cards.get(&id)) else { return };
        let question = card.question.clone();
        if !question.read(cx).answerable(&session) {
            return cx.emit(OpenSession { id, hit: None });
        }
        question.update(cx, |question, cx| question.press(&session, window, cx));
    }

    /// Tab leads from the cards into the chosen one, first into its choices, and Escape from there back to the cards.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, here) = (&event.keystroke, self.focus.is_focused(window));
        if key.key == "escape" && !here && self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        } else if key.key == "tab" && !key.modifiers.modified() && here {
            let Some(card) = self.chosen.id.as_ref().and_then(|id| self.cards.get(id)) else { return };
            if !card.question.update(cx, |question, cx| question.focus_answers(window, cx)) {
                card.entry.focus(window, cx);
                window.focus_next(cx);
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.sessions.iter().find(|s| s.id == id).cloned()
    }

    #[cfg(test)]
    pub fn shown(&self) -> &[String] {
        &self.shown
    }

    #[cfg(test)]
    pub fn chosen(&self) -> Option<&str> {
        self.chosen.id.as_deref()
    }

    #[cfg(test)]
    pub fn question(&self, id: &str) -> Entity<Question> {
        self.cards[id].question.clone()
    }

    fn card(&self, ix: usize, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session(id)?;
        let (question, entry) = self.cards.get(id).map(|card| (card.question.clone(), card.entry.clone()))?;
        let chosen = self.chosen.id.as_deref() == Some(id);
        let open = words::sending(&session).is_ok();
        let around = Around { above_queue: false, open, may_take: false };
        let asked = question.update(cx, |question, cx| question.card(&session, &around, window, cx));
        let theme = cx.theme();
        let (quiet, ring, strong) = (theme.muted_foreground, theme.ring, theme.foreground);
        let answerable = question.read(cx).answerable(&session);
        // In the words of the session's own page, see `Composer::render`.
        let why = match words::sending(&session) {
            _ if answerable => None,
            Err(why) => Some(why),
            // What it asks stands above already.
            Ok(_) if session.state == State::NeedsYou && !session.ours && session.attach.is_none() => {
                Some(words::answer_there(&session))
            }
            Ok(_) => words::notice(&session).map(|notice| notice.whole),
        };
        let failed = session.failed.as_deref().filter(|_| session.needs_you.is_none());
        let told = asked.is_none().then(|| {
            let refused = failed.map(|why| composer::refusal(why, &session));
            // What the board's card says, and for a failed turn its reason.
            let said = match board::said(&session, Column::NeedsYou) {
                _ if failed.is_some() => "",
                said => said,
            };
            let said = if said.trim().is_empty() {
                secret::line("needs", words::needs(&session).unwrap_or_default(), cx).into_any_element()
            } else {
                secret::lines("said", said, 3, cx).into_any_element()
            };
            v_flex()
                .id("told")
                .test_support()
                .p(theme::NEAR)
                .gap(theme::CLOSE)
                .text_size(theme::BODY)
                .child(said)
                .children(refused.map(|why| div().text_size(theme::SMALL).child(secret::whole("refused", &why, cx))))
        });
        let trouble = self.shared.drafts().problem(id).cloned().map(|why| composer::problem(why, cx));
        let opens = (!answerable).then(|| {
            let id = session.id.clone();
            let button = if chosen { parts::main("open", "Open") } else { parts::normal("open", "Open") };
            let button = parts::small(button).on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(OpenSession { id: id.clone(), hit: None });
            }));
            let why = why.map(|why| {
                let words = div().id("why").test_support().flex_1().min_w_0().text_color(quiet);
                words.child(secret::whole("why-words", &why, cx))
            });
            h_flex()
                .px(theme::NEAR)
                .pb(theme::NEAR)
                .gap(theme::CLOSE)
                .text_size(theme::SMALL)
                .children(why)
                .child(div().flex_1())
                .child(button)
        });
        let title = {
            let id = session.id.clone();
            div()
                .id("title")
                .flex_none()
                .max_w(relative(0.6))
                .truncate()
                .text_size(theme::BODY)
                .text_color(strong)
                .cursor_pointer()
                .role(Role::Link)
                .aria_label(format!("Open {}", session.title))
                .hover(|d| d.underline())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenSession { id: id.clone(), hit: None })))
                .child(secret::line("title", &session.title, cx))
        };
        // As the board names it: this device too, once a session of another one is there.
        let device = words::computer(&session).map(str::to_string).or_else(|| self.several.then(|| here(&self.shared)));
        let about: Vec<&str> = [words::agent(session.agent), Some(words::project(&session.project)), device.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let head = h_flex()
            .px(theme::CLOSE)
            .pt(theme::TIGHT)
            .pb(theme::CLOSE)
            .gap(theme::CLOSE)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .child(title)
            .child(div().flex_1().min_w_0().truncate().child(about.join(" · ")))
            .child(div().flex_none().font_features(theme::numbers()).child(words::ago(session.at, now())));
        let inner = panel::surface(cx).children(asked).children(told).children(trouble).children(opens);
        let card = panel::tray(cx)
            .id(ElementId::Name(session.id.clone().into()))
            .relative()
            .role(Role::Group)
            .aria_label(session.title.clone())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if let Some(id) = this.shown.get(ix).cloned().filter(|id| this.chosen.id.as_ref() != Some(id)) {
                        let asks = this.asks(&id, cx);
                        this.chosen.choose(Some(id), asks, None);
                        this.changed(cx);
                    }
                }),
            )
            .child(head)
            .child(inner)
            .when(chosen, |d| d.track_focus(&entry))
            .when(chosen, |d| {
                d.child(div().absolute().inset_0().rounded(theme::TRAY_RADIUS).border_2().border_color(ring))
            });
        Some(card.into_any_element())
    }
}

/// What the page of the session would show: a stop only once the turn is over, as there.
fn take(question: &mut Question, live: Live, cx: &mut Context<Question>) {
    let over = live.doing.is_none() || live.doing == Some(Doing::Asks);
    question.asks(live.permission, live.answering, cx);
    question.blocks(live.blocked.filter(|_| over), cx);
}

impl Render for NeedsYou {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.sessions.len();
        let theme = cx.theme();
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.))
            .child(div().text_size(theme::READING).font_weight(FontWeight::MEDIUM).child("Needs you"))
            .children((count > 0).then(|| {
                div()
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .font_features(theme::numbers())
                    .child(count.to_string())
            }));
        let quiet = theme.muted_foreground;
        let ids = self.shown.clone();
        let cards: Vec<AnyElement> =
            ids.iter().enumerate().filter_map(|(ix, id)| self.card(ix, id, window, cx)).collect();
        let empty = cards.is_empty().then(|| {
            div()
                .id("nothing")
                .test_support()
                .role(Role::Status)
                .pt(theme::WIDE)
                .text_size(theme::BODY)
                .text_color(quiet)
                .child("Nothing needs you now.")
        });
        v_flex()
            .id("needs-you")
            .key_context("NeedsYou")
            // Only then, because the keys of a field or of the choices belong to them.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards"))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.enter(window, cx)))
            .capture_key_down(cx.listener(Self::key))
            .size_full()
            .child(header(title, &self.shared, window, cx))
            .child(
                // The cards are its children, so that the keys can scroll to each.
                v_flex()
                    .id("cards")
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(theme::PAGE)
                    .pt(theme::WIDE)
                    .gap(theme::APART)
                    .children(
                        cards.into_iter().map(|card| div().flex_none().w_full().max_w(theme::MEASURE).child(card)),
                    )
                    .children(empty),
            )
    }
}

#[cfg(test)]
mod tests;
