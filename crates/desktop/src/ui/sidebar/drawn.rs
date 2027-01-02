use super::{BESIDE, BUTTON, Go, OF_PROJECT, PAD, Sidebar};
use crate::theme;
use crate::ui::menu::{CheckForUpdates, Shortcuts, ShowUpdates};
use crate::ui::parts::{self, Tone, sign};
use crate::ui::popup::{Item, Opens, Row};
use crate::ui::preview::{card, here};
use crate::ui::session_menu::{self, Of, What};
use crate::ui::settings::Page;
use crate::ui::updates::{self, State};
use crate::ui::{OpenSettings, icons, secret};
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::{project_pin, stays};
use agentmind_desktop::sidebar::{Line, Place, foremost};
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

    /// `over` is for a row that has buttons.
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
        let shown = self.lit(&go, window);
        let count = self.needs_you().filter(|_| go == Go::NeedsYou);
        let label = count.filter(|n| *n > 0).map_or_else(|| name.to_string(), |n| format!("{name}, {n}"));
        let row = self.button(name, go, label, false, window, cx);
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
        let count = count.filter(|n| *n > 0).map(|n| {
            div().flex_none().text_color(theme::label(cx.theme())).font_features(theme::numbers()).child(n.to_string())
        });
        row.group(name)
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(key)
            .children(count)
            .test_support()
            .into_any_element()
    }

    pub(super) fn line(&self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = div().w_full().px(theme::CLOSE).pb(px(2.));
        match &self.lines[ix] {
            Line::Pinned => heading(row, "Pinned", cx),
            Line::Projects => heading(row, "Projects", cx),
            Line::Project { name, open, behind } => {
                let go = Go::Project(name.clone());
                let short = words::project(name).to_string();
                let (key, folded) = (project_pin(name), self.shared.kept().folded.contains(name));
                let shows = !folded && matches!(self.lines.get(ix + 1), Some(Line::Session(..)));
                let icon = if shows { IconName::FolderOpen } else { IconName::Folder };
                let pinned = self.shared.kept().pinned.contains(&key);
                let (lit, over) = (self.lit(&go, window), self.over(&key, window));
                let buttons = (lit || over).then(|| self.buttons(&key, &OF_PROJECT, lit, cx));
                let mark = if buttons.is_none() { self.mark(behind.iter(), cx) } else { None };
                let beside = if buttons.is_some() {
                    theme::CLOSE + BUTTON * OF_PROJECT.len() as f32
                } else if mark.is_some() {
                    theme::CLOSE + theme::SMALL_ICON
                } else {
                    px(0.)
                };
                let room = self.shared.sidebar() - BESIDE - theme::ICON - theme::CLOSE - beside;
                let label = format!("{short}, {}{open} open", if pinned { "pinned, " } else { "" });
                let button = self
                    .button(ElementId::Name(key.clone().into()), go, label, over, window, cx)
                    .aria_level(1)
                    .aria_expanded(!folded);
                let button = self.menus.of(button, &cx.entity(), Of::Project(key.clone()), lit, &self.shared);
                let (title, cut) = secret::fading("project", &short, room, window, cx);
                self.follow(row.pt(theme::CLOSE), key, false, cx)
                    .child(
                        button
                            .child(
                                Icon::new(icon).with_size(theme::ICON).flex_none().text_color(theme::label(cx.theme())),
                            )
                            .child(div().flex_1().min_w_0().child(title))
                            .children(buttons.map(|buttons| div().flex_none().child(buttons)))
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
            Line::Rest { of, title, open, child, done } => {
                let go = Go::Rest(of.clone());
                let folded = done.filter(|_| !*open).map(|done| format!("{} done", words::number(done)));
                let text = folded.clone().unwrap_or_else(|| (if *open { "Show less" } else { "Show more" }).into());
                let (key, label) = (
                    format!("rest:{of}"),
                    format!("{text} of {}", if *child { title.as_str() } else { words::project(title) }),
                );
                let (lit, over) = (self.lit(&go, window), self.over(&key, window));
                let archive = folded.filter(|_| lit || over).map(|_| self.buttons(of, &[What::ArchiveDone], lit, cx));
                let button = self
                    .button(ElementId::Name(key.clone().into()), go, label, over, window, cx)
                    .aria_expanded(*open)
                    .pl(if *child { theme::INDENT_BELOW } else { theme::INDENT })
                    .text_color(theme::label(cx.theme()))
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .children(archive.map(|archive| div().flex_none().child(archive)));
                self.follow(row, key, false, cx).child(button.test_support()).into_any_element()
            }
            Line::Session(session, place) => {
                let go = Go::Session(session.id.clone());
                let unread = self.shared.kept().unread.contains(&session.id);
                let pinned = self.shared.kept().pinned.contains(&session.id);
                let (new, pin) = (if unread { "unread, " } else { "" }, if pinned { "pinned, " } else { "" });
                let label = format!("{}, {new}{pin}{}", session.title, words::state(session));
                let (indent, level) =
                    if *place == Place::Child { (theme::INDENT_BELOW, 3) } else { (theme::INDENT, 2) };
                let (folds, behind) = match place {
                    Place::Parent { folded, behind } => (Some(*folded), &behind[..]),
                    _ => (None, &[][..]),
                };
                let worktree = words::worktree(session);
                let label = worktree.iter().fold(label, |label, worktree| format!("{label}, {worktree}"));
                let first = foremost(behind.iter(), &self.shared.kept().unread);
                let label = first.iter().fold(label, |label, s| format!("{label}, {} below it", words::state(s)));
                let (lit, over) = (self.lit(&go, window), self.over(&session.id, window));
                let state = if lit || over {
                    Some((self.buttons(&session.id, buttons(session), lit, cx), BUTTON * buttons(session).len() as f32))
                } else {
                    let mark = self.mark(std::iter::once(session).chain(behind), cx);
                    // As large and strong as the button, it would look like that of the row below the pointer.
                    let pin = || {
                        let quiet = theme::label(cx.theme()).opacity(0.6);
                        let icon = Icon::new(assets::IconName::Pin).with_size(theme::MARK);
                        icon.text_color(quiet).into_any_element()
                    };
                    mark.or_else(|| pinned.then(pin)).map(|mark| (mark, theme::SMALL_ICON))
                };
                let marked = if worktree.is_some() { theme::CLOSE + theme::MARK } else { px(0.) };
                let room = self.shared.sidebar() - BESIDE + PAD
                    - indent
                    - marked
                    - state.as_ref().map_or(px(0.), |(_, wide)| theme::CLOSE + *wide);
                let (title, _) = secret::fading("title", &session.title, room, window, cx);
                let button = self
                    .button(ElementId::Name(format!("row:{}", session.id).into()), go, label, over, window, cx)
                    .aria_level(level)
                    .when_some(folds, |d, folded| {
                        d.relative().aria_expanded(!folded).child(self.arrow(&session.id, folded, cx))
                    })
                    .pl(indent)
                    .child(div().flex_1().min_w_0().child(title))
                    .children(icons::worktree(session, cx))
                    .children(
                        state.map(|(state, wide)| div().flex_none().w(wide).flex().justify_center().child(state)),
                    );
                let whose = Of::Session(session.clone());
                let button = self.menus.of(button, &cx.entity(), whose, lit, &self.shared).test_support();
                // Of the pointer and the arrow keys, the one that was used last has a card.
                let rests = self.card.as_ref() == Some(&session.id) && (lit || !window.last_input_was_keyboard());
                let card = rests.then(|| {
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

    /// Of the one that matters most.
    fn mark<'a>(&self, sessions: impl Iterator<Item = &'a Arc<Session>>, cx: &App) -> Option<AnyElement> {
        let first = foremost(sessions, &self.shared.kept().unread)?;
        let tone = match Column::of(first) {
            Column::NeedsYou | Column::Working => Tone::of(first),
            _ => Tone::You,
        };
        Some(sign(tone, cx))
    }

    /// Folds what a session began. It stands where its project has the folder, so no title moves for it.
    fn arrow(&self, id: &str, folded: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = if folded { "Show the sessions it started" } else { "Hide the sessions it started" };
        let row = Go::Session(id.into());
        let arrow = Button::new("fold")
            .ghost()
            .size(BUTTON)
            .rounded(theme::ROW_RADIUS)
            .tab_stop(false)
            .icon(parts::chevron(!folded).text_color(theme::label(cx.theme())))
            .accessibility_label(name)
            .tooltip(name)
            .on_click(cx.listener(move |this, _, _, cx| this.fold(row.clone(), cx)));
        // The middle of the folder's icon above it.
        let left = PAD + theme::ICON / 2. - BUTTON / 2.;
        let place = div().absolute().left(left).top((theme::NAV_ROW - px(2.) - BUTTON) / 2.);
        place.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(arrow)
    }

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
        h_flex()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(all.iter().map(button))
            .into_any_element()
    }

    /// This computer, by its name, because AgentMind has no accounts.
    pub(super) fn user(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (name, quiet) = (here(&self.shared), theme::label(cx.theme()));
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
            let updates = this.read(cx).shared.updates.clone();
            let (this, archived, updates) = (this.clone(), Page::Archived, updates.read(cx));
            let archive = Item::new(archived.name(), archived.icon(), move |_, cx| {
                this.update(cx, |this, cx| this.press(Go::Settings(archived), cx))
            });
            let look = assets::IconName::CircleArrowDown;
            // Once one is out, the button beside this menu is for it.
            let look = (updates.can_look() && updates.out().is_none())
                .then(|| Row::Item(Item::of("Check for updates", look, CheckForUpdates, cx)));
            let rows = [
                Row::Line(format!("AgentMind {}", updates::VERSION).into()),
                Row::Item(Item::of("Settings", IconName::Settings, OpenSettings, cx)),
                Row::Item(archive),
                Row::Item(Item::of("Keyboard shortcuts", assets::IconName::Keyboard, Shortcuts, cx)),
            ];
            rows.into_iter().chain(look).collect()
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

    fn update_button(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let (updates, quiet) = (self.shared.updates.read(cx), theme::label(cx.theme()));
        if !updates.matters() {
            return None;
        }
        let words = updates.words().unwrap_or_else(|why| why);
        let button = parts::icon("updates", Icon::new(assets::IconName::CircleArrowDown).text_color(quiet), words);
        let (button, tone) = match &updates.state {
            State::Loading(..) => (button.icon(parts::spinner(theme::ICON, quiet)), None),
            State::Failed(..) => (button, Some(Tone::Bad)),
            _ => (button, Some(Tone::You)),
        };
        let button = button.on_click(|_, window, cx| window.dispatch_action(Box::new(ShowUpdates), cx));
        let dot = tone.map(|tone| div().absolute().top(px(4.)).right(px(4.)).child(sign(tone, cx)));
        let percent = match &updates.state {
            State::Loading(_, percent) => Some(percent),
            _ => None,
        };
        let far = percent.map(|percent| {
            let number = div().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers());
            number.child(format!("{percent}%"))
        });
        Some(h_flex().flex_none().children(far).child(div().relative().child(button).children(dot)))
    }
}

fn heading(row: Div, name: &'static str, cx: &App) -> AnyElement {
    let words = h_flex().h(theme::NAV_ROW).px(PAD + px(1.)).text_color(theme::label(cx.theme()));
    row.pt(theme::CLOSE).child(words.child(name)).into_any_element()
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

pub(super) fn target(line: &Line) -> Option<Go> {
    match line {
        Line::Pinned | Line::Projects => None,
        Line::Project { name, .. } => Some(Go::Project(name.clone())),
        Line::Session(session, _) => Some(Go::Session(session.id.clone())),
        Line::Rest { of, .. } => Some(Go::Rest(of.clone())),
        Line::More { .. } => Some(Go::More),
    }
}

pub(super) fn buttons(session: &Session) -> &'static [What] {
    if stays(session).is_some() { &[What::Pin] } else { &[What::Pin, What::Archive] }
}
