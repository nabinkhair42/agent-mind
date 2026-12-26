//! The card that says what a session is about: beside its row in the sidebar, and at its name in a text.

use super::parts::{Tone, sign};
use super::{Shared, icons, now, secret};
use crate::theme;
use agentmind_desktop::app;
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// The name of this computer.
pub fn here(shared: &Shared) -> String {
    shared.name.borrow().clone().unwrap_or_else(|| app::THIS_COMPUTER.into())
}

/// What a session is about. It holds nothing to click, so the pointer goes through it.
pub fn card(session: &Session, shared: &Shared, window: &Window, cx: &App) -> Div {
    let theme = cx.theme();
    let quiet = theme.muted_foreground;
    let said = words::gist(session).map(|(text, asks)| {
        let text = secret::lines("gist", text, 2, cx);
        if !asks {
            return div().text_color(quiet).child(text);
        }
        let tone = Tone::of(session);
        // The dot stands beside the first line.
        let dot = div().flex_none().h(px(18.)).flex().items_center().child(sign(tone, cx));
        div().flex().gap(px(7.)).text_color(tone.color(theme)).child(dot).child(div().min_w_0().child(text))
    });
    let fact = |icon: Icon, name: &str| {
        let icon = icon.with_size(theme::SMALL_ICON).flex_none();
        h_flex()
            .h(px(28.))
            .min_w_0()
            .gap(theme::CLOSE)
            .child(icon)
            .child(div().min_w_0().truncate().child(name.to_string()))
    };
    let computer = match words::computer(session) {
        Some(theirs) => fact(Icon::new(assets::IconName::Monitor), theirs),
        None => fact(Icon::new(assets::IconName::Laptop), &here(shared)),
    };
    v_flex()
        .w(theme::CARD)
        .max_w(window.viewport_size().width - shared.sidebar() - theme::TIGHT - theme::CLOSE)
        .rounded(theme::CARD_RADIUS)
        .border_1()
        .border_color(theme.foreground.opacity(0.08))
        .bg(theme.popover)
        .shadow_lg()
        .text_size(theme::BODY)
        .line_height(px(18.))
        .text_color(theme.foreground)
        .child(
            v_flex()
                .p(px(14.))
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .gap(theme::NEAR)
                        .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::lines(
                            "whole-title",
                            &session.title,
                            3,
                            cx,
                        )))
                        .child(
                            div()
                                .flex_none()
                                .text_size(theme::SMALL)
                                .text_color(quiet)
                                .font_features(theme::numbers())
                                .child(words::ago(session.at, now())),
                        ),
                )
                .children(said),
        )
        .child(
            v_flex()
                .px(px(14.))
                .py(px(6.))
                .border_t_1()
                .border_color(theme.sidebar_accent)
                .text_color(quiet)
                .child(fact(Icon::new(IconName::Folder), words::project(&session.project)))
                .children(words::worktree(session).map(|words| fact(Icon::new(assets::IconName::FolderGit2), &words)))
                .child(computer)
                .children(words::agent(session.agent).map(|name| fact(icons::agent(session.agent), name))),
        )
}

struct Preview {
    session: Arc<Session>,
    shared: Shared,
    /// The name in the text.
    of: Bounds<Pixels>,
    above: bool,
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (corner, at) = match self.above {
            true => (Anchor::BottomLeft, self.of.origin - point(px(0.), theme::TIGHT)),
            false => (Anchor::TopLeft, self.of.bottom_left() + point(px(0.), theme::TIGHT)),
        };
        let place = anchored().anchor(corner).position(at).snap_to_window_with_margin(theme::CLOSE);
        div().child(place.child(card(&self.session, &self.shared, window, cx)))
    }
}

/// Shows the card while the pointer rests on the name of a session in a text.
pub fn on_rest(name: Stateful<Div>, session: Arc<Session>, shared: Shared, above: bool) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let now = place.clone();
    name.on_prepaint(move |bounds, _, _| now.set(bounds)).tooltip(move |_, cx| {
        let session = session.clone();
        let shared = shared.clone();
        let of = place.get();
        cx.new(|_| Preview { session, shared, of, above }).into()
    })
}
