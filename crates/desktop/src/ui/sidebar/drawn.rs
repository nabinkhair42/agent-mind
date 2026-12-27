//! How the rows and buttons of the sidebar look.

use super::{BESIDE, BUTTON, Go, PAD, Sidebar};
use crate::theme;
use crate::ui::menu::{RestartToUpdate, Shortcuts};
use crate::ui::parts::{self, Tone, sign};
use crate::ui::popup::{Item, Opens, Row};
use crate::ui::preview::{card, here};
use crate::ui::session_menu::{self, What};
use crate::ui::settings::Page;
use crate::ui::updates::{self, State};
use crate::ui::{OpenSettings, icons, secret};
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::{project_pin, stays};
use agentmind_desktop::sidebar::Line;
use agentmind_desktop::words;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

impl Sidebar {
    /// The row of a session, which also opens its card, or of a project.
    fn follow(&self, row: Div, key: String, card: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        row.id(ElementId::Name(format!("over:{key}").into())).on_hover(cx.listener(
            move |this, hovered: &bool, window, cx| {
                if *hovered {
                    this.hovered = Some(key.clone());
                } else if this.hovered.as_ref() == Some(&key) {
                    this.hovered = None;
                } else {
                    return;
                }
                this.rest(hovered.then(|| key.clone()).filter(|_| card), window, cx);
                cx.notify();
            },
        ))
    }

    /// What every row shares, and `over` for one that has buttons: that it can be clicked, reached with the arrow keys, and be the page on screen.
    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        go: Go,
        label: String,
        over: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let here = self.page == go;
        let focused = self.lit(&go, window) && self.button.is_none();
        h_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(here)
            .w_full()
            .min_w_0()
            .h(theme::NAV_ROW)
            .px(PAD)
            .gap(theme::CLOSE)
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .map(|d| match here {
                true => d.bg(theme.sidebar_accent).text_color(theme.foreground),
                false => d.when(over, |d| d.bg(theme.list_hover)).hover(|d| d.bg(theme.list_hover)),
            })
            .when(focused, |d| d.border_color(theme.ring))
            .on_click(cx.listener(move |this, _, _, cx| this.press(go.clone(), cx)))
    }

    /// New task, Search and Board, or the pages of Settings.
    pub(super) fn action(
        &self,
        go: Go,
        name: &'static str,
        key: Option<&dyn Action>,
        icon: Icon,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let here = self.page == go;
        // The shortcut shows under the pointer, and on the row the arrow keys are on.
        let shown = self.lit(&go, window);
        let row = self.button(name, go, name.to_string(), false, window, cx);
        let theme = cx.theme();
        let icon = icon.with_size(theme::ICON).flex_none().text_color(if here {
            theme.foreground
        } else {
            theme::label(theme)
        });
        let key = key.and_then(|key| parts::keys(key, cx)).map(|key| {
            let key = parts::caps(&key, cx);
            key.when(!shown, |d| d.invisible().group_hover(name, |d| d.visible()))
        });
        row.group(name)
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(key)
            .test_support()
            .into_any_element()
    }

    pub(super) fn line(&self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = div().w_full().px(theme::CLOSE).pb(px(2.));
        match &self.lines[ix] {
            Line::Pinned => {
                let quiet = theme::label(cx.theme());
                let heading = h_flex().h(theme::NAV_ROW).px(PAD + px(1.)).gap(theme::CLOSE).text_color(quiet);
                row.pt(theme::CLOSE)
                    .child(
                        heading
                            .child(Icon::new(assets::IconName::Pin).with_size(theme::ICON).flex_none())
                            .child("Pinned"),
                    )
                    .into_any_element()
            }
            Line::Project { name, open } => {
                let go = Go::Project(name.clone());
                let short = words::project(name).to_string();
                let (key, folded) = (project_pin(name), self.shared.kept().folded.contains(name));
                let shows = !folded && matches!(self.lines.get(ix + 1), Some(Line::Session(_)));
                let icon = if shows { IconName::FolderOpen } else { IconName::Folder };
                let pinned = self.shared.kept().pinned.contains(&key);
                let (lit, over) = (self.lit(&go, window), self.over(&key, window));
                // A pin at rest would look like the button of the row below the pointer.
                let pin = (lit || over).then(|| self.buttons(&key, &[What::Pin], lit, cx));
                let mark = if folded && pin.is_none() { self.behind(name, cx) } else { None };
                let beside = if pin.is_some() {
                    theme::CLOSE + BUTTON
                } else if mark.is_some() {
                    theme::CLOSE + theme::SMALL_ICON
                } else {
                    px(0.)
                };
                let room = self.shared.sidebar() - BESIDE - theme::ICON - theme::CLOSE - beside;
                let label = format!("{short}, {}{open} open", if pinned { "pinned, " } else { "" });
                let button = self
                    .button(ElementId::Name(key.clone().into()), go, label, over, window, cx)
                    .aria_expanded(!folded);
                let (title, cut) = secret::fading("project", &short, room, window, cx);
                self.follow(row.pt(theme::CLOSE), key, false, cx)
                    .child(
                        button
                            .child(
                                Icon::new(icon).with_size(theme::ICON).flex_none().text_color(theme::label(cx.theme())),
                            )
                            .child(div().flex_1().min_w_0().child(title))
                            .children(pin.map(|pin| div().flex_none().child(pin)))
                            .children(
                                mark.map(|mark| {
                                    div().flex_none().w(theme::SMALL_ICON).flex().justify_center().child(mark)
                                }),
                            )
                            .when(cut, |d| in_full(d, short.into(), self.shared.sidebar()))
                            .test_support(),
                    )
                    .into_any_element()
            }
            Line::More { count, open } => {
                let text = if *open { "Show fewer projects".into() } else { words::count(*count, "more project") };
                let icon = if *open { IconName::ChevronUp } else { IconName::ChevronDown };
                let button = self
                    .button("more-projects", Go::More, text.clone(), false, window, cx)
                    .aria_expanded(*open)
                    .text_color(theme::label(cx.theme()));
                row.pt(theme::CLOSE)
                    .child(button.child(Icon::new(icon).with_size(theme::ICON).flex_none()).child(text).test_support())
                    .into_any_element()
            }
            Line::Rest { project, open } => {
                let text = if *open { "Show less" } else { "Show more" };
                let (id, label) = (
                    ElementId::Name(format!("rest:{project}").into()),
                    format!("{text} of {}", words::project(project)),
                );
                let button = self
                    .button(id, Go::Rest(project.clone()), label, false, window, cx)
                    .aria_expanded(*open)
                    .pl(theme::INDENT)
                    .text_color(theme::label(cx.theme()));
                row.child(button.child(text).test_support()).into_any_element()
            }
            Line::Session(session) => {
                let go = Go::Session(session.id.clone());
                let unread = self.shared.kept().unread.contains(&session.id);
                let label =
                    format!("{}, {}{}", session.title, if unread { "unread, " } else { "" }, words::state(session));
                let worktree = words::worktree(session);
                let label = worktree.iter().fold(label, |label, worktree| format!("{label}, {worktree}"));
                let (lit, over) = (self.lit(&go, window), self.over(&session.id, window));
                let state = if lit || over {
                    Some((self.buttons(&session.id, buttons(session), lit, cx), BUTTON * buttons(session).len() as f32))
                } else {
                    state(session, unread, cx).map(|state| (state, theme::SMALL_ICON))
                };
                let marked = if worktree.is_some() { theme::CLOSE + theme::MARK } else { px(0.) };
                let room = self.shared.sidebar() - BESIDE + PAD
                    - theme::INDENT
                    - marked
                    - state.as_ref().map_or(px(0.), |(_, wide)| theme::CLOSE + *wide);
                let (title, _) = secret::fading("title", &session.title, room, window, cx);
                let button = self
                    .button(ElementId::Name(format!("row:{}", session.id).into()), go, label, over, window, cx)
                    .pl(theme::INDENT)
                    .child(div().flex_1().min_w_0().child(title))
                    .children(icons::worktree(session, cx))
                    .children(
                        state.map(|(state, wide)| div().flex_none().w(wide).flex().justify_center().child(state)),
                    );
                let button = self.menus.of(button, &cx.entity(), session, lit, &self.shared).test_support();
                // Of the pointer and the arrow keys, the one that was used last has a card.
                let rests = self.card.as_ref() == Some(&session.id) && (lit || !window.last_input_was_keyboard());
                let card = rests.then(|| {
                    // Beside the sidebar. Near the bottom of the window it moves up.
                    let place = div().absolute().top_0().left(self.shared.sidebar() + theme::TIGHT);
                    place.child(deferred(anchored().snap_to_window_with_margin(theme::CLOSE).child(card(
                        session,
                        &self.shared,
                        window,
                        cx,
                    ))))
                });
                self.follow(row.relative(), session.id.clone(), true, cx)
                    .children(card)
                    .child(button)
                    .into_any_element()
            }
        }
    }

    /// The mark of a folded project: that of the hidden session which matters most.
    fn behind(&self, project: &str, cx: &App) -> Option<AnyElement> {
        let kept = self.shared.kept();
        let hidden = self
            .sessions
            .iter()
            .filter(|s| s.project == project && !kept.pinned.contains(&s.id) && self.page != Go::Session(s.id.clone()));
        let rank = |s: &&Arc<Session>| match Column::of(s) {
            Column::NeedsYou => 0,
            _ if kept.unread.contains(&s.id) => 1,
            Column::Working => 2,
            _ => 3,
        };
        let first = hidden.min_by_key(rank)?;
        state(first, kept.unread.contains(&first.id), cx)
    }

    /// Pin and Archive, in place of the mark of a row.
    fn buttons(&self, id: &str, all: &[What], lit: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (quiet, ring) = (theme::label(theme), theme.ring);
        let button = |what: &What| {
            let what = *what;
            let (name, icon) = session_menu::face(what, id, &self.shared);
            let id = id.to_string();
            Button::new(name)
                .ghost()
                .size(BUTTON)
                .rounded(theme::ROW_RADIUS)
                // The arrow keys lead to it.
                .tab_stop(false)
                .icon(icon.with_size(theme::SMALL_ICON).text_color(quiet))
                .accessibility_label(name)
                .tooltip(name)
                .when(lit && self.button == Some(what), |b| b.border_1().border_color(ring))
                .on_click(cx.listener(move |this, _, _, cx| this.ask(id.clone(), what, cx)))
        };
        // A click here is not one on the row.
        h_flex()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(all.iter().map(button))
            .into_any_element()
    }

    /// The name of this computer.
    fn computer(&self) -> String {
        here(&self.shared)
    }

    /// This computer, by its name, because AgentMind has no accounts. Beside its menu stand Settings and new versions.
    pub(super) fn user(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (name, quiet) = (self.computer(), theme::label(cx.theme()));
        let laptop = move || Icon::new(assets::IconName::Laptop).with_size(theme::ICON).flex_none().text_color(quiet);
        let words = h_flex()
            .w_full()
            .min_w_0()
            .gap(theme::CLOSE)
            .child(laptop())
            .child(div().flex_1().min_w_0().truncate().child(name.clone()));
        let user = Button::new("user")
            .ghost()
            .w_full()
            .h(theme::BUTTON)
            .px(PAD + px(1.))
            .rounded(theme::RADIUS)
            .accessibility_label(format!("{name}, menu"))
            .child(words);
        let rows = |this: &Entity<Self>, cx: &mut App| {
            let (this, archived) = (this.clone(), Page::Archived);
            let archive = Item::new(archived.name(), archived.icon(), move |_, cx| {
                this.update(cx, |this, cx| this.press(Go::Settings(archived), cx))
            });
            vec![
                Row::Line(format!("AgentMind {}", updates::VERSION).into()),
                Row::Item(Item::of("Settings", IconName::Settings, OpenSettings, cx)),
                Row::Item(archive),
                Row::Item(Item::of("Keyboard shortcuts", assets::IconName::Keyboard, Shortcuts, cx)),
            ]
        };
        let wide = self.shared.sidebar() - theme::CLOSE * 2. - px(1.);
        let user =
            Opens::new("user", "This device", &cx.entity(), rows, user).anchor(Anchor::BottomLeft).wide(wide, wide);
        let settings = parts::untold("settings", Icon::new(IconName::Settings).text_color(quiet), "Settings");
        let settings = parts::keyed(
            settings.on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
            "Settings",
            &OpenSettings,
            cx,
        );
        h_flex()
            .w_full()
            .gap(px(2.))
            .child(div().flex_1().min_w_0().child(user))
            .child(settings)
            .children(self.update_button(cx))
    }

    /// Only while there is a newer version: how far it is, and starts it. General says the rest.
    fn update_button(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let (updates, quiet) = (self.shared.updates.read(cx), theme::label(cx.theme()));
        if !updates.is_out() {
            return None;
        }
        let ready = updates.waiting().map(|version| format!("Restart to update to AgentMind {version}"));
        let (running, restart) = (matches!(updates.state, State::Loading(..)), ready.is_some());
        let words = ready.unwrap_or_else(|| updates.words().unwrap_or_default());
        let button = parts::icon("updates", Icon::new(assets::IconName::CircleArrowDown).text_color(quiet), words)
            .loading(running);
        let button = button.when(running, |button| button.icon(parts::spinner(theme::ICON, quiet))).on_click(
            move |_, window, cx| {
                let act: Box<dyn Action> = if restart { Box::new(RestartToUpdate) } else { Box::new(OpenSettings) };
                window.dispatch_action(act, cx)
            },
        );
        let dot = (!running).then(|| div().absolute().top(px(4.)).right(px(4.)).child(sign(Tone::You, cx)));
        Some(div().relative().flex_none().child(button).children(dot))
    }
}

/// The whole text beside the row, where it covers no other row.
fn in_full(row: Stateful<Div>, text: SharedString, sidebar: Pixels) -> Stateful<Div> {
    let place = Rc::new(Cell::new(Bounds::default()));
    let now = place.clone();
    row.on_prepaint(move |bounds, _, _| now.set(bounds)).tooltip(move |window, cx| {
        // It would appear at the pointer.
        let (row, pointer) = (place.get(), window.mouse_position());
        let tip = Tooltip::new(text.clone()).max_w(theme::DIALOG_WIDTH);
        tip.ml(sidebar + theme::TIGHT - pointer.x).mt(row.top() - pointer.y).build(window, cx)
    })
}

/// None for a heading, which leads nowhere.
pub(super) fn target(line: &Line) -> Option<Go> {
    match line {
        Line::Pinned => None,
        Line::Project { name, .. } => Some(Go::Project(name.clone())),
        Line::Session(session) => Some(Go::Session(session.id.clone())),
        Line::Rest { project, .. } => Some(Go::Rest(project.clone())),
        Line::More { .. } => Some(Go::More),
    }
}

/// The buttons of a session's row. One that works or needs the person cannot be archived.
pub(super) fn buttons(session: &Session) -> &'static [What] {
    if stays(session).is_some() { &[What::Pin] } else { &[What::Pin, What::Archive] }
}

/// A dot when it needs the person or is unread, the mark while it works.
fn state(session: &Session, unread: bool, cx: &App) -> Option<AnyElement> {
    match Column::of(session) {
        Column::NeedsYou | Column::Working => Some(sign(Tone::of(session), cx)),
        _ => unread.then(|| sign(Tone::You, cx)),
    }
}

/// A fine line above and below the rows, only where some are scrolled away. Painted after the list, which knows its place only then.
pub(super) fn edges(list: ListState) -> impl IntoElement {
    let paint = move |area: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
        let (above, all) = (-list.scroll_px_offset_for_scrollbar().y, list.max_offset_for_scrollbar().y);
        let mut line = |y| {
            window.paint_quad(fill(
                Bounds::new(point(area.left(), y), size(area.size.width, px(1.))),
                cx.theme().sidebar_accent,
            ))
        };
        if above > px(0.) {
            line(area.top());
        }
        if all - above >= px(1.) {
            line(area.bottom() - px(1.));
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}
