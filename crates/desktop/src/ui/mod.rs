//! The window. It draws from memory only: everything that touches the disk runs in the background.

mod agent_menu;
mod agents;
mod board;
mod command;
mod commits;
mod composer;
pub mod files;
pub mod folder;
mod icons;
mod in_context;
pub mod links;
pub mod live;
mod marks;
pub mod menu;
mod model_menu;
mod new_task;
pub mod notify;
pub mod panel;
pub mod parts;
mod picker;
pub mod picture;
pub mod popup;
mod preview;
mod results;
pub mod secret;
mod session_menu;
mod session_view;
mod settings;
mod shell;
pub mod sidebar;
pub mod terminal;
pub mod transcript;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(target_os = "linux", path = "tray_linux.rs")]
pub mod tray;
pub mod updates;

pub use icons::Icons;
pub use shell::Shell;

use crate::theme;
use agentmind_desktop::app::{App as Backend, Login};
use agentmind_desktop::drafts::Drafts;
use agentmind_desktop::graph::{Agent, Hit, Session};
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::{LastTask, Layout, Look};
use agentmind_desktop::task::{next_agent, next_agents};
use agentmind_desktop::working::Working;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex};
use gpui_kit::*;
use menu::RestartToUpdate;
use shell::window_buttons;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use terminal::{Terminal, Terminals};

actions!(
    agentmind,
    [
        Up,
        Down,
        Left,
        Right,
        Open,
        Back,
        Search,
        NewTask,
        ToggleSidebar,
        ToggleChanges,
        ToggleTerminal,
        PreviousSession,
        NextSession,
        OpenSettings,
        PreviousQuestion,
        NextQuestion,
        StopEditing,
        MoveEarlier,
        MoveLater,
        PageUp,
        PageDown,
        SendNow,
        Quit
    ]
);

pub fn bind_keys(cx: &mut App) {
    let key = |keys: &str, action: Box<dyn Action>, context: Option<&str>| {
        let context = context.map(|c| KeyBindingContextPredicate::parse(c).expect("a valid context").into());
        KeyBinding::load(keys, action, context, true, None, cx).expect("a valid shortcut")
    };
    let keys = [
        key("up", Box::new(Up), Some("Cards")),
        key("down", Box::new(Down), Some("Cards")),
        key("left", Box::new(Left), Some("Cards")),
        key("right", Box::new(Right), Some("Cards")),
        key("enter", Box::new(Open), Some("Cards")),
        key("escape", Box::new(StopEditing), Some("Editing")),
        key("alt-up", Box::new(MoveEarlier), Some("Followup")),
        key("alt-down", Box::new(MoveLater), Some("Followup")),
        // "secondary" is Cmd on a Mac and Ctrl elsewhere.
        key("secondary-shift-enter", Box::new(SendNow), Some("Prompt")),
        // Before Escape, because the menu shows the first one.
        key("secondary-[", Box::new(Back), Some("Shell")),
        key("escape", Box::new(Back), Some("Shell")),
        key("secondary-k", Box::new(Search), Some("Shell")),
        key("secondary-n", Box::new(NewTask), Some("Shell")),
        key("secondary-b", Box::new(ToggleSidebar), Some("Shell")),
        key("secondary-shift-b", Box::new(ToggleChanges), Some("Shell")),
        key("secondary-j", Box::new(ToggleTerminal), Some("Shell")),
        key("ctrl-pageup", Box::new(PreviousSession), Some("Shell")),
        key("ctrl-pagedown", Box::new(NextSession), Some("Shell")),
        key("secondary-,", Box::new(OpenSettings), Some("Shell")),
        key("alt-pageup", Box::new(PreviousQuestion), Some("Shell")),
        key("alt-pagedown", Box::new(NextQuestion), Some("Shell")),
        key("pageup", Box::new(PageUp), Some("Shell")),
        key("pagedown", Box::new(PageDown), Some("Shell")),
        // In the box they would only move the cursor by its few lines.
        key("pageup", Box::new(PageUp), Some("Prompt > Input")),
        key("pagedown", Box::new(PageDown), Some("Prompt > Input")),
        // The menu of the chosen session, or of a file or picture in a text. The kit has Shift+F10 for it; these are the key of
        // a PC and what a Mac uses.
        key("menu", Box::new(ShowContextMenu), Some("Cards || Opens")),
        key("ctrl-enter", Box::new(ShowContextMenu), Some("Cards || Opens")),
        key("secondary-/", Box::new(menu::Shortcuts), None),
        key("secondary-q", Box::new(Quit), None),
    ];
    cx.bind_keys(keys);
    menu::bind_keys(cx);
    terminal::bind_keys(cx);
}

/// What every view needs.
#[derive(Clone)]
pub struct Shared {
    pub backend: Arc<Backend>,
    /// What was typed: follow-ups by session, and a new task by `new_task::DRAFT`.
    pub drafts: Arc<Mutex<Drafts>>,
    /// Answers that were begun, for who comes back to the question.
    pub said: Rc<RefCell<Vec<composer::Unsent>>>,
    /// They are written to the disk in a moment.
    pub saving: Rc<Cell<bool>>,
    /// Since when each session works.
    pub busy: Rc<RefCell<Working>>,
    pub layout: Rc<Cell<Layout>>,
    /// While Settings are open: whether their list stands beside the page. It does in every window, until the person hides it.
    pub listed: Rc<Cell<Option<bool>>>,
    /// The name of this computer. None until it was read.
    pub name: Rc<RefCell<Option<String>>>,
    /// The last choices on the New task page.
    pub last: Rc<RefCell<LastTask>>,
    /// The agents on this computer that can start a task. Empty until they have answered.
    pub starters: Rc<RefCell<Vec<Agent>>>,
    /// All sessions with the names they have here, the latest first, to name one in a text.
    pub sessions: Rc<RefCell<Vec<Arc<Session>>>>,
    /// Pins, own names and the archive.
    pub kept: Arc<Mutex<Kept>>,
    /// Folders of sessions that are not there any more.
    pub gone: Rc<RefCell<HashSet<PathBuf>>>,
    pub updates: Entity<updates::Updates>,
    /// The shells that were opened, by session. Outside the window, so they go on when it closes.
    pub terminals: Rc<RefCell<HashMap<String, Entity<Terminals>>>>,
}

impl Shared {
    pub fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Never hold two at once: the second one would wait for ever.
    pub fn drafts(&self) -> MutexGuard<'_, Drafts> {
        self.drafts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes them soon, and not for every letter.
    pub fn save_drafts(&self, cx: &App) {
        if self.saving.replace(true) {
            return;
        }
        let (drafts, saving) = (self.drafts.clone(), self.saving.clone());
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            saving.set(false);
            cx.background_spawn(async move { Drafts::save(&drafts) }).await;
        })
        .detach();
    }

    /// The other agent that can go on with the work of a session.
    pub fn next_agent(&self, session: &Session) -> Option<Agent> {
        next_agent(session, &self.starters.borrow(), &self.last.borrow().agent)
    }

    pub fn next_agents(&self, session: &Session) -> Vec<Agent> {
        next_agents(session, &self.starters.borrow())
    }

    /// The other accounts that can go on with a session, only for one of this device whose agent has several. AgentMind offers
    /// several only where the terms of the provider do not forbid it (`docs/adr/0029`).
    pub fn other_accounts(&self, session: &Session) -> Vec<Login> {
        let Some((agent, own)) = session.agent.zip(session.account.as_ref()) else { return Vec::new() };
        self.backend.accounts(agent).into_iter().filter(|login| login.id != own.id).collect()
    }

    /// The shells of a session on this device. One starts now if there is none.
    pub fn terminals(&self, session: &Session, cx: &mut App) -> Option<Entity<Terminals>> {
        let folder = session.folder.clone().filter(|_| session.computer.is_none())?;
        let known = self.terminals.borrow().get(&session.id).filter(|known| !known.read(cx).ended()).cloned();
        Some(known.unwrap_or_else(|| {
            // Programs in it work with the account of the session.
            let (backend, id) = (self.backend.clone(), session.id.clone());
            let new = cx.new(|cx| Terminals::new(folder, Arc::new(move || backend.terminal_of(&id)), cx));
            self.terminals.borrow_mut().insert(session.id.clone(), new.clone());
            new
        }))
    }

    /// A shell in which nothing ran yet, as the open one of its session.
    pub fn new_terminal(&self, session: &Session, cx: &mut App) -> Option<Entity<Terminal>> {
        let known = self.terminals.borrow().get(&session.id).is_some_and(|known| !known.read(cx).ended());
        let all = self.terminals(session, cx)?;
        if known { Some(all.update(cx, |all, cx| all.add(cx))) } else { all.read(cx).front() }
    }

    /// The session or its folder goes away.
    pub fn end_terminals(&self, session: &str, cx: &mut App) {
        let known = self.terminals.borrow_mut().remove(session);
        if let Some(terminals) = known {
            terminals.update(cx, |terminals, cx| terminals.end(cx));
        }
    }

    pub fn save_kept(&self, cx: &App) {
        let kept = self.kept.clone();
        cx.background_spawn(async move { Kept::save(&kept) }).detach();
    }

    pub fn keep_layout(&self, change: impl FnOnce(&mut Layout), cx: &App) {
        let mut layout = self.layout.get();
        change(&mut layout);
        if self.layout.replace(layout) != layout {
            cx.background_spawn(async move { layout.save() }).detach();
        }
    }

    /// How wide the sidebar is, open or not.
    pub fn sidebar(&self) -> Pixels {
        let [least, most] = theme::SIDEBAR_WIDTHS;
        px(self.layout.get().sidebar_width).clamp(least, most)
    }

    pub fn look(&self, look: Look, window: &mut Window, cx: &mut App) {
        self.keep_layout(|layout| layout.look = look, cx);
        theme::show(look, Some(window), cx);
    }
}

/// Opens a session, at the message, commit or file that was found by searching.
#[derive(Clone)]
pub struct OpenSession {
    pub id: String,
    pub hit: Option<Hit>,
}

/// The page has the whole window, because the person chose so or because the window is narrow.
fn folded(shared: &Shared, window: &Window) -> bool {
    !shared.listed.get().unwrap_or(window.viewport_size().width >= theme::ROOMY && shared.layout.get().sidebar_open)
}

/// Where the sidebar's button starts, after the window's buttons when they are at the left. It is the same whether the sidebar is open or not.
fn toggle_at(window: &Window, cx: &App) -> Pixels {
    if on_mac(window) {
        theme::TRAFFIC_LIGHTS_WIDTH
    } else {
        theme::CLOSE + shell::WINDOW_BUTTON * window_buttons(window, cx)[0].len() as f32
    }
}

/// Where the content of a page's header starts.
fn header_side(shared: &Shared, window: &Window, cx: &App) -> Pixels {
    if folded(shared, window) { toggle_at(window, cx) + theme::TOGGLE + theme::CLOSE } else { theme::PAGE }
}

/// Whether the Mac's three window buttons lie in the top left corner of the page.
fn on_mac(window: &Window) -> bool {
    cfg!(target_os = "macos") && !window.is_fullscreen()
}

/// A button in a title bar, or a row of them. On Windows a press there moves the window, unless something hides the bar from
/// the pointer completely: `block_mouse_except_scroll` does not.
fn in_bar(button: impl IntoElement) -> Div {
    div().flex_none().occlude().child(button)
}

/// The top row of a page. The window can be moved by it, and on Windows and Linux it ends with the window's buttons. Those that a Linux desktop puts at the left are drawn by the shell, in the corner of the window.
fn header(content: impl IntoElement, shared: &Shared, window: &Window, cx: &App) -> impl IntoElement {
    let left = header_side(shared, window, cx);
    // The kit would draw the left ones here, so then the right ones are drawn here too.
    let [at_left, at_right] = window_buttons(window, cx);
    let ours = (!at_left.is_empty()).then(|| {
        h_flex().flex_none().children(at_right.into_iter().map(|button| shell::window_button(button, window, cx)))
    });
    let bar = TitleBar::new()
        .window_controls(at_left.is_empty())
        .h(theme::HEADER)
        .pl(left)
        .bg(cx.theme().title_bar)
        .border_b_0();
    // The kit's bar is never narrower than what is in it, so the content stands outside its layout. Then a long title is cut.
    let content = h_flex().absolute().inset_0().pr(theme::NEAR).gap(px(10.)).child(content);
    div()
        .id("page-header")
        .flex_none()
        .w_full()
        .child(bar.child(div().relative().flex_1().h_full().child(content)).children(ours))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How far Page Down goes, so that the last lines stay in view.
pub const PAGE: f32 = 0.8;

/// Moves a page by so many of its heights, down when that is more than nothing.
fn scroll(page: &ScrollHandle, pages: f32) {
    let (at, most) = (page.offset(), page.max_offset().y);
    page.set_offset(point(at.x, (at.y - page.bounds().size.height * pages).clamp(-most, px(0.))));
}

/// Whether a menu has the keyboard. What only the pointer opened would lie over it.
fn in_menu(window: &Window) -> bool {
    window.context_stack().iter().any(|context| context.contains("PopupMenu"))
}

/// Draws a view from its last picture until the view itself changes. Screen readers need it drawn every time.
fn still<V: Render>(view: &Entity<V>, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        return view.clone().into_any_element();
    }
    AnyView::from(view.clone()).cached(StyleRefinement::default().size_full()).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    /// A bar of 200 px with a row of 50 px in it, and the place of the bar for the pointer.
    struct Bar(Rc<Cell<Option<HitboxId>>>);

    impl Render for Bar {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let place = self.0.clone();
            let bar = canvas(
                move |bounds, window, _| place.set(Some(window.insert_hitbox(bounds, HitboxBehavior::Normal).id)),
                |_, _, _, _| (),
            );
            let row = in_bar(div().id("row").overflow_x_scroll().child(div().size(px(50.))));
            div()
                .relative()
                .w(px(200.))
                .h(px(50.))
                .child(bar.absolute().inset_0())
                .child(div().absolute().top_0().left_0().child(row))
        }
    }

    #[gpui_kit::test]
    fn a_click_on_a_button_in_a_bar_does_not_reach_the_bar(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let place = Rc::new(Cell::new(None));
        let (_, cx) = cx.add_window_view(|_, _| Bar(place.clone()));
        let mut reaches = |x: f32| {
            cx.simulate_mouse_move(point(px(x), px(20.)), None, Modifiers::default());
            cx.run_until_parked();
            // Windows asks exactly this before it takes a press for one on the bar.
            cx.update(|window, _| place.get().unwrap().should_handle_scroll(window))
        };
        assert_eq!([reaches(20.), reaches(120.)], [false, true]);
    }
}
