//! What is left of each subscription, above the numbers of the page Usage.

use super::super::super::panel;
use super::sign;
use crate::theme;
use agentmind_desktop::app::{Allowance, Span};
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

/// One card for each agent that says it.
pub fn cards(all: Vec<&Allowance>, now: i64, cx: &App) -> Vec<impl IntoElement + use<>> {
    all.into_iter().map(|left| card(left, now, cx)).collect()
}

fn card(left: &Allowance, now: i64, cx: &App) -> impl IntoElement + use<> {
    let quiet = cx.theme().muted_foreground;
    let name = words::agent(Some(left.agent)).unwrap_or_default();
    let told = words::told(left, now).map(|told| div().flex_none().text_size(theme::SMALL).text_color(quiet).child(told));
    let title = h_flex().min_w_0().gap(theme::CLOSE).child(sign(Some(left.agent), cx)).child(div().truncate().font_weight(FontWeight::MEDIUM).child(name));
    panel::card(cx)
        .id(SharedString::from(format!("left-{}", left.agent.name())))
        .role(Role::Group)
        .aria_label(format!("What is left of {name}"))
        .flex_1()
        .min_w(theme::LEFT_CARD)
        .p(theme::APART)
        .gap(theme::NEAR)
        .child(h_flex().justify_between().gap(theme::NEAR).child(title).children(told))
        .children(left.windows.iter().map(|window| row(window, now, cx)))
        .test_support()
}

fn row(window: &Span, now: i64, cx: &App) -> Div {
    let theme = cx.theme();
    let words = h_flex()
        .flex_wrap()
        .justify_between()
        .gap_x(theme::NEAR)
        .child(words::span(window.minutes))
        .child(div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(words::used(window, now)));
    // An empty bar would say that nothing is used.
    let bar = window.used.map(|used| {
        let used = div().h_full().rounded_full().bg(theme::filling(used, theme)).w(relative(used.min(100) as f32 / 100.));
        div().h(theme::TIGHT).rounded_full().bg(theme.muted).child(used)
    });
    v_flex().gap(theme::ROW_SIDE).child(words).children(bar)
}
