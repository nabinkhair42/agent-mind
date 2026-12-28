//! What is left of each subscription, above the numbers of the page Usage.

use super::super::super::panel;
use super::super::named;
use super::sign;
use crate::theme;
use agentmind_desktop::app::{Allowance, Span};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

/// One panel for each agent that says it.
pub fn cards(all: Vec<&Allowance>, now: i64, cx: &App) -> Vec<AnyElement> {
    // Always a grid of three, so one alone is as wide as each of three. In a narrow window fewer fit.
    let empty = if all.is_empty() { 0 } else { 2 };
    let empty = (0..empty).map(|_| div().flex_1().min_w(theme::LEFT_CARD).px(theme::TIGHT).into_any_element());
    all.into_iter().map(|left| card(left, now, cx).into_any_element()).chain(empty).collect()
}

fn card(left: &Allowance, now: i64, cx: &App) -> impl IntoElement + use<> {
    let name = words::with_account(words::agent(Some(left.agent)).unwrap_or_default(), left.account.as_ref());
    let [id, label] = [format!("left-{name}"), format!("What is left of {name}")];
    let told = words::told(left, now).map(|told| div().flex_none().child(told).into_any_element());
    let title =
        h_flex().min_w_0().gap(theme::CLOSE).child(sign(Some(left.agent), cx)).child(div().truncate().child(name));
    let rows = left.windows.iter().map(|window| row(window, now, cx));
    panel::tray(cx)
        .id(SharedString::from(id))
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w(theme::LEFT_CARD)
        .child(named(title, told, cx))
        // Beside a panel with more rows it is as high as that one.
        .child(panel::surface(cx).flex_1().p(theme::NEAR).gap(theme::NEAR).children(rows))
        .test_support()
}

fn row(window: &Span, now: i64, cx: &App) -> Div {
    let theme = cx.theme();
    let words = h_flex().flex_wrap().justify_between().gap_x(theme::NEAR).child(words::span(window.minutes)).child(
        div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(words::used(window, now)),
    );
    // An empty bar would say that nothing is used.
    let bar = window.used.map(|used| {
        let used =
            div().h_full().rounded_full().bg(theme::filling(used, theme)).w(relative(used.min(100) as f32 / 100.));
        div().h(theme::TIGHT).rounded_full().bg(theme.muted).child(used)
    });
    v_flex().gap(theme::ROW_SIDE).child(words).children(bar)
}
