//! The archived sessions, the latest first.

use super::super::picker::{Choice, Chosen, Picker};
use super::super::session_menu::{Asked, What};
use super::super::{
    Down, Open, Shared, Up,
    icons::{self, mark},
    now, panel, parts, secret,
};
use super::{Go, Page, column, heading, line, named, say};
use crate::theme;
use agentmind_desktop::app::HERE;
use agentmind_desktop::board::difference;
use agentmind_desktop::graph::Session;
use agentmind_desktop::settings::{Wanted, archived, place, since};
use agentmind_desktop::words;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeSet;
use std::sync::Arc;

/// With more archived sessions than this, they can be filtered.
const FEW: usize = 10;
/// Chosen in a menu when it leaves out nothing.
const ALL: &str = "";

pub struct Archived {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    /// How many are archived, also those that the filter hides.
    count: usize,
    rows: Vec<(Arc<Session>, i64)>,
    /// The top of the page, then the rows or one line in their place, then the space below them.
    list: ListState,
    filter: Entity<InputState>,
    project: Entity<Picker>,
    computer: Entity<Picker>,
    /// While the focus is in the top of the page, the list keeps it when it is scrolled out of sight.
    top: FocusHandle,
    /// On the rows. The arrow keys move `cursor`.
    focus: FocusHandle,
    cursor: usize,
    _watch: [Subscription; 3],
}

impl EventEmitter<Go> for Archived {}
impl EventEmitter<Asked> for Archived {}

impl Archived {
    pub fn new(shared: Shared, sessions: Vec<Arc<Session>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by title or project"));
        let watch = cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.arrange(cx);
            }
        });
        let project =
            cx.new(|cx| Picker::new("Project", Some("Find a project"), Vec::new(), None, window, cx).at_top());
        let computer = cx.new(|cx| Picker::new("Device", None, Vec::new(), None, window, cx).at_top());
        let [of, on] =
            [&project, &computer].map(|picker| cx.subscribe(picker, |this, _, _: &Chosen, cx| this.arrange(cx)));
        let top = cx.focus_handle();
        let list = ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD);
        list.splice_focusable(0..0, [Some(top.clone()), None, None]);
        let mut this = Self {
            shared,
            sessions,
            count: 0,
            rows: Vec::new(),
            list,
            filter,
            project,
            computer,
            top,
            // After everything else on the page, because the rows are its end.
            focus: cx.focus_handle().tab_stop(true).tab_index(1),
            cursor: 0,
            _watch: [watch, of, on],
        };
        this.arrange(cx);
        this
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let kept = self.shared.kept();
        let all = archived(&self.sessions, &kept.archived, &Wanted::default());
        self.count = all.len();
        let project = offer(
            &self.project,
            "All projects",
            all.iter().map(|(s, _)| s.project.as_str()),
            |id| (words::project(id).to_string().into(), Icon::new(IconName::Folder)),
            cx,
        );
        let computer = offer(
            &self.computer,
            "All devices",
            all.iter().map(|(s, _)| place(s)),
            |id| (if id == HERE { "This device".into() } else { id.to_string().into() }, icons::computer(id == HERE)),
            cx,
        );
        let wanted =
            Wanted { words: &self.filter.read(cx).value(), project: project.as_deref(), computer: computer.as_deref() };
        let new = archived(&self.sessions, &kept.archived, &wanted);
        drop(kept);
        let (mut range, mut count) = difference(&self.rows, &new);
        // One line stands in the place of no rows.
        if self.rows.is_empty() || new.is_empty() {
            (range, count) = (0..self.rows.len().max(1), new.len().max(1));
        }
        self.list.splice(range.start + 1..range.end + 1, count);
        // For the scroll bar, until a row is drawn.
        let _ = self.list.clone().with_uniform_item_height(theme::SETTING_ROW);
        self.cursor = self.cursor.min(new.len().saturating_sub(1));
        self.rows = new;
        cx.notify();
    }

    fn unarchive(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((session, _)) = self.rows.get(ix) else { return };
        cx.emit(Asked { id: session.id.clone(), what: What::Archive, at: None });
        self.cursor = ix;
        // The button goes away with its row.
        self.focus.focus(window, cx);
    }

    fn open(&self, ix: usize, cx: &mut Context<Self>) {
        if let Some((session, _)) = self.rows.get(ix) {
            cx.emit(Go::Session(session.id.clone()));
        }
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(ix) = self.cursor.checked_add_signed(step).filter(|ix| *ix < self.rows.len()) {
            self.cursor = ix;
            self.list.scroll_to_reveal_item(ix + 1);
            cx.notify();
        }
    }

    fn above(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = div().font_features(theme::numbers()).child(words::number(self.rows.len()));
        let name = h_flex().gap(theme::CLOSE).child("Sessions").children((self.count > 0).then_some(count));
        let filter = (self.count > FEW || !self.filter.read(cx).value().is_empty()).then(|| {
            Input::new(&self.filter)
                .small()
                .w(theme::FIELD)
                .aria_label("Filter the archived sessions")
                .into_any_element()
        });
        let tray = panel::tray(cx).w_full().pb_0().rounded_b(px(0.)).child(named(name, filter, cx));
        let quiet = |words: &'static str| {
            div().flex_none().text_size(theme::BODY).text_color(cx.theme().muted_foreground).child(words)
        };
        let folder = Icon::new(IconName::Folder);
        let here = self.computer.read(cx).chosen(cx).is_none_or(|id| id == HERE);
        let which = (self.count > 0).then(|| {
            let row = h_flex()
                .flex_wrap()
                .min_w_0()
                .pb(theme::NEAR)
                .gap(theme::CLOSE)
                .child(quiet("Show"))
                .child(Picker::draw(&self.project, "", folder, None, false, cx));
            row.child(quiet("on")).child(Picker::draw(&self.computer, "", icons::computer(here), None, false, cx))
        });
        let page = v_flex()
            .track_focus(&self.top)
            .pt(theme::WIDE)
            .child(heading(Page::Archived, cx))
            .children(which)
            .child(tray);
        column(page).into_any_element()
    }

    /// One row, with the part of the tray and of its surface that lies around it.
    fn row(&self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = match self.rows.get(ix) {
            Some((session, at)) => self.session(ix, session, *at, window, cx),
            None => {
                let text = match self.count {
                    0 => {
                        "Nothing is archived. To archive a session, open it and choose Archive in the menu on its title."
                    }
                    _ => "No archived session matches.",
                };
                say("none", Ok(text.into()), cx).px(theme::NEAR).py(theme::NEAR).into_any_element()
            }
        };
        let last = ix + 1 >= self.rows.len();
        let surface = panel::surface(cx)
            .when(ix > 0, |d| d.rounded_t(px(0.)).border_t_1().border_color(cx.theme().sidebar_accent))
            .when(!last, |d| d.rounded_b(px(0.)));
        let tray = panel::tray(cx).w_full().pt_0().rounded_t(px(0.)).when(!last, |d| d.pb_0().rounded_b(px(0.)));
        column(tray.child(surface.child(row))).into_any_element()
    }

    fn session(&self, ix: usize, session: &Session, at: i64, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let project = match words::computer(session) {
            Some(computer) => format!("{} · {computer}", words::project(&session.project)),
            None => words::project(&session.project).to_string(),
        };
        let about = format!("{project} · {}", since("Archived", at, now()));
        let label = format!("{}, {about}", session.title);
        let lit = ix == self.cursor && self.focus.is_focused(window) && window.last_input_was_keyboard();
        let button = parts::normal(("unarchive", ix), "Unarchive")
            .accessibility_label(format!("Unarchive {}", session.title))
            // Tab goes from the rows to the button of the one the arrow keys are on.
            .tab_stop(ix == self.cursor)
            .tab_index(1)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.unarchive(ix, window, cx);
            }));
        let below = h_flex()
            .gap(theme::CLOSE)
            .child(mark(session.agent, cx))
            .child(div().min_w_0().truncate().text_color(theme.muted_foreground).child(about));
        line(secret::line("title", &session.title, cx), below, button)
            .id(("archived", ix))
            .role(Role::Button)
            .aria_label(label)
            // The ring takes its place from the space inside.
            .px(theme::NEAR - px(1.))
            .py(theme::NEAR - px(1.))
            .border_1()
            .border_color(if lit { theme.ring } else { transparent_black() })
            .rounded(theme::SURFACE_RADIUS)
            .cursor_pointer()
            .hover(|d| d.bg(theme.list_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.open(ix, cx)))
            .test_support()
            .into_any_element()
    }
}

/// The things that a menu can choose from, and the one that is chosen. None for all of them, also when the chosen one has no
/// archived session any more.
pub fn offer<'a>(
    picker: &Entity<Picker>,
    all: &'static str,
    ids: impl Iterator<Item = &'a str>,
    says: impl Fn(&str) -> (SharedString, Icon),
    cx: &mut App,
) -> Option<String> {
    let mut choices: Vec<Choice> = ids
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|id| (id, says(id)))
        .map(|(id, (name, icon))| Choice { id: id.into(), name, note: None, icon, disabled: false })
        .collect();
    choices.sort_by_key(|choice| (choice.id != HERE, choice.name.to_lowercase()));
    let chosen = picker.read(cx).chosen(cx).filter(|id| choices.iter().any(|choice| choice.id == **id)).cloned();
    let icon = says(ALL).1;
    choices.insert(0, Choice { id: ALL.into(), name: all.into(), note: None, icon, disabled: false });
    picker.update(cx, |picker, cx| picker.offer(choices, Some(chosen.clone().unwrap_or_default()), cx));
    chosen
}

impl Render for Archived {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.rows.len().max(1) + 1;
        let items = cx.processor(move |this, ix: usize, window, cx| match ix {
            0 => this.above(cx),
            _ if ix == last => div().h(theme::BEFORE_YOU).into_any_element(),
            _ => this.row(ix - 1, window, cx),
        });
        div()
            .id("archive")
            .track_focus(&self.focus)
            // Only then, because Enter also presses the buttons on this page.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards"))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.open(this.cursor, cx)))
            .relative()
            .size_full()
            .child(list(self.list.clone(), items).size_full())
            .child(parts::fades(&self.list, cx.theme().background, px(0.)))
            .child(Scrollbar::vertical(&self.list))
    }
}
