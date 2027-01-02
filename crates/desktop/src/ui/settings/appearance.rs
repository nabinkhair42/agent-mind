use super::super::menu::{TellStatusBar, ToggleStatusBar};
use super::super::{Shared, icons};
use super::{Page, card, choice, heading, line};
use crate::theme;
use agentmind_desktop::layout::{Accent, Look};
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

const LOOK: &str = "Look";
const ACCENT: &str = "Accent color";
const STATUS_BAR: &str = "Status bar";
/// The parts of the bar that can be switched off, in the order of `Layout`'s three fields.
const PARTS: [&str; 3] = ["Limits of your accounts", "Sessions that need you or work", "Devices online"];
/// The size of a picture of the window.
const WIDTH: f32 = 72.;
const HEIGHT: f32 = 48.;

pub fn page(shared: &Shared, cx: &App) -> Div {
    let now = shared.layout.get();
    let look = line(LOOK, div(), looks(shared.clone(), cx));
    let kept = shared.clone();
    let color = |(name, one)| {
        let color = theme::swatch(one, cx.theme());
        Toggle::new(name)
            .tooltip(name)
            .checked(one == now.accent)
            .child(div().size(theme::SMALL_ICON).rounded_full().bg(color))
    };
    let accents = ToggleGroup::new("accent").accessibility_label(ACCENT).children(Accent::ALL.map(color)).on_click(
        move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                kept.accent(Accent::ALL[ix].1, window, cx);
            }
        },
    );
    let accent = line(ACCENT, div(), choice(accents, cx));
    // The shell puts what it knows into the bar when it comes.
    let bar = Switch::new("status-bar")
        .accessibility_label(STATUS_BAR)
        .checked(now.status_bar)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleStatusBar), cx));
    let mut rows = vec![look, accent, line(STATUS_BAR, div(), bar)];
    if now.status_bar {
        let on = [now.status_limits, now.status_sessions, now.status_devices];
        let set: [fn(&mut agentmind_desktop::layout::Layout, bool); 3] = [
            |layout, on| layout.status_limits = on,
            |layout, on| layout.status_sessions = on,
            |layout, on| layout.status_devices = on,
        ];
        for ix in 0..PARTS.len() {
            let shared = shared.clone();
            let switch = Switch::new(ElementId::Name(format!("status-part-{ix}").into()))
                .accessibility_label(PARTS[ix])
                .checked(on[ix])
                .on_click(move |on, window, cx| {
                    shared.keep_layout(|layout| set[ix](layout, *on), cx);
                    window.dispatch_action(Box::new(TellStatusBar), cx);
                    window.refresh();
                });
            let name = h_flex().gap(theme::TIGHT).child(sign(ix, cx)).child(PARTS[ix]);
            rows.push(line(name, div(), switch).pl(theme::WIDE));
        }
    }
    let card = card("Window", None, rows.into_iter().map(IntoElement::into_any_element), None, cx);
    v_flex().child(heading(Page::Appearance)).child(card)
}

/// The sign that the part has in the bar, so it is known again there. All are as wide, so the names stand below each other.
fn sign(ix: usize, cx: &App) -> AnyElement {
    let (quiet, size) = (theme::label(cx.theme()), theme::SMALL_ICON);
    match ix {
        0 => Page::Usage.icon().with_size(size).text_color(quiet).into_any_element(),
        1 => icons::still_works(size, quiet).into_any_element(),
        _ => icons::computer(false).with_size(size).text_color(quiet).into_any_element(),
    }
}

/// Three small pictures of the window with their names. The chosen one has the ring of chosen things.
fn looks(shared: Shared, cx: &App) -> impl IntoElement {
    let (now, accent) = (shared.layout.get().look, shared.layout.get().accent);
    let theme = cx.theme();
    let one = |(name, look): (&'static str, Look)| {
        let chosen = look == now;
        let name_under = v_flex()
            .items_center()
            .gap(theme::CLOSE)
            .child(picture(look, accent, cx))
            .child(div().text_size(theme::SMALL).child(name));
        Toggle::new(name)
            .tooltip(name)
            .checked(chosen)
            .h_auto()
            .p(theme::CLOSE)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(if chosen { theme.ring } else { transparent_black() })
            .bg(transparent_black())
            .child(name_under)
    };
    ToggleGroup::new("look")
        .accessibility_label(LOOK)
        .children(Look::ALL.map(one))
        // A click on the present look would leave none chosen.
        .on_click(move |chosen, window, cx| {
            if let Some(ix) = chosen.iter().position(|chosen| *chosen) {
                shared.look(Look::ALL[ix].1, window, cx);
            }
        })
        .single()
        .gap(theme::CLOSE)
}

/// From the colors of the theme itself: the page, the sidebar, a card, two lines of text and the accent.
fn window(dark: bool, accent: Accent) -> Div {
    let [page, side, card, text, accent] = theme::sample(accent, dark);
    let part = |left: f32, top: f32, width: f32, height: f32, color| {
        div().absolute().left(px(left)).top(px(top)).w(px(width)).h(px(height)).rounded(px(2.)).bg(color)
    };
    div()
        .relative()
        .flex_none()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .bg(page)
        .child(div().absolute().left_0().top_0().h_full().w(px(20.)).bg(side))
        .child(part(26., 8., 38., 14., card))
        .child(part(26., 28., 30., 3., text))
        .child(part(26., 35., 20., 3., text))
        .child(part(58., 38., 6., 6., accent).rounded_full())
}

/// System is the light one on its left half and the dark one on its right half.
fn picture(look: Look, accent: Accent, cx: &App) -> Div {
    let half = px(WIDTH / 2.);
    let shown = match look {
        Look::Light => window(false, accent),
        Look::Dark => window(true, accent),
        Look::System => div().relative().w(px(WIDTH)).h(px(HEIGHT)).child(window(false, accent)).child(
            div()
                .absolute()
                .left(half)
                .top_0()
                .w(half)
                .h(px(HEIGHT))
                .overflow_hidden()
                .child(div().absolute().left(-half).top_0().child(window(true, accent))),
        ),
    };
    div()
        .flex_none()
        .rounded(theme::SMALL_RADIUS)
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
        .child(shown)
}
