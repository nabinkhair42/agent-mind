//! The questions of an agent that the person answers here, one after the other as in Codex, and the ways to go on with a plan.

use super::pieces::small_button;
use crate::theme;
use crate::ui::popup::menu_row;
use crate::ui::{parts, secret};
use agentmind_desktop::graph::{AskedQuestion, Said};
use gpui_kit::accesskit::Toggled;
use gpui_kit::base::actions::{Confirm, SelectDown, SelectLeft, SelectUp};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// What the person said to all of them.
pub struct Answered(pub Vec<Said>);

pub struct Asking {
    /// The name of the question, see `Permission`.
    pub id: String,
    asks: Vec<AskedQuestion>,
    said: Vec<Said>,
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

impl EventEmitter<Answered> for Asking {}

impl Asking {
    pub fn new(id: String, asks: Vec<AskedQuestion>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        (self.at, self.lit) = (at, None);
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
        if self.sent || ix >= one.choices.len() {
            return;
        }
        self.lit = Some(ix);
        let picks = &mut self.said[self.at].picks;
        if !one.many {
            *picks = vec![ix];
            self.words.update(cx, |words, cx| words.set_value("", window, cx));
            return self.next(window, cx);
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
        if self.sent || !self.asks[self.at].takes(&said) {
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
            Some(ix) if !self.asks[self.at].many || self.said[self.at].picks.is_empty() => self.pick(ix, window, cx),
            _ => self.next(window, cx),
        }
    }

    fn row(&self, ix: usize, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (one, theme) = (&self.asks[self.at], cx.theme());
        let (choice, picked) = (&one.choices[ix], self.said[self.at].picks.contains(&ix));
        let lit = self.lit == Some(ix) && self.focus.is_focused(window);
        let label =
            if choice.about.is_empty() { choice.name.clone() } else { format!("{}, {}", choice.name, choice.about) };
        let about = (!choice.about.is_empty()).then(|| {
            let quiet = div().text_size(theme::SMALL).text_color(theme.muted_foreground);
            quiet.child(secret::whole("choice-about", &choice.about, cx))
        });
        let light = theme.sidebar_accent;
        menu_row(h_flex().id(("answer", ix)))
            .flex_none()
            .h_auto()
            .min_h(theme::NAV_ROW)
            .py(theme::TIGHT)
            .items_start()
            .gap(theme::CLOSE)
            .role(if one.many { Role::CheckBox } else { Role::RadioButton })
            .aria_label(label)
            .aria_toggled(if picked { Toggled::True } else { Toggled::False })
            .when(lit, |d| d.bg(light).aria_active_descendant())
            .when(!self.sent, |d| d.hover(move |d| d.bg(light)))
            .child(parts::cap((ix + 1).to_string(), cx))
            .child(v_flex().flex_1().min_w_0().child(secret::whole("choice", &choice.name, cx)).children(about))
            .children(picked.then(|| Icon::new(IconName::Check).with_size(theme::SMALL_ICON).flex_none()))
            .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx)))
            .test_support()
    }
}

impl Render for Asking {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let one = &self.asks[self.at];
        let (count, theme) = (self.asks.len(), cx.theme());
        let place = (count > 1).then(|| {
            let quiet = div().flex_none().text_size(theme::SMALL).text_color(theme.muted_foreground);
            quiet.child(format!("{} of {count}", self.at + 1))
        });
        let head = (!one.text.is_empty()).then(|| {
            let text = div().flex_1().min_w_0().child(secret::whole("question", &one.text, cx));
            h_flex().items_start().gap(theme::CLOSE).text_size(theme::BODY).child(text).children(place)
        });
        let choices = (!one.choices.is_empty()).then(|| {
            v_flex()
                .id("answers")
                .role(if one.many { Role::Group } else { Role::RadioGroup })
                .aria_label(if one.text.is_empty() { "Go on with the plan".into() } else { one.text.clone() })
                .key_context("PopupMenu")
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &SelectUp, window, cx| this.step(true, window, cx)))
                .on_action(cx.listener(|this, _: &SelectDown, window, cx| this.step(false, window, cx)))
                .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.back(window, cx)))
                .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
                .on_key_down(cx.listener(Self::key))
                .max_h(theme::MODELS_MENU.min(window.viewport_size().height * theme::MENU_SHARE))
                .overflow_y_scroll()
                // The numbers stand where the text above begins.
                .mx(-theme::CLOSE)
                .text_size(theme::BODY)
                .children((0..one.choices.len()).map(|ix| self.row(ix, window, cx)))
        });
        let words = one
            .own
            .then(|| Input::new(&self.words).id("own-words").aria_label("Your own words").small().disabled(self.sent));
        let said = self.now(cx);
        // A click on a choice answers at once, so there is nothing to press before own words are there.
        let presses = one.many || one.choices.is_empty() || one.optional || !said.words.is_empty();
        let press = match (one.optional && said == Said::default(), self.at + 1 < count) {
            (true, _) => "Skip",
            _ if one.text.is_empty() => "Keep planning",
            (_, true) => "Next",
            (_, false) => "Answer",
        };
        let ready = one.takes(&said);
        let foot = (presses || self.at > 0).then(|| {
            let back = (self.at > 0).then(|| {
                small_button("back", "Back", cx)
                    .disabled(self.sent)
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
            });
            let press = presses.then(|| {
                small_button("answer-it", press, cx)
                    .primary()
                    .disabled(self.sent || !ready)
                    .on_click(cx.listener(|this, _, window, cx| this.next(window, cx)))
            });
            h_flex().justify_end().gap(theme::CLOSE).children(back).children(press)
        });
        v_flex().gap(theme::CLOSE).children(head).children(choices).children(words).children(foot)
    }
}

#[cfg(test)]
mod tests;
