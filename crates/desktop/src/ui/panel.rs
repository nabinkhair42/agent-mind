//! A grey tray around one raised surface. Everything that is a box of its own is one of these.

use crate::theme;
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn tray(cx: &App) -> Div {
    v_flex().min_w_0().p(theme::TIGHT).rounded(theme::TRAY_RADIUS).bg(cx.theme().muted)
}

pub fn surface(cx: &App) -> Div {
    let theme = cx.theme();
    // In the dark look its lighter grey is enough.
    let shadow = BoxShadow {
        color: black().opacity(0.05),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    };
    v_flex()
        .min_w_0()
        .overflow_hidden()
        .rounded(theme::SURFACE_RADIUS)
        .bg(theme.popover)
        .when(!theme.is_dark(), |d| d.shadow(vec![shadow]))
}

/// Its edge is see-through, so it also shows on the raised grey of the dark look.
pub fn card(cx: &App) -> Div {
    surface(cx).border_1().border_color(cx.theme().sidebar_accent)
}

/// "6 files +214 −18".
pub fn size(files: usize, added: usize, removed: usize, cx: &App) -> Div {
    h_flex()
        .gap(theme::CLOSE)
        .font_features(theme::numbers())
        .child(div().flex_none().child(words::count(files, "file")))
        .children((added + removed > 0).then(|| lines(added, removed, cx)))
}

/// "+214 −18".
pub fn lines(added: usize, removed: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let lines = |sign: &str, n: usize, color| {
        (n > 0).then(|| div().flex_none().text_color(color).child(format!("{sign}{}", words::number(n))))
    };
    h_flex()
        .gap(theme::CLOSE)
        .font_features(theme::numbers())
        .children(lines("+", added, theme::added(theme)))
        .children(lines("−", removed, theme::danger(theme)))
}
