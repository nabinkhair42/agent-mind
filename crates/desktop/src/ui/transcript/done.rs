//! How the rows look that stand before a message: what the agent did, thought and said on the way to it.

use super::prose::text_of;
use super::rows::{Done, Row, Shown, What, joined};
use super::{OpenFile, Transcript, todos};
use crate::theme;
use crate::ui::files::{leads, small_pictures};
use crate::ui::preview::on_rest;
use crate::ui::{OpenSession, icons, parts, secret};
use agentmind_desktop::graph::Kind;
use agentmind_desktop::talk;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// One of the rows before a message, with all of them.
pub(super) fn done(rows: &[Row], ix: usize, done: &Done, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let row = &rows[ix];
    let next = rows.get(ix + 1);
    let (above, below) = joined(rows, ix);
    let key = row.key;
    let n = done.n;
    let quiet = cx.theme().muted_foreground;
    let last = next.is_none_or(|next| next.done.is_none());
    let side = (theme::SMALL_ICON + theme::CLOSE) * done.depth.saturating_sub(1) as f32;
    let place = div()
        .w_full()
        .max_w(theme::MEASURE)
        .pl(side)
        .when(last, |d| d.pb(theme::CLOSE))
        .text_size(theme::BODY)
        .text_color(quiet);
    let place = place.when(last && next.is_some_and(|next| next.you), |d| d.pb(theme::AFTER_YOU));
    let join = || div().absolute().left(theme::SMALL_ICON / 2. - px(0.5)).w(px(1.)).bg(quiet.opacity(0.4));
    // Half a row, without the icon and a little space.
    let half = theme::STEP / 2. - theme::SMALL_ICON / 2. - px(3.);
    let icons = done.depth == 1 && matches!(done.what, What::Step(_));
    let place = match done.depth {
        0 => place,
        _ if icons => place
            .relative()
            .when(above, |d| d.child(join().top_0().h(half)))
            .when(below, |d| d.child(join().top(theme::STEP - half).bottom_0())),
        _ => place.relative().when(below, |d| d.child(join().top_0().bottom_0())),
    };
    let place = match &done.what {
        What::Printed { asked, quiet, text, said, pictures, .. } => {
            let words = div()
                .children(
                    (!asked.is_empty())
                        .then(|| div().text_color(cx.theme().foreground).child(secret::whole("asked", asked, cx))),
                )
                .children(
                    (!quiet.is_empty()).then(|| div().font_family(cx.theme().font_family.clone()).child(quiet.clone())),
                )
                .children((!text.is_empty()).then(|| secret::whole("printed", text, cx)))
                .children(pictures.as_ref().map(|(step, count)| {
                    let this = view.read(cx);
                    small_pictures(&this.rich.files, &this.spot(key, cx), step, *count, cx).py(theme::TIGHT)
                }));
            // The conversation takes the wheel from a plain area that scrolls, but not from one of the kit.
            let block = block(cx).when(*said, |d| d.font_family(cx.theme().font_family.clone()).text_size(theme::BODY));
            place.child(block.child(
                words.overflow_y_scrollbar().id(ElementId::from(format!("printed-{key}-{n}"))).max_h(theme::PRINTED),
            ))
        }
        What::Line { label, .. } => {
            let words = h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .text_size(theme::BODY)
                .text_color(quiet)
                .child(secret::line("worked", label, cx))
                .children(chevron(done));
            let place = place.when(done.depth > 0, |d| d.pl(theme::SMALL_ICON + theme::CLOSE));
            // As high as the button, because the one can become the other.
            if done.open.is_some() {
                place.flex().child(unfolds(row, done, view, label.to_string()).child(words))
            } else {
                place.child(words.h_6())
            }
        }
        What::Todos(list) => {
            place.py(theme::TIGHT).child(todos::card(ElementId::from(format!("to-do-{key}-{n}")), list, cx))
        }
        // A line through the conversation, as the checkpoint of AI Elements.
        What::GoesOn(agent, who) => {
            let line = || div().flex_1().h(px(1.)).bg(cx.theme().border);
            let label = SharedString::from(format!("{who} goes on from here"));
            let words = h_flex()
                .flex_none()
                .gap(theme::CLOSE)
                .child(icons::agent(*agent).with_size(theme::SMALL_ICON))
                .child(label.clone());
            let row = h_flex().id("goes-on").role(Role::Status).aria_label(label).w_full().gap(theme::NEAR);
            place.py(theme::NEAR).child(row.child(line()).child(words).child(line()))
        }
        What::Note(note) => place.py(theme::TIGHT).child(note.clone()),
        What::Text => {
            let text = text_of(row, view, cx);
            place.pb(theme::CLOSE).child(
                div().pl(theme::SMALL_ICON + theme::CLOSE).line_height(relative(theme::READING_LINES)).child(text),
            )
        }
        What::Step(step) => self::step(place, step, rows, ix, done, view, cx),
    };
    div().w_full().flex().justify_center().child(place).into_any_element()
}

fn chevron(done: &Done) -> Option<Icon> {
    done.open.map(|open| {
        Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).with_size(theme::BODY).flex_none()
    })
}

/// The button of a row, which shows what is below it when there is something.
fn unfolds(row: &Row, done: &Done, view: &Entity<Transcript>, label: String) -> Button {
    let (key, n) = (row.key, done.n);
    let button = Button::new(ElementId::from(format!("done-{key}-{n}")))
        .ghost()
        .small()
        .max_w_full()
        .ml(-theme::CLOSE)
        .px(theme::CLOSE);
    let view = view.clone();
    button.accessibility_label(label).when_some(done.open, |b, open| {
        b.aria_expanded(open).on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold(key, n, cx)))
    })
}

/// What a program said, on a ground of its own.
fn block(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .mb(theme::CLOSE)
        .px(theme::NEAR)
        .py(theme::CLOSE)
        .rounded(theme::SURFACE_RADIUS)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_size(theme::SMALL)
        .line_height(theme::CODE_LINE)
}

/// One thing the agent did.
fn step(place: Div, step: &Shown, rows: &[Row], ix: usize, done: &Done, view: &Entity<Transcript>, cx: &App) -> Div {
    let row = &rows[ix];
    let next = rows.get(ix + 1);
    let quiet = cx.theme().muted_foreground;
    // They stay until the whole is there.
    let came = next
        .filter(|_| done.open == Some(true))
        .and_then(|next| next.done.as_ref())
        .and_then(|done| if let What::Printed { about, .. } = &done.what { Some(about) } else { None });
    let to = step.to.as_ref().map(|to| {
        let (session, title) =
            talk::other(&view.read(cx).shared.sessions.borrow(), to, came.and_then(|about| about.as_deref()));
        let title = SharedString::from(title);
        (to_session(session, title.clone(), view, cx), title)
    });
    let (to, to_title) = to.unzip();
    let color = if step.failed { theme::danger(cx.theme()) } else { quiet };
    let text = div()
        .min_w_0()
        .text_color(cx.theme().foreground)
        .when(step.kind == Kind::Ran, |d| d.font_family(cx.theme().mono_font_family.clone()).text_size(theme::SMALL));
    // A long folder is cut before the name of the file, and a long message before the hash of the commit.
    let file = matches!(step.kind, Kind::Read | Kind::Changed) && !step.rest.is_empty();
    let text = text.when(file, |d| d.flex_none().max_w(theme::STEP_NAME));
    let words = h_flex()
        .min_w_0()
        .gap(theme::CLOSE)
        .text_size(theme::BODY)
        .text_color(quiet)
        .child(if step.runs {
            icons::runs(cx).into_any_element()
        } else {
            icon(step).with_size(theme::SMALL_ICON).flex_none().text_color(color).into_any_element()
        })
        .child(div().flex_none().text_color(color).child(step.verb.clone()))
        .when(!step.text.is_empty(), |d| d.child(text.child(secret::line("step", &step.text, cx))))
        .children(to)
        .when(!step.rest.is_empty(), |d| {
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(step.kind == Kind::Committed, |d| d.flex_none())
                    .child(step.rest.clone()),
            )
        })
        .children(chevron(done));
    let label = [&step.verb, &step.text, &to_title.unwrap_or_default(), &step.rest]
        .map(|part| part.as_str())
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let words = match &step.file {
        _ if done.open.is_some() => unfolds(row, done, view, label).child(words).into_any_element(),
        Some(path) if step.kind == Kind::Read => {
            // The keyboard comes to what is around it, which has the click.
            let button = unfolds(row, done, view, format!("Show {}", step.text)).tab_stop(false);
            let named = div().id("read").min_w_0().rounded(theme::RADIUS).child(button.child(words));
            leads(&view.read(cx).rich.files, path.clone(), None, named, cx).into_any_element()
        }
        Some(path) => {
            let (from, path) = (view.clone(), path.clone());
            let show = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                from.update(cx, |_, cx| cx.emit(OpenFile(path.clone())))
            };
            unfolds(row, done, view, format!("Show the changes of {}", step.text))
                .child(words)
                .on_click(show)
                .into_any_element()
        }
        None => words.into_any_element(),
    };
    let took = div().flex_none().text_size(theme::SMALL).child(step.took.clone());
    let line = h_flex()
        .w_full()
        .h(theme::STEP)
        .gap(theme::APART)
        .child(div().flex().flex_1().min_w_0().child(words))
        .child(took);
    let lines = (!step.last.is_empty() && came.is_none())
        .then(|| block(cx).ml(theme::SMALL_ICON + theme::CLOSE).child(secret::whole("last", &step.last, cx)));
    place.child(line).children(lines)
}

fn icon(step: &Shown) -> Icon {
    match step.kind {
        _ if step.failed => Icon::new(IconName::CircleX),
        Kind::Asked if step.to.is_some() => Icon::new(assets::IconName::MessageSquare),
        Kind::Thought => Icon::new(assets::IconName::Brain),
        Kind::Ran => Icon::new(IconName::SquareTerminal),
        Kind::Read => Icon::new(IconName::File),
        Kind::Searched | Kind::Looked => Icon::new(IconName::Search),
        Kind::Changed => Icon::new(assets::IconName::Pencil),
        Kind::Asked => Icon::new(assets::IconName::Bot),
        Kind::Used if step.list => Icon::new(assets::IconName::ListChecks),
        Kind::Used => Icon::new(assets::IconName::Wrench),
        Kind::Committed => Icon::new(assets::IconName::GitCommitHorizontal),
    }
}

/// The name of a session in a line that opens, as a link to it when this computer knows the session.
pub(super) fn to_session(
    session: Option<Arc<agentmind_desktop::graph::Session>>,
    title: SharedString,
    view: &Entity<Transcript>,
    cx: &App,
) -> AnyElement {
    let shared = view.read(cx).shared.clone();
    let name = div().id("to-session").min_w_0().text_color(cx.theme().foreground).child(secret::line("to", &title, cx));
    let Some(session) = session else { return name.into_any_element() };
    let (view, open) = (view.clone(), OpenSession { id: session.id.clone(), hit: None });
    let name = parts::reached(on_rest(name, session, shared, false), cx)
        .test_support()
        .role(Role::Link)
        .aria_label(title)
        .cursor_pointer()
        .hover(|d| d.underline());
    let name = name.on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())));
    // The line around it must not open too.
    div().min_w_0().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(name).into_any_element()
}
