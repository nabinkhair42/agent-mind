//! The parts that this box shares with the one for a new task.

use super::chooser::Chooser;
use super::{chooser, looks};
use crate::theme;
use crate::ui::in_context::InContext;
use crate::ui::{folder, parts};
use agentmind_desktop::app::{Allowance, Usage, VSCODE_OFF};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words::{self, Notice};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;

/// The tray behind the top edge of the box.
pub fn shelf(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .occlude()
        .mx(theme::TRAY_INSET)
        .pb(theme::OVERLAP)
        .mb(-theme::OVERLAP)
        .rounded_t(theme::BUBBLE_RADIUS)
        .border_1()
        .border_b_0()
        .border_color(theme.border)
        .bg(theme::tray(theme))
}

/// Around the box when the keyboard is in it, or files are held over it.
pub(super) fn outline(cx: &App) -> BoxShadow {
    BoxShadow {
        color: cx.theme().ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.5),
        inset: false,
    }
}

/// The box that a follow-up or a task is written in.
pub fn field(ringed: bool, cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .max_w(theme::MEASURE)
        // Nothing of the conversation behind it can be clicked through it.
        .occlude()
        .p(theme::CLOSE)
        .rounded(theme::COMPOSER_RADIUS)
        .bg(theme::composer(theme))
        .when(ringed, |d| d.shadow(vec![outline(cx)]))
}

/// The text itself. It takes pictures and files while it is
/// `open`.
pub fn writing(text: &Entity<TextareaState>, chooser: &Entity<Chooser>, open: bool) -> Textarea {
    let field = chooser::with_chips(Textarea::new(text), chooser);
    let to = chooser.clone();
    let into = text.clone();
    let field = field.on_paste(move |item, window, cx| {
        let sources = if open { chooser::pasted(item) } else { Vec::new() };
        if sources.is_empty() {
            let code = looks::paste(&into, item, window, cx);
            if !code {
                // Once the field has it.
                let to = to.clone();
                window.defer(cx, move |window, cx| to.update(cx, |chooser, cx| chooser.recognize(window, cx)));
            }
            return code;
        }
        // Later, because the text is busy with this key.
        let to = to.clone();
        window.defer(cx, move |window, cx| to.update(cx, |chooser, cx| chooser.add(sources, window, cx)));
        true
    });
    field
        .appearance(false)
        .with_size(Size::XSmall)
        .text_size(theme::READING)
        .min_h(theme::CLOSED)
        .px(theme::TEXT_SIDE)
        .py(theme::TIGHT)
}

/// Why something was not sent, in one line on the tray or above it. All of it comes with the pointer.
pub fn problem(why: String, cx: &App) -> impl IntoElement {
    let color = theme::danger(cx.theme());
    h_flex()
        .id("send-error")
        .role(Role::Alert)
        .h(theme::QUEUE_ROW)
        .px(theme::NEAR)
        .gap(theme::CLOSE)
        .text_size(theme::SMALL)
        .text_color(color)
        .child(Icon::new(IconName::CircleAlert).with_size(theme::SMALL_ICON).flex_none())
        .child(div().flex_1().min_w_0().truncate().child(why.clone()))
        .tooltip(hint(why.into()))
}

/// What the person should know before they write, in a line like that one, and what they can do about it.
pub fn quiet_line(Notice { short, whole, .. }: Notice, steps: Vec<AnyElement>, cx: &App) -> Div {
    h_flex()
        .h(theme::QUEUE_ROW)
        // As much air around its button as in the queue.
        .my(theme::TIGHT)
        .pl(theme::NEAR)
        .pr(theme::CLOSE)
        .gap(theme::CLOSE)
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(IconName::Info).with_size(theme::SMALL_ICON).flex_none())
        .child(div().flex_1().min_w_0().child(known(short, whole)))
        .children(steps.into_iter().map(|step| div().flex_none().child(step)))
}

/// A `problem`, with the button that helps when `folder` is one of this computer and only VS Code is missing.
pub fn refused(why: String, folder: Option<PathBuf>, cx: &App) -> impl IntoElement {
    let folder = folder.filter(|_| why.contains(VSCODE_OFF) && folder::has_code());
    let open = folder.map(|path| {
        small_button("open-code", "Open VS Code", cx)
            .on_click(move |_, window, cx| folder::open_in_code(path.clone(), window, cx))
    });
    h_flex().child(div().flex_1().min_w_0().child(problem(why, cx))).children(open)
}

/// What the person should know now. It never adds a line, so the box keeps its height when it changes. `whole` is the
/// complete sentence, for the pointer, when it says more.
pub fn known(words: impl Into<SharedString>, whole: impl Into<SharedString>) -> impl IntoElement {
    let (words, whole) = (words.into(), whole.into());
    // shortcut: the length stands for the width, measure the real room if a cut sentence has no tooltip.
    let more = whole != words || whole.chars().count() > 70;
    let line = div().id("known").role(Role::Status).min_w_0().truncate().child(words);
    line.when(more, |d| outside(d, whole))
}

/// Whole sentences on hover, on more than one line when they are long.
pub(super) fn hint(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)
}

/// The same for a part of the box, right above it.
pub(super) fn outside(part: Stateful<Div>, words: SharedString) -> Stateful<Div> {
    parts::above(part, move || Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH))
}

/// A ring that fills with the context window of a session, and all else in its card: the parts that fill it, and what the
/// session used in all. While nobody knows the size of the window it is the icon of the page about it, because an empty ring
/// would say that there is room. A click opens that page. `inside` knows the parts, and is asked when the pointer comes.
pub(super) fn ring<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    usage: &Usage,
    session: &Arc<Session>,
    inside: Option<&Entity<InContext>>,
    left: Option<&Allowance>,
    open: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let (theme, full) = (cx.theme(), usage.window.as_ref().and_then(words::full));
    let color = full.map_or(theme.muted_foreground, |full| theme::fullness(full, theme));
    let ring = match full {
        // The kit draws three quarters of a size.
        Some(full) => ProgressCircle::new("context")
            .with_size(theme::RING / 0.75)
            .color(color)
            .value(full as f32)
            .into_any_element(),
        None => Icon::new(assets::IconName::Gauge).with_size(theme::ICON).text_color(color).into_any_element(),
    };
    let (says, total) = (usage.window.as_ref().map(|window| SharedString::from(words::window(window))), usage.total);
    let used = (total.total() > 0).then(|| format!("This session: {}", words::all_tokens(total.total())));
    let left = left.and_then(|left| words::left(left, crate::ui::now()));
    let label = says.iter().map(|says| says.to_string()).chain(used).chain(left.clone()).collect::<Vec<_>>().join(". ");
    let button = Button::new("context-window")
        .ghost()
        .size(theme::CHIP)
        .p_0()
        .rounded(theme::MENU_ROW_RADIUS)
        .accessibility_label(label)
        .child(ring)
        .on_click(open);
    let asks = inside.cloned();
    let reads = inside.cloned();
    let session = session.clone();
    let ring = div().id("usage").flex_none().child(button).on_hover(move |on, _, cx| {
        if let Some(inside) = asks.as_ref().filter(|_| *on) {
            inside.update(cx, |inside, cx| inside.show(&session, cx));
        }
    });
    parts::above(ring, move || {
        let says = says.clone();
        let reads = reads.clone();
        let left = left.clone();
        Tooltip::element(move |_, cx| {
            let quiet = cx.theme().muted_foreground;
            let parts = reads.as_ref().and_then(|inside| inside.read(cx).largest(cx));
            let track = |full: i64| {
                div()
                    .h(theme::TIGHT)
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .child(div().h_full().rounded_full().bg(color).w(relative(full as f32 / 100.)))
            };
            let window = says.clone().map(|says| {
                let window = v_flex()
                    .w(theme::TOKENS_CARD)
                    .gap(theme::CLOSE)
                    .child(div().font_weight(FontWeight::MEDIUM).child(says));
                let window = window
                    .children(full.is_none().then(|| div().text_color(quiet).child("Its size is not known yet.")));
                match parts {
                    Some(parts) => window.child(parts),
                    None => window.children(full.map(track)),
                }
            });
            let used = (total.total() > 0).then(|| parts::tokens("This session", &total, cx));
            v_flex()
                .py(theme::TIGHT)
                .gap(theme::NEAR)
                .font_features(theme::numbers())
                .children(window)
                .children(used)
                .children(left.clone().map(|left| subscription(left, cx)))
        })
    })
    .test_support()
}

/// The last line of the card: how much of the subscription is used.
fn subscription(left: String, cx: &App) -> Div {
    div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(left)
}

/// A button of the box that is only an icon, with its words above it.
pub fn tipped(words: impl Into<SharedString>, button: impl IntoElement) -> impl IntoElement {
    let words = words.into();
    outside(div().id(words.clone()).flex_none().child(button), words)
}

/// A small button beside the text. Its grey is see-through, so it is a button on the tray, on a lit row and in the box.
pub(super) fn small_button(id: impl Into<ElementId>, label: impl Into<SharedString>, _: &App) -> Button {
    parts::small(parts::normal(id, label))
}

/// The round button at the end of the box. Grey while there is nothing to send, but always a button.
pub fn send_button(words: impl Into<SharedString>, ready: bool, cx: &App) -> Button {
    let theme = cx.theme();
    Button::new("send")
        .primary()
        .icon(IconName::ArrowUp)
        .size(theme::SEND)
        .rounded(theme::SEND / 2.)
        .accessibility_label(words)
        .disabled(!ready)
        .when(!ready, |b| b.bg(theme::idle(theme)).text_color(theme.muted_foreground))
}
