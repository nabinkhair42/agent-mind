//! The window. It draws from memory only: everything that touches the disk runs in the background.

mod agent_menu;
mod agents;
mod board;
mod commits;
mod composer;
pub mod folder;
mod icons;
mod marks;
mod new_task;
pub mod panel;
mod picker;
mod results;
pub mod secret;
mod session_menu;
mod session_view;
mod settings;
mod shell;
mod sidebar;
mod transcript;

pub use icons::Icons;
pub use shell::Shell;

use crate::theme;
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::drafts::Drafts;
use agentmind_desktop::graph::Session;
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::{LastTask, Layout, Look};
use agentmind_desktop::working::Working;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex};
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

actions!(agentmind, [Up, Down, Left, Right, Open, Back, Search, NewTask, ToggleSidebar, ToggleChanges, PreviousSession, NextSession, OpenSettings, PreviousQuestion, NextQuestion, StopEditing, MoveEarlier, MoveLater, SendNow, Pin, Rename, Archive, Quit]);

pub fn bind_keys(cx: &mut App) {
    let keys: [(&str, Box<dyn Action>, Option<&str>); 24] = [
        ("up", Box::new(Up), Some("Cards")),
        ("down", Box::new(Down), Some("Cards")),
        ("left", Box::new(Left), Some("Cards")),
        ("right", Box::new(Right), Some("Cards")),
        ("enter", Box::new(Open), Some("Cards")),
        ("escape", Box::new(Back), Some("Shell")),
        ("escape", Box::new(StopEditing), Some("Editing")),
        ("alt-up", Box::new(MoveEarlier), Some("Followup")),
        ("alt-down", Box::new(MoveLater), Some("Followup")),
        // "secondary" is Cmd on a Mac and Ctrl elsewhere.
        ("secondary-shift-enter", Box::new(SendNow), Some("Prompt")),
        ("secondary-[", Box::new(Back), Some("Shell")),
        ("secondary-k", Box::new(Search), Some("Shell")),
        ("secondary-n", Box::new(NewTask), Some("Shell")),
        ("secondary-b", Box::new(ToggleSidebar), Some("Shell")),
        ("secondary-shift-b", Box::new(ToggleChanges), Some("Shell")),
        ("ctrl-pageup", Box::new(PreviousSession), Some("Shell")),
        ("ctrl-pagedown", Box::new(NextSession), Some("Shell")),
        ("secondary-,", Box::new(OpenSettings), Some("Shell")),
        ("alt-pageup", Box::new(PreviousQuestion), Some("Shell")),
        ("alt-pagedown", Box::new(NextQuestion), Some("Shell")),
        // While the menu of a session is open.
        ("p", Box::new(Pin), Some("PopupMenu")),
        ("r", Box::new(Rename), Some("PopupMenu")),
        ("a", Box::new(Archive), Some("PopupMenu")),
        ("secondary-q", Box::new(Quit), None),
    ];
    let keys = keys.map(|(key, action, context)| {
        let context = context.map(|c| KeyBindingContextPredicate::parse(c).expect("a valid context").into());
        KeyBinding::load(key, action, context, true, None, cx).expect("a valid shortcut")
    });
    cx.bind_keys(keys);
}

/// What every view needs.
#[derive(Clone)]
pub struct Shared {
    pub backend: Arc<Backend>,
    /// What was typed: follow-ups by session, and a new task by `new_task::DRAFT`.
    pub drafts: Arc<Mutex<Drafts>>,
    /// They are written to the disk in a moment.
    pub saving: Rc<Cell<bool>>,
    /// Since when each session works.
    pub busy: Rc<RefCell<Working>>,
    pub layout: Rc<Cell<Layout>>,
    /// The name of this computer. None until it was read.
    pub name: Rc<RefCell<Option<String>>>,
    /// The last choices on the New task page.
    pub last: Rc<RefCell<LastTask>>,
    /// All sessions with the names they have here, the latest first, to name one in a text.
    pub sessions: Rc<RefCell<Vec<Arc<Session>>>>,
    /// Pins, own names and the archive.
    pub kept: Arc<Mutex<Kept>>,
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

    pub fn look(&self, look: Look, window: &mut Window, cx: &mut App) {
        self.keep_layout(|layout| layout.look = look, cx);
        theme::show(look, Some(window), cx);
    }
}

/// Opens a session, at one message when it was found by searching.
#[derive(Clone)]
pub struct OpenSession {
    pub id: String,
    pub message: Option<i64>,
}

/// The page has the whole window, because the person chose so or because the window is narrow.
fn folded(shared: &Shared, window: &Window) -> bool {
    window.viewport_size().width < theme::ROOMY || !shared.layout.get().sidebar_open
}

/// Where the sidebar's button starts. It never moves, whether the sidebar is open or not.
fn toggle_at(window: &Window) -> Pixels {
    if on_mac(window) { theme::TRAFFIC_LIGHTS_WIDTH } else { theme::CLOSE }
}

/// Whether the Mac's three window buttons lie in the top left corner of the page.
fn on_mac(window: &Window) -> bool {
    cfg!(target_os = "macos") && !window.is_fullscreen()
}

/// The top row of a page. The window can be moved by it, and on Windows and Linux it ends with the window's buttons.
fn header(content: impl IntoElement, shared: &Shared, window: &Window, cx: &App) -> impl IntoElement {
    let left = if folded(shared, window) { toggle_at(window) + theme::TOGGLE + theme::CLOSE } else { theme::PAGE };
    let bar = TitleBar::new().h(theme::HEADER).pl(left).bg(cx.theme().title_bar).border_b_0();
    // The kit's bar is never narrower than what is in it, so the content stands outside its layout. Then a long title is cut.
    let content = h_flex().absolute().inset_0().pr(theme::NEAR).gap(px(10.)).child(content);
    div().id("page-header").flex_none().w_full().child(bar.child(div().relative().flex_1().h_full().child(content)))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Draws a view from its last picture until the view itself changes. Screen readers need it drawn every time.
fn still<V: Render>(view: &Entity<V>, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        return view.clone().into_any_element();
    }
    AnyView::from(view.clone()).cached(StyleRefinement::default().size_full()).into_any_element()
}
