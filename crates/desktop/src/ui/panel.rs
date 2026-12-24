//! A grey tray around one raised surface. Everything that is a box of its own is one of these.

use crate::theme;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A titled section that fills the space it is given. Never put one inside another.
pub fn panel(header: impl IntoElement, body: impl IntoElement, cx: &App) -> Div {
    tray(cx)
        .size_full()
        .child(h_flex().flex_none().w_full().h(theme::PANEL_HEADER).px(theme::CLOSE).gap(theme::CLOSE).child(header))
        .child(surface(cx).flex_1().min_h_0().child(body))
}

pub fn tray(cx: &App) -> Div {
    v_flex().min_w_0().p(theme::TIGHT).rounded(theme::TRAY_RADIUS).bg(cx.theme().muted)
}

pub fn surface(cx: &App) -> Div {
    let theme = cx.theme();
    // In the dark look the grey around it is enough.
    let shadow = BoxShadow { color: black().opacity(0.05), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false };
    v_flex()
        .min_w_0()
        .overflow_hidden()
        .rounded(theme::SURFACE_RADIUS)
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .when(!theme.is_dark(), |d| d.shadow(vec![shadow]))
}

/// "6 files +214 −18".
pub fn size(files: usize, added: usize, removed: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let lines = |sign: &str, n: usize, color| {
        (n > 0).then(|| div().flex_none().font_weight(FontWeight::MEDIUM).text_color(color).child(format!("{sign}{n}")))
    };
    h_flex()
        .gap(theme::CLOSE)
        .font_features(theme::numbers())
        .child(div().flex_none().child(agentmind_desktop::words::count(files, "file")))
        .children(lines("+", added, theme.success))
        .children(lines("−", removed, theme::red_on_tray(theme)))
}
