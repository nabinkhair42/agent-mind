//! What was imported from the agents, where AgentMind keeps its data, and the archived sessions.

use super::super::session_menu::{Asked, What};
use super::super::{Down, Open, Shared, Up, folder, icons::mark, now, panel, secret};
use super::{Go, Note, Page, card, column, heading, line, named, quiet_button, say};
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::board::difference;
use agentmind_desktop::graph::Session;
use agentmind_desktop::import::Import;
use agentmind_desktop::settings::{archived, folder_size, imported, look, room, since, unread};
use agentmind_desktop::words;
use agentmind_engine::Folders;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// With more archived sessions than this, they can be filtered.
const FEW: usize = 10;

/// Between two looks at the import, while it reads and otherwise.
const FAST: Duration = Duration::from_millis(300);
const SLOW: Duration = Duration::from_secs(3);

pub struct Data {
    shared: Shared,
    /// Where the data is and how much room it takes. None until it was measured.
    folder: Option<Result<(PathBuf, u64), String>>,
    /// None until it was read.
    import: Option<Result<Import, String>>,
    /// The person asked for another look on this page.
    asked: bool,
    sessions: Vec<Arc<Session>>,
    /// How many are archived, also those that the filter hides.
    count: usize,
    rows: Vec<(Arc<Session>, i64)>,
    /// The top of the page, then the rows or one line in their place, then the space below them.
    list: ListState,
    filter: Entity<InputState>,
    /// While the focus is in the top of the page, the list keeps it when it is scrolled out of sight.
    top: FocusHandle,
    /// On the rows. The arrow keys move `cursor`.
    focus: FocusHandle,
    cursor: usize,
    _measuring: Task<()>,
    _importing: Task<()>,
    _watch: Subscription,
}

impl EventEmitter<Go> for Data {}
impl EventEmitter<Asked> for Data {}

impl Data {
    pub fn new(shared: Shared, sessions: Vec<Arc<Session>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let measuring = cx.spawn(async move |this, cx| {
            let measure = || {
                let folder = Folders::find().map_err(|e| e.to_string())?.data;
                let size = folder_size(&folder).map_err(|e| e.to_string())?;
                Ok((folder, size))
            };
            let found = cx.background_spawn(async move { measure() }).await;
            let _ = this.update(cx, |this, cx| {
                this.folder = Some(found);
                cx.notify();
            });
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by title or project"));
        let watch = cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.arrange(cx);
            }
        });
        let top = cx.focus_handle();
        let list = ListState::new(0, ListAlignment::Top, theme::CARDS_AHEAD);
        list.splice_focusable(0..0, [Some(top.clone()), None, None]);
        let importing = Self::follow(shared.backend.clone(), false, cx);
        let mut this = Self {
            shared,
            folder: None,
            import: None,
            asked: false,
            sessions,
            count: 0,
            rows: Vec::new(),
            list,
            filter,
            top,
            // After everything else on the page, because the rows are its end.
            focus: cx.focus_handle().tab_stop(true).tab_index(1),
            cursor: 0,
            _measuring: measuring,
            _importing: importing,
            _watch: watch,
        };
        this.arrange(cx);
        this
    }

    /// Keeps the import up to date while the page is open. `again` first asks for another look.
    fn follow(backend: Arc<Backend>, mut again: bool, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let (backend, ask) = (backend.clone(), std::mem::take(&mut again));
                let import = cx.background_spawn(async move {
                    if ask {
                        backend.import_again();
                    }
                    backend.import()
                });
                let import = import.await;
                let pause = if import.as_ref().is_ok_and(|import| import.reading) { FAST } else { SLOW };
                let shown = this.update(cx, |this, cx| {
                    this.import = Some(import);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(pause).await;
            }
        })
    }

    fn import_again(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok(import)) = &mut self.import {
            (import.reading, import.found) = (true, None);
        }
        self.asked = true;
        self._importing = Self::follow(self.shared.backend.clone(), true, cx);
        cx.notify();
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let kept = self.shared.kept();
        self.count = archived(&self.sessions, &kept.archived, "").len();
        let new = archived(&self.sessions, &kept.archived, &self.filter.read(cx).value());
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
        cx.emit(Asked { id: session.id.clone(), what: What::Archive });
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

    fn imports(&self, cx: &mut Context<Self>) -> Div {
        let foot = Some("AgentMind finds and imports all sessions by itself. Secrets it recognizes are removed before anything is stored.");
        let import = match &self.import {
            Some(Ok(import)) => import,
            Some(Err(why)) => {
                let why = say("import-problem", Err(format!("What was imported cannot be read. {why}").into()), cx).py(theme::NEAR);
                return card("Import", None, [why.into_any_element()], foot, cx);
            }
            None => &Import::default(),
        };
        let state = div().id("import-state").role(Role::Status).font_features(theme::numbers()).children(look(import, self.asked));
        let again = quiet_button("import-again", "Import again", cx)
            .xsmall()
            .px(theme::CLOSE)
            .disabled(self.import.is_none() || import.reading)
            .on_click(cx.listener(|this, _, _, cx| this.import_again(cx)));
        let state = h_flex().flex_none().gap(theme::NEAR).child(state).child(again).into_any_element();

        let quiet = cx.theme().muted_foreground;
        let (here, others): (Vec<_>, Vec<_>) = import.agents.iter().partition(|agent| agent.here || agent.sessions > 0);
        let name = |agent| words::agent(Some(agent)).unwrap_or_default();
        let mut rows: Vec<AnyElement> = Vec::new();
        for agent in here {
            let about = div().flex_none().text_color(quiet).font_features(theme::numbers()).child(imported(agent, now()));
            let name = h_flex().flex_1().min_w_0().gap(theme::CLOSE).child(mark(Some(agent.agent), cx)).child(name(agent.agent));
            rows.push(h_flex().min_h(theme::NAV_ROW).py(theme::CLOSE).gap(theme::WIDE).child(name).child(about).into_any_element());
        }
        if !others.is_empty() {
            let names: Vec<_> = others.iter().map(|agent| name(agent.agent)).collect();
            rows.push(div().py(theme::NEAR).text_color(quiet).child(format!("Not found on this computer: {}", names.join(", "))).into_any_element());
        }
        if let Some((files, folders)) = unread(&import.unread) {
            let folders = folders.into_iter().map(|line| div().text_color(quiet).child(line));
            rows.push(v_flex().id("unread").role(Role::Status).py(theme::NEAR).gap(px(2.)).child(files).children(folders).into_any_element());
        }
        if rows.is_empty() {
            rows.push(div().py(theme::NEAR).text_color(quiet).child("Looking for sessions on this computer.").into_any_element());
        }
        card("Import", Some(state), rows, foot, cx)
    }

    fn here(&self, cx: &App) -> Div {
        let (note, path): (Note, _) = match &self.folder {
            None => (Ok("Measuring…".into()), None),
            Some(Err(why)) => (Err(format!("The folder cannot be read. {why}").into()), None),
            Some(Ok((path, size))) => (Ok(format!("{} · {}", shown_path(&path.display().to_string()), room(*size)).into()), Some(path.clone())),
        };
        let open = path.clone().map(|path| quiet_button("show-data", format!("Show in {}", folder::FILES), cx).on_click(move |_, _, cx| folder::show(path.clone(), cx)));
        let mut note = say("data-note", note, cx);
        if let Some(path) = path {
            // Cut in the middle, so the name of the folder and the size stay.
            let whole = SharedString::from(shown_path(&path.display().to_string()));
            note = note.whitespace_nowrap().text_ellipsis_middle().overflow_hidden().tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        }
        let row = line("Data folder", note, div().children(open));
        card("On this computer", None, [row.into_any_element()], Some("AgentMind reads the files of your agents. It never changes or deletes them."), cx)
    }

    fn above(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = div().font_features(theme::numbers()).child(words::number(self.count));
        let name = h_flex().gap(theme::CLOSE).child("Archived sessions").children((self.count > 0).then_some(count));
        let filter = (self.count > FEW || !self.filter.read(cx).value().is_empty())
            .then(|| Input::new(&self.filter).small().w(theme::FIELD).aria_label("Filter the archived sessions").into_any_element());
        let tray = panel::tray(cx).w_full().mt(theme::NEAR).pb_0().rounded_b(px(0.)).child(named(name, filter, cx));
        let page = v_flex().track_focus(&self.top).pt(theme::WIDE).child(heading(Page::Data, cx)).child(self.imports(cx)).child(self.here(cx).mt(theme::NEAR)).child(tray);
        column(page).into_any_element()
    }

    /// One row, with the part of the tray and of its surface that lies around it.
    fn row(&self, ix: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = match self.rows.get(ix) {
            Some((session, at)) => self.session(ix, session, *at, window, cx),
            None => {
                let text = match self.count {
                    0 => "Nothing is archived. To archive a session, open it and choose Archive in the menu on its title.",
                    _ => "No archived session has these words in its title or project.",
                };
                say("none", Ok(text.into()), cx).px(theme::NEAR).py(theme::NEAR).into_any_element()
            }
        };
        let last = ix + 1 >= self.rows.len();
        let surface = panel::surface(cx).when(ix > 0, |d| d.rounded_t(px(0.)).border_t_1().border_color(cx.theme().border)).when(!last, |d| d.rounded_b(px(0.)));
        let tray = panel::tray(cx).w_full().pt_0().rounded_t(px(0.)).when(!last, |d| d.pb_0().rounded_b(px(0.)));
        column(tray.child(surface.child(row))).into_any_element()
    }

    fn session(&self, ix: usize, session: &Session, at: i64, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let about = format!("{} · {}", words::project(&session.project), since("Archived", at, now()));
        let label = format!("{}, {about}", session.title);
        let lit = ix == self.cursor && self.focus.is_focused(window) && window.last_input_was_keyboard();
        let button = quiet_button(("unarchive", ix), "Unarchive", cx)
            .accessibility_label(format!("Unarchive {}", session.title))
            // Tab goes from the rows to the button of the one the arrow keys are on.
            .tab_stop(ix == self.cursor)
            .tab_index(1)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.unarchive(ix, window, cx);
            }));
        let below = div().truncate().text_color(theme.muted_foreground).child(about);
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

impl Render for Data {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.rows.len().max(1) + 1;
        let items = cx.processor(move |this, ix: usize, window, cx| match ix {
            0 => this.above(cx),
            _ if ix == last => div().h(theme::BEFORE_YOU).into_any_element(),
            _ => this.row(ix - 1, window, cx),
        });
        div()
            .id("data")
            .track_focus(&self.focus)
            // Only then, because Enter also presses the buttons on this page.
            .when(self.focus.is_focused(window), |d| d.key_context("Cards"))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| this.open(this.cursor, cx)))
            .relative()
            .size_full()
            .child(list(self.list.clone(), items).size_full())
            .child(Scrollbar::vertical(&self.list))
    }
}
