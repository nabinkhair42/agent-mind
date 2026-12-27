//! The questions of an agent that the person answers here, one after the other as in Codex, and the ways to go on with a plan.

use super::pieces::small_button;
use crate::theme;

use crate::ui::{parts, secret};
use agentmind_desktop::graph::{AskedQuestion, Said};
use gpui_kit::accesskit::Toggled;
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectUp};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

/// What the person said to all of them.
pub struct Answered(pub Vec<Said>);

pub struct Asking {
    /// The name of the question, see `Permission`.
    pub id: String,
    asks: Vec<AskedQuestion>,
    said: Vec<Said>,
    /// They can be answered here, not only read.
    open: bool,
    /// The one that is shown.
    at: usize,
    /// The choice that the keyboard is on.
    lit: Option<usize>,
    words: Entity<InputState>,
    focus: FocusHandle,
    /// The answers are on their way.
    pub sent: bool,
    _watch: Subscription,
}

/// What the person has said to a question that they left without an answer.
pub struct Unsent {
    session: String,
    id: String,
    asks: Vec<AskedQuestion>,
    said: Vec<Said>,
    at: usize,
}

/// So many of them are kept, for as long as AgentMind runs.
const UNSENT: usize = 10;

impl EventEmitter<Answered> for Asking {}

impl Asking {
    pub fn new(id: String, asks: Vec<AskedQuestion>, open: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = cx.new(|cx| InputState::new(window, cx));
        let watch = cx.subscribe_in(&words, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.next(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let said = vec![Said::default(); asks.len()];
        let mut asking = Self {
            id,
            asks,
            said,
            open,
            at: 0,
            lit: None,
            words,
            focus: cx.focus_handle().tab_stop(true),
            sent: false,
            _watch: watch,
        };
        asking.turn(0, window, cx);
        asking
    }

    /// Goes on where the person left it, and leaves it there once it is not on the page any more.
    pub fn keeps(
        mut self,
        session: String,
        all: Rc<RefCell<Vec<Unsent>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let before = all.borrow().iter().position(|one| one.session == session && self.asks(&one.id, &one.asks, true));
        if let Some(one) = before.map(|ix| all.borrow_mut().remove(ix)) {
            self.said = one.said;
            self.turn(one.at, window, cx);
        }
        cx.on_release(move |this, cx| {
            if this.sent || !this.open {
                return;
            }
            this.said[this.at] = this.now(cx);
            let (id, asks, said) = (this.id.clone(), this.asks.clone(), this.said.clone());
            let mut all = all.borrow_mut();
            all.truncate(UNSENT - 1);
            all.insert(0, Unsent { session: session.clone(), id, asks, said, at: this.at });
        })
        .detach();
        self
    }

    /// Whether it is about this question.
    pub fn asks(&self, id: &str, asks: &[AskedQuestion], open: bool) -> bool {
        self.id == id && self.open == open && self.asks == asks
    }

    /// The keyboard goes to the choices, or to the words where there are none.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asks[self.at].choices.is_empty() {
            self.words.update(cx, |words, cx| words.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) || self.words.focus_handle(cx).contains_focused(window, cx)
    }

    /// Shows one of them, with what was said to it before.
    fn turn(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        (self.at, self.lit) = (at, self.said[at].picks.first().copied());
        let hint = match (self.is_plan(), self.asks[at].choices.is_empty()) {
            (true, _) => "Or keep planning: say what to change",
            (false, true) => "Your answer",
            (false, false) => "Something else",
        };
        let said = self.said[at].words.clone();
        self.words.update(cx, |words, cx| {
            words.set_placeholder(hint, window, cx);
            words.set_value(said, window, cx);
        });
        cx.notify();
    }

    fn is_plan(&self) -> bool {
        self.asks[self.at].text.is_empty()
    }

    /// What is said to the present one, with the words as they stand there. They take the place of a single choice.
    fn now(&self, cx: &App) -> Said {
        let words: String = self.words.read(cx).value().trim().into();
        let keeps = self.asks[self.at].many || words.is_empty();
        Said { picks: if keeps { self.said[self.at].picks.clone() } else { Vec::new() }, words }
    }

    fn pick(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let one = &self.asks[self.at];
        if self.sent || !self.open || ix >= one.choices.len() {
            return;
        }
        self.lit = Some(ix);
        let picks = &mut self.said[self.at].picks;
        if !one.many {
            *picks = vec![ix];
            self.words.update(cx, |words, cx| words.set_value("", window, cx));
            // All of several go out together, so the last click leaves time to look at them again.
            if self.asks.len() == 1 || self.at + 1 < self.asks.len() {
                return self.next(window, cx);
            }
            return cx.notify();
        }
        match picks.iter().position(|pick| *pick == ix) {
            Some(at) => drop(picks.remove(at)),
            None => picks.push(ix),
        }
        picks.sort_unstable();
        cx.notify();
    }

    /// Goes on to the next one, or answers after the last.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let said = self.now(cx);
        let last = self.at + 1 == self.asks.len();
        if self.sent || !(self.asks[self.at].takes(&said) || !self.open && !last) {
            return;
        }
        self.said[self.at] = said;
        if self.at + 1 < self.asks.len() {
            self.turn(self.at + 1, window, cx);
            return self.focus(window, cx);
        }
        self.sent = true;
        cx.emit(Answered(self.said.clone()));
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.at.checked_sub(1).filter(|_| !self.sent) {
            self.said[self.at] = self.now(cx);
            self.turn(before, window, cx);
            self.focus(window, cx);
        }
    }

    /// With the arrows, and from the last choice into the words.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (last, own) = (self.asks[self.at].choices.len() - 1, self.asks[self.at].own);
        self.lit = Some(match self.lit {
            None if back => last,
            None => 0,
            Some(ix) if back => ix.checked_sub(1).unwrap_or(last),
            Some(ix) if ix == last && own => {
                self.words.update(cx, |words, cx| words.focus(window, cx));
                ix
            }
            Some(ix) => (ix + 1) % (last + 1),
        });
        cx.notify();
    }

    /// A number goes to its choice and Enter takes it, so that somebody who only began to write answers nothing by mistake.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        let number = key.key.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let many = self.asks[self.at].many;
        match (number.filter(|ix| *ix < self.asks[self.at].choices.len()), self.lit) {
            (Some(ix), _) if many => self.pick(ix, window, cx),
            (Some(ix), _) => self.lit = Some(ix),
            (None, Some(ix)) if many && key.key == "space" => self.pick(ix, window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Enter: several choices are taken one by one before, and a single one with this.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.lit {
            Some(_) if self.asks[self.at].many && !self.said[self.at].picks.is_empty() => self.next(window, cx),
            Some(ix) if !self.said[self.at].picks.contains(&ix) => self.pick(ix, window, cx),
            _ => self.next(window, cx),
        }
    }

    /// A choice as a card that is all one button, after the choice cards of Tallwatch. Where it can only be read, it is a
    /// plain line.
    fn row(&self, ix: usize, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (one, theme) = (&self.asks[self.at], cx.theme());
        let (choice, picked) = (&one.choices[ix], self.said[self.at].picks.contains(&ix));
        let keys = self.focus.is_focused(window);
        let label =
            if choice.about.is_empty() { choice.name.clone() } else { format!("{}, {}", choice.name, choice.about) };
        let about = (!choice.about.is_empty()).then(|| {
            let quiet = div().text_size(theme::SMALL).text_color(theme.muted_foreground);
            quiet.child(secret::whole("choice-about", &choice.about, cx))
        });
        let (name, advised) = advised(&choice.name);
        let name = h_flex()
            .flex_wrap()
            .gap_x(theme::CLOSE)
            .child(div().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::whole("choice", name, cx)))
            .children(advised.then(|| {
                div()
                    .px(theme::ROW_SIDE)
                    .rounded(theme::SMALL_RADIUS)
                    .bg(theme.sidebar_accent)
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .child("Recommended")
            }));
        let words = v_flex().flex_1().min_w_0().child(name).children(about);
        let row = h_flex().id(("answer", ix)).flex_none().items_start().gap(theme::NEAR).aria_label(label);
        if !self.open {
            return row.role(Role::ListItem).py(theme::TIGHT).child(words).test_support();
        }
        card(row, picked, keys && self.lit == Some(ix), cx)
            .py(theme::CLOSE)
            .role(if one.many { Role::CheckBox } else { Role::RadioButton })
            .aria_toggled(if picked { Toggled::True } else { Toggled::False })
            .when(keys && self.lit == Some(ix), |d| d.aria_active_descendant())
            .when(!self.sent, |d| d.hover(|d| d.border_color(theme.muted_foreground)))
            .child(mark(one.many, picked, cx))
            .child(words)
            // A number only works while the keyboard is here.
            .children((keys && ix < 9).then(|| parts::cap((ix + 1).to_string(), cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx)))
            .test_support()
    }

    /// Which of several this is, between the ways to the others.
    fn place(&self, said: &Said, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (at, count) = (self.at, self.asks.len());
        let on = at + 1 < count && (!self.open || self.asks[at].takes(said));
        let way = |id: &'static str, icon: IconName, name: &'static str, works: bool| {
            parts::small(parts::icon(id, icon, name)).w(theme::SMALL_BUTTON).disabled(self.sent || !works)
        };
        (count > 1).then(|| {
            h_flex()
                .flex_none()
                // As high as the first line of the question, so that a short one takes no more room.
                .h(theme::CODE_LINE)
                .mr(-theme::ROW_SIDE)
                .text_size(theme::SMALL)
                .text_color(cx.theme().muted_foreground)
                .font_features(theme::numbers())
                .child(
                    way("back", IconName::ChevronLeft, "Question before", at > 0)
                        .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                )
                .child(format!("{} of {count}", at + 1))
                .child(
                    way("on", IconName::ChevronRight, "Next question", on)
                        .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
                )
        })
    }
}

/// The name of a choice without the word that agents write behind the one they would take, and whether it was there.
fn advised(name: &str) -> (&str, bool) {
    match name.trim_end().strip_suffix("(Recommended)").map(str::trim_end) {
        Some(rest) if !rest.is_empty() => (rest, true),
        _ => (name, false),
    }
}

fn card<T: Styled>(row: T, picked: bool, lit: bool, cx: &App) -> T {
    let theme = cx.theme();
    let line = match (lit, picked) {
        (true, _) => theme.ring,
        (_, true) => theme.ring.opacity(0.5),
        _ => theme.input,
    };
    row.px(theme::NEAR).rounded(theme::RADIUS).border_1().border_color(line).bg(if picked {
        theme.ring.opacity(0.08)
    } else {
        theme.popover
    })
}

/// The round sign of one choice, or the square one of several.
fn mark(many: bool, picked: bool, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let inside = match (picked, many) {
        (false, _) => None,
        (_, true) => Some(Icon::new(IconName::Check).with_size(theme::MARK).into_any_element()),
        (_, false) => Some(div().size(theme::ROW_SIDE).rounded_full().bg(theme.primary_foreground).into_any_element()),
    };
    h_flex()
        .flex_none()
        .mt(px(2.))
        .size(theme::ICON)
        .justify_center()
        .rounded(if many { theme::SMALL_RADIUS } else { theme::ICON / 2. })
        .border_1()
        .border_color(if picked { theme.primary } else { theme.muted_foreground.opacity(0.6) })
        .when(picked, |d| d.bg(theme.primary).text_color(theme.primary_foreground))
        .children(inside)
}

impl Render for Asking {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (one, said) = (&self.asks[self.at], self.now(cx));
        let (count, last) = (self.asks.len(), self.at + 1 == self.asks.len());
        let head = (!one.text.is_empty()).then(|| {
            let text = div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .line_height(theme::CODE_LINE)
                .child(secret::whole("question", &one.text, cx));
            h_flex()
                .items_start()
                .gap(theme::APART)
                .pb(theme::TIGHT)
                .text_size(theme::READING)
                .child(text)
                .children(self.place(&said, cx))
        });
        let choices = (!one.choices.is_empty()).then(|| {
            let role = match (self.open, one.many) {
                (false, _) => Role::List,
                (_, true) => Role::Group,
                (_, false) => Role::RadioGroup,
            };
            let list = v_flex()
                .id("answers")
                .role(role)
                .aria_label(if one.text.is_empty() { "Go on with the plan".into() } else { one.text.clone() })
                .max_h(theme::MODELS_MENU.min(window.viewport_size().height * theme::CHOICES_SHARE))
                .overflow_y_scroll()
                .gap(theme::ROW_SIDE)
                .children((0..one.choices.len()).map(|ix| self.row(ix, window, cx)));
            list.when(self.open, |d| {
                d.key_context("PopupMenu")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &SelectUp, window, cx| this.step(true, window, cx)))
                    .on_action(cx.listener(|this, _: &SelectDown, window, cx| this.step(false, window, cx)))
                    .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.back(window, cx)))
                    .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
                    .on_key_down(cx.listener(Self::key))
            })
        });
        // The last card. Its sign says that own words take the place of a choice, or stand beside several.
        let words = (one.own && self.open).then(|| {
            let (own, writes) = (!said.words.is_empty(), self.words.focus_handle(cx).is_focused(window));
            let field = Input::new(&self.words)
                .id("own-words")
                .aria_label("Your own words")
                .appearance(false)
                .small()
                .flex_1()
                .min_w_0()
                .px_0()
                .disabled(self.sent);
            card(h_flex(), own, writes, cx)
                .gap(theme::NEAR)
                .py(px(5.))
                .children((!one.choices.is_empty()).then(|| div().mt(px(-2.)).child(mark(one.many, own, cx))))
                .child(field)
        });
        // The click on a choice answers a single question, so there is nothing to press before own words are there.
        let presses = one.many || one.choices.is_empty() || one.optional || !said.words.is_empty() || count > 1 && last;
        let press = match (one.optional && said == Said::default(), last) {
            (true, _) => "Skip",
            _ if one.text.is_empty() => "Keep planning",
            (_, false) => "Next",
            (_, true) if count > 1 => "Send answers",
            (_, true) => "Answer",
        };
        let foot = (self.open && presses).then(|| {
            let press = small_button("answer-it", press, cx)
                .primary()
                .disabled(self.sent || !one.takes(&said))
                .on_click(cx.listener(|this, _, window, cx| this.next(window, cx)));
            h_flex().justify_end().pt(px(2.)).child(press)
        });
        v_flex()
            .gap(theme::ROW_SIDE)
            .text_size(theme::BODY)
            .children(head)
            .children(choices)
            .children(words)
            .children(foot)
    }
}

#[cfg(test)]
mod tests;
