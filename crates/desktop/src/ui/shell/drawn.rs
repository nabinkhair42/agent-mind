use super::{Shell, window_button, window_buttons};
use crate::theme;
use crate::ui::menu::{self, Close, ShowBoard, TellStatusBar, ToggleStatusBar};
use crate::ui::parts::{self, Tone};
use crate::ui::session_view::SessionView;
use crate::ui::settings::Page;
use crate::ui::sidebar::Go;
use crate::ui::{
    Back, FindFile, NewTask, NextQuestion, NextSession, NextTab, OpenSettings, PAGE, PageDown, PageUp,
    PreviousQuestion, PreviousSession, PreviousTab, Search, ShowChanges, ShowFiles, ToggleChanges, ToggleSidebar,
    ToggleTerminal, WidenPanel, folded, header, in_bar, still, toggle_at,
};
use agentmind_desktop::board::Column;
use agentmind_desktop::import::Ask;
use agentmind_desktop::settings::look;
use agentmind_desktop::words;
use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, InteractiveElementExt as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

struct Edge;

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Shell {
    pub(super) fn in_page(
        &self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut SessionView, &mut Context<SessionView>),
    ) {
        if let Some(page) = self.with_panel() {
            page.update(cx, act);
        }
    }

    pub(super) fn title(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let open = self.overview.as_ref().and_then(|o| o.as_ref().ok()).map(|_| {
            let mine = self.listed.iter().filter(|s| self.project.as_ref().is_none_or(|p| *p == s.project));
            mine.filter(|s| Column::of(s) != Column::Finished).count()
        });
        let quiet = cx.theme().muted_foreground;
        let content = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(10.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::READING)
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.project.as_deref().map_or("Board", words::project).to_string()),
            )
            .children(open.map(|n| {
                div()
                    .flex_none()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .font_features(theme::numbers())
                    .child(format!("{n} open"))
            }))
            .children(self.project.is_some().then(|| {
                in_bar(
                    parts::icon("all-projects", IconName::Close, "Show all projects")
                        .on_click(cx.listener(|this, _, window, cx| this.show_board(None, window, cx))),
                )
            }))
            .child(div().flex_1());
        header(content, &self.shared, window, cx).into_any_element()
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let message = |title: &str, text: String| {
            let header = EmptyHeader::new()
                .title(EmptyTitle::new().child(title.to_string()))
                .description(EmptyDescription::new().font_features(theme::numbers()).child(text));
            Empty::new().h_full().header(header)
        };
        match &self.overview {
            None => crate::ui::board::loading(&self.shared, window, cx),
            Some(Err(e)) => message("AgentMind cannot read its data", e.clone())
                .content(EmptyContent::new().child(self.try_again("retry", cx)))
                .into_any_element(),
            Some(Ok(overview)) if overview.sessions.is_empty() => match &self.import {
                // Nothing is read before the answer (issue 90).
                Some(import)
                    if import.ask == Some(Ask::First) && import.agents.iter().any(|agent| agent.found.is_some()) =>
                {
                    message("Nothing imported yet", "AgentMind reads your sessions once you choose the agents.".into())
                        .into_any_element()
                }
                Some(import) if import.reading => {
                    let far = import
                        .progress
                        .filter(|(_, all)| *all > 0)
                        .and_then(|_| look(import, false))
                        .unwrap_or_default();
                    div()
                        .id("reading")
                        .role(Role::Status)
                        .size_full()
                        .child(message("Reading your sessions", far))
                        .into_any_element()
                }
                _ => {
                    let start = parts::main("first-task", "New task")
                        .on_click(cx.listener(|this, _, window, cx| this.go(Go::NewTask, window, cx)));
                    message("No sessions yet", "Start an agent in a project.".into())
                        .content(EmptyContent::new().child(start))
                        .into_any_element()
                }
            },
            Some(Ok(_)) => self.board.clone().into_any_element(),
        }
    }

    fn page(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match (&self.settings, &self.session) {
            (Some(settings), _) => settings.clone().into_any_element(),
            _ if self.writing => self.beside.clone().into_any_element(),
            (None, Some(session)) => session.clone().into_any_element(),
            (None, None) if self.asking => self.needs.clone().into_any_element(),
            (None, None) => {
                let empty = !matches!(&self.overview, Some(Ok(overview)) if !overview.sessions.is_empty());
                // The shortcuts need a focus also while no board is drawn.
                let focus = self.board.focus_handle(cx);
                let body = div().flex_1().min_h_0().when(empty, |d| d.track_focus(&focus)).child(self.body(window, cx));
                v_flex().size_full().child(self.title(window, cx)).child(body).into_any_element()
            }
        }
    }

    fn stale(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.stale.as_ref().map(|why| {
            h_flex()
                .id("stale")
                .role(Role::Status)
                .flex_none()
                .px(theme::PAGE)
                .py(theme::CLOSE)
                .gap(theme::CLOSE)
                .text_size(theme::BODY)
                .border_t_1()
                .border_color(cx.theme().border)
                .child(Icon::new(IconName::CircleAlert).small().text_color(theme::danger(cx.theme())))
                .child(div().flex_1().min_w_0().truncate().child(format!("This is not up to date. {why}")))
                .child(self.try_again("again", cx))
        })
    }

    fn toggle(&self, shown: bool, cx: &mut Context<Self>) -> Div {
        let words = if shown { "Hide the sidebar" } else { "Show the sidebar" };
        let waiting = if shown { 0 } else { self.waiting_elsewhere(cx) };
        let updates = self.shared.updates.read(cx);
        let update = updates.dot().filter(|_| !shown && updates.matters());
        let label = match waiting {
            0 if update.is_some() => format!("{words}. {}", updates.tip()),
            0 => words.to_string(),
            1 => format!("{words}. 1 other session needs you"),
            n => format!("{words}. {n} other sessions need you"),
        };
        let tone = if waiting > 0 { Some(Tone::You) } else { update };
        let dot = tone.map(|tone| div().absolute().top(px(6.)).right(px(5.)).child(parts::sign(tone, cx)));
        // First for the keyboard, although it is drawn last, over the top row of the sidebar or of the page.
        let toggle =
            parts::untold("sidebar-toggle", Icon::new(IconName::PanelLeft).text_color(theme::label(cx.theme())), words)
                .size(theme::TOGGLE)
                .track_focus(&self.toggle)
                .tab_index(-1)
                .accessibility_label(label)
                .aria_expanded(shown)
                .on_click(cx.listener(|this, _, window, cx| this.fold(window, cx)));
        div().occlude().child(parts::keyed(toggle, words, &ToggleSidebar, cx)).children(dot)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_left(cx);
        parts::forget_card_unless_drawn(window, cx);
        if self.settings.is_some() || !self.writing && self.session.is_none() {
            parts::keep_clear(None, window, cx);
        }
        let now = self.menu(window, cx);
        let bar = self.sidebar.read(cx).menu.clone();
        cx.defer(move |cx| {
            if menu::show(now, cx)
                && let Some(bar) = bar
            {
                bar.update(cx, |bar, cx| bar.reload(cx));
            }
        });
        let page = self.page(window, cx);
        let stale = self.stale(cx);
        let (beside, over) = (!folded(&self.shared, window), self.over);
        let sidebar = div().flex_none().w(self.shared.sidebar()).h_full().child(still(&self.sidebar, window));
        let toggle = self.toggle(beside || over, cx);
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| this.fold(window, cx));
        let [at_left, _] = window_buttons(window, cx);
        // Below everything, and drawn from its own picture, so a number that changes draws nothing else.
        let status = (self.shared.layout.get().status_bar && self.status.read(cx).says()).then(|| {
            div().absolute().bottom_0().left_0().w_full().h(theme::STATUS_BAR).child(still(&self.status, window))
        });
        parts::keep_clear_of_bar(status.is_some(), window, cx);
        let at_left = at_left.into_iter().map(|button| window_button(button, window, cx)).collect::<Vec<_>>();
        div()
            .id("shell")
            .key_context("Shell")
            // An item of the menu is dimmed when nothing takes its action.
            .when(now.back, |d| d.on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx))))
            .on_action(cx.listener(|this, _: &ShowBoard, window, cx| this.go(Go::Board, window, cx)))
            .on_action(cx.listener(|this, _: &Search, window, cx| this.palette(None, window, cx)))
            .on_action(cx.listener(|this, _: &FindFile, window, cx| this.find_file(window, cx)))
            .on_action(cx.listener(|this, _: &NewTask, window, cx| this.go(Go::NewTask, window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(Page::General, window, cx)))
            .when(now.previous, |d| {
                d.on_action(cx.listener(|this, _: &PreviousSession, window, cx| this.step(-1, window, cx)))
            })
            .when(now.next, |d| d.on_action(cx.listener(|this, _: &NextSession, window, cx| this.step(1, window, cx))))
            .when(now.closes.is_some(), |d| {
                d.on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
            })
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousQuestion, window, cx| this.step_question(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextQuestion, window, cx| this.step_question(1, window, cx)))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| this.scroll(-PAGE, window, cx)))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| this.scroll(PAGE, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.fold(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleStatusBar, _, cx| this.toggle_status(cx)))
            .on_action(cx.listener(|this, _: &TellStatusBar, _, cx| this.retell_status(cx)))
            .when(now.changes.is_some(), |d| {
                d.on_action(cx.listener(|this, _: &ToggleChanges, window, cx| {
                    this.in_page(cx, |page, cx| page.toggle_changes(window, cx))
                }))
                .on_action(cx.listener(|this, _: &WidenPanel, window, cx| {
                    this.in_page(cx, |page, cx| page.toggle_whole(window, cx))
                }))
                .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                    this.in_page(cx, |page, cx| page.toggle_terminal(window, cx))
                }))
                .on_action(cx.listener(|this, _: &ShowChanges, window, cx| {
                    this.in_page(cx, |page, cx| page.show_the_changes(window, cx))
                }))
                .on_action(cx.listener(|this, _: &ShowFiles, window, cx| {
                    this.in_page(cx, |page, cx| page.show_files(window, cx))
                }))
            })
            .on_drag_move(cx.listener(|this, moved: &DragMoveEvent<Edge>, window, cx| {
                this.widen(moved.event.position.x + px(1.), window, cx)
            }))
            .relative()
            .flex()
            .size_full()
            .bg(cx.theme().title_bar)
            .text_color(cx.theme().foreground)
            .when(status.is_some(), |d| d.pb(theme::STATUS_BAR))
            .map(|d| {
                let page =
                    v_flex().flex_1().min_w_0().h_full().child(div().flex_1().min_h_0().child(page)).children(stale);
                match (beside, over) {
                    (true, _) => d.child(sidebar).child(page),
                    (false, true) => d
                        .child(page)
                        // Below the header, because the window's own buttons are there.
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .top(theme::HEADER)
                                .occlude()
                                .on_mouse_down(MouseButton::Left, close),
                        )
                        .child(sidebar.absolute().top_0().left_0().occlude().shadow_lg()),
                    (false, false) => d.child(page),
                }
            })
            .when(beside || over, |d| {
                let handle =
                    resize_handle("sidebar-edge", Axis::Horizontal).on_drag(Edge, |_, _, _, cx| cx.new(|_| Edge));
                let handle =
                    handle.on_double_click(cx.listener(|this, _, window, cx| this.widen(theme::SIDEBAR, window, cx)));
                let edge = div().absolute().top_0().left(self.shared.sidebar() - px(1.)).w_0().child(handle);
                d.child(if status.is_some() { edge.bottom(theme::STATUS_BAR) } else { edge.h_full() })
            })
            .children(status)
            .child(h_flex().absolute().top_0().left_0().occlude().children(at_left))
            .child(crate::ui::popup::place(cx))
            .child(toggle.absolute().top((theme::HEADER - theme::TOGGLE) / 2.).left(toggle_at(window, cx)))
    }
}
