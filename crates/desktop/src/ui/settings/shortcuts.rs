//! The keyboard shortcuts of the main features. A click on one records the next keys.

use super::super::parts;
use super::super::shortcuts::{self, FEATURES, Feature};
use super::{Page, card, heading, say};
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub struct Shortcuts {
    focus: FocusHandle,
    /// The feature whose keys come next. No key does anything else meanwhile.
    records: Option<(&'static str, Subscription)>,
    /// Why a feature could not have the keys.
    refused: Option<(&'static str, String)>,
}

impl Shortcuts {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), records: None, refused: None }
    }

    fn record(&mut self, feature: &'static Feature, window: &mut Window, cx: &mut Context<Self>) {
        // A click leaves the keyboard in the sidebar, whose row would then look like the one that takes the keys.
        if !self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        let this = cx.weak_entity();
        let hears = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let _ = this.update(cx, |this, cx| this.pressed(feature, &event.keystroke, cx));
        });
        (self.records, self.refused) = (Some((feature.name, hears)), None);
        cx.notify();
    }

    fn pressed(&mut self, feature: &'static Feature, keys: &Keystroke, cx: &mut Context<Self>) {
        let alone = keys.modifiers == Modifiers::none();
        match keys.key.as_str() {
            "escape" if alone => self.stop(cx),
            "backspace" if alone => self.show(feature, shortcuts::choose(feature, None, cx), cx),
            _ => self.show(feature, shortcuts::choose(feature, Some(keys), cx), cx),
        }
    }

    /// After a refusal the next keys count.
    fn show(&mut self, feature: &'static Feature, done: Result<(), String>, cx: &mut Context<Self>) {
        match done {
            Ok(()) => self.changed(cx),
            Err(why) => self.refused = Some((feature.name, why)),
        }
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        shortcuts::save(cx);
        self.stop(cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        (self.records, self.refused) = (None, None);
        cx.notify();
    }

    fn row(&self, feature: &'static Feature, cx: &mut Context<Self>) -> AnyElement {
        let (name, theme) = (feature.name, cx.theme());
        let records = self.records.as_ref().is_some_and(|(one, _)| *one == name);
        let keys = parts::keys(feature.action, cx);
        let said = keys.as_ref().map_or("Not set".into(), Kbd::format);
        let quiet = |words: &'static str| div().text_color(theme.muted_foreground).child(words);
        let face = match &keys {
            _ if records => quiet("Press the keys").into_any_element(),
            Some(keys) => parts::caps(keys, cx).into_any_element(),
            None => quiet("Not set").into_any_element(),
        };
        let button = Button::new(SharedString::from(format!("keys-{name}")))
            .ghost()
            .h(theme::SMALL_BUTTON)
            .px(theme::CLOSE)
            .rounded(theme::RADIUS)
            .text_size(theme::BODY)
            .font_weight(FontWeight::NORMAL)
            .when(records, |button| button.border_1().border_color(theme.ring))
            .accessibility_label(if records { format!("{name}: press the keys") } else { format!("{name}: {said}") })
            .child(face)
            .on_click(cx.listener(move |this, _, window, cx| this.record(feature, window, cx)));
        let field = div()
            .flex_none()
            .when(records, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.stop(cx))))
            .child(button);
        let reset = (shortcuts::is_changed(feature, cx) && !records).then(|| {
            parts::small(parts::quiet(SharedString::from(format!("reset-{name}")), "Reset"))
                .text_color(theme.muted_foreground)
                .accessibility_label(format!("Reset {name}"))
                .on_click(cx.listener(move |this, _, _, cx| this.show(feature, shortcuts::reset(feature, cx), cx)))
        });
        let why = self.refused.as_ref().filter(|(one, _)| *one == name);
        let why = why.map(|(_, why)| say(SharedString::from(format!("why-{name}")), Err(why.clone().into()), cx));
        h_flex()
            .min_h(theme::SHORTCUT_ROW)
            .gap(theme::CLOSE)
            // The caps, and not their button, end where every other control does.
            .mr(-theme::CLOSE)
            .child(v_flex().flex_1().min_w_0().child(name).children(why))
            .children(reset)
            .child(field)
            .into_any_element()
    }
}

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let all = shortcuts::any_changed(cx).then(|| {
            let button =
                parts::small(parts::normal("reset-all", "Reset all")).on_click(cx.listener(|this, _, _, cx| {
                    shortcuts::reset_all(cx);
                    this.changed(cx)
                }));
            div().absolute().top(theme::NEAR).right_0().child(button)
        });
        let cards = FEATURES.map(|(group, features)| {
            let rows: Vec<_> = features.iter().map(|feature| self.row(feature, cx)).collect();
            card(group, None, rows, None, cx)
        });
        v_flex()
            .track_focus(&self.focus)
            .child(div().relative().child(heading(Page::Shortcuts, cx)).children(all))
            .child(v_flex().gap(theme::NEAR).children(cards))
    }
}
