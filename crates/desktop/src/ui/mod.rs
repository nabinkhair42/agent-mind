//! The window. It draws from memory only: everything that touches the disk runs in the background.

#[cfg(feature = "driver")]
pub mod all_parts;
mod agent_menu;
mod agents;
mod aside;
mod background;
pub mod badge;
mod board;
mod command;
mod commits;
mod composer;
pub mod files;
pub mod folder;
mod gallery;
mod icons;
mod in_context;
pub mod links;
pub mod live;
mod marks;
pub mod menu;
mod model_menu;
pub mod named;
mod needs_you;
mod new_task;
pub mod notify;
pub mod panel;
pub mod parts;
mod picker;
pub mod picture;
pub mod popup;
mod preview;
mod results;
pub mod runs;
pub mod secret;
mod session_menu;
mod session_view;
mod settings;
mod share;
mod shell;
pub mod shortcuts;
pub mod sidebar;
mod small;
mod status_bar;
pub mod talks;
pub mod terminal;
pub mod transcript;
#[cfg(any(windows, target_os = "linux"))]
#[cfg_attr(target_os = "linux", path = "tray_linux.rs")]
pub mod tray;
mod update_window;
pub mod updates;
mod wishes;

pub use icons::Icons;
pub use shell::Shell;

use crate::theme;
use agentmind_desktop::app::{App as Backend, HERE, Login, Other};
use agentmind_desktop::drafts::Drafts;
use agentmind_desktop::graph::{Agent, Hit, Session};
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::{Accent, LastTask, Layout, Look, Shortcuts, WhereLeft};
use agentmind_desktop::task::next_agents;
use agentmind_desktop::working::Working;
use gpui_kit::component::input::{Copy, Cut, Paste};
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex};
use gpui_kit::*;
pub use parts::PAGE;
use parts::scroll;
use shell::window_buttons;
pub use shortcuts::EnterJoins;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use terminal::{At, Environment, Terminal, Terminals};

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
        WidenPanel,
        ShowChanges,
        ShowFiles,
        FindFile,
        PreviousSession,
        NextSession,
        PreviousTab,
        NextTab,
        OpenSettings,
        PreviousQuestion,
        NextQuestion,
        Rename,
        Delete,
        StopEditing,
        MoveEarlier,
        MoveLater,
        PageUp,
        PageDown,
        SendNow,
        IntoCard,
        IntoCardFromEnd,
        ToCards,
        Quit
    ]
);

/// The providers for the button for updates, as Settings > Providers knows them.
pub fn keep_looking(shared: Shared, cx: &mut App) {
    settings::keep_looking(shared, cx);
}

pub fn bind_keys(changed: Shortcuts, cx: &mut App) {
    shortcuts::start(changed, cx);
}

/// The keys that nobody can change.
fn bind_others(cx: &mut App) {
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
        // Deeper than the kit's root, whose Tab would go to the first button of the page, and the shell's Escape.
        key("tab", Box::new(IntoCard), Some("Cards")),
        key("shift-tab", Box::new(IntoCardFromEnd), Some("Cards")),
        key("escape", Box::new(ToCards), Some("NeedsYou && !Cards")),
        key("escape", Box::new(StopEditing), Some("Editing")),
        key("alt-up", Box::new(MoveEarlier), Some("Followup || Wishes")),
        key("alt-down", Box::new(MoveLater), Some("Followup || Wishes")),
        // "secondary" is Cmd on a Mac and Ctrl elsewhere.
        // Before Escape, because the menu shows the first one.
        key("secondary-[", Box::new(Back), Some("Shell")),
        key("escape", Box::new(Back), Some("Shell")),
        key("alt-pageup", Box::new(PreviousQuestion), Some("Shell")),
        key("alt-pagedown", Box::new(NextQuestion), Some("Shell")),
        key("pageup", Box::new(PageUp), Some("Shell")),
        key("pagedown", Box::new(PageDown), Some("Shell")),
        // In the box they would only move the cursor by its few lines.
        key("pageup", Box::new(PageUp), Some("Prompt > Input")),
        key("pagedown", Box::new(PageDown), Some("Prompt > Input")),
        // The menu of the chosen session, or of a file or picture in a text. The kit has Shift+F10 for it; these are
        // the key of a PC and what a Mac uses.
        key("menu", Box::new(ShowContextMenu), Some("Cards || Opens || FileTree")),
        key("ctrl-enter", Box::new(ShowContextMenu), Some("Cards || Opens || FileTree")),
        // The keys of a file manager, for the tree of the Files tab. Enter is taken there: it opens the file.
        key("f2", Box::new(Rename), Some("FileTree")),
        key("delete", Box::new(Delete), Some("FileTree")),
        key("secondary-backspace", Box::new(Delete), Some("FileTree")),
        key("secondary-x", Box::new(Cut), Some("FileTree")),
        key("secondary-c", Box::new(Copy), Some("FileTree")),
        key("secondary-v", Box::new(Paste), Some("FileTree")),
        key("secondary-/", Box::new(menu::Shortcuts), None),
        key("secondary-q", Box::new(Quit), None),
        // The later one wins for the key. The menu shows the key of the first one, and quits at once.
        key("secondary-q", Box::new(menu::AskToQuit), None),
    ];
    cx.bind_keys(keys);
}

#[derive(Clone)]
pub struct Shared {
    pub backend: Arc<Backend>,
    /// What was typed: follow-ups by session, and a new task by `new_task::DRAFT`.
    pub drafts: Arc<Mutex<Drafts>>,
    /// Answers that were begun, for who comes back to the question.
    pub said: Rc<RefCell<Vec<composer::Unsent>>>,
    pub saving: Rc<Cell<bool>>,
    pub busy: Rc<RefCell<Working>>,
    pub layout: Rc<Cell<Layout>>,
    /// While Settings are open: whether their list stands beside the page. It does in every window, until the person
    /// hides it.
    pub listed: Rc<Cell<Option<bool>>>,
    /// The name of this computer. None until it was read.
    pub name: Rc<RefCell<Option<String>>>,
    pub last: Rc<RefCell<LastTask>>,
    /// Kept when it changes, in every window, so the last one counts.
    pub left: Rc<RefCell<WhereLeft>>,
    /// The agents on this computer that can start a task. Empty until they have answered.
    pub starters: Rc<RefCell<Vec<Agent>>>,
    /// No program of an agent starts by itself until the first question about the import was answered (issue 90).
    pub held: Rc<Cell<bool>>,
    /// With the names they have here, the latest first.
    pub sessions: Rc<RefCell<Vec<Arc<Session>>>>,
    /// In the order of the tabs. The shell keeps it.
    pub tabs: Rc<RefCell<Vec<Arc<Session>>>>,
    pub tab_row: ScrollHandle,
    pub kept: Arc<Mutex<Kept>>,
    pub gone: Rc<RefCell<HashSet<PathBuf>>>,
    pub wishes: Entity<wishes::List>,
    pub updates: Entity<updates::Updates>,
    /// The shells that were opened, by session or by `new_task::DRAFT`. Outside the window, so they go on when it
    /// closes.
    pub terminals: Rc<RefCell<HashMap<String, Entity<Terminals>>>>,
    pub runs: Entity<runs::Runs>,
    /// The local day and how far its time is from UTC, in seconds. Empty until the list of sessions was read.
    pub clock: Rc<RefCell<(String, i64)>>,
}

enum Copilot {
    Checking,
    Failed(i64),
    InEditor(bool),
}

#[derive(Default)]
struct Copilots(HashMap<String, Copilot>);

impl Global for Copilots {}

impl Shared {
    /// The device of a finished session sends no editor name. Only terminal Copilot can keep the
    /// session under another account. Asking that question reads the source without starting Copilot.
    fn in_vscode(&self, session: &Session, cx: &mut App) -> Result<bool, &'static str> {
        if session.agent != Some(Agent::Copilot) || session.computer.is_none() || session.is_open() {
            return Ok(session.in_vscode);
        }
        let known = &mut cx.default_global::<Copilots>().0;
        const CHECKING: &str = "Checking which Copilot";
        match known.get(&session.id) {
            Some(Copilot::InEditor(editor)) => return Ok(*editor),
            Some(Copilot::Checking) => return Err(CHECKING),
            Some(Copilot::Failed(at)) if now() - at < 30 => return Err("Could not check which Copilot"),
            _ => {}
        }
        if session.state == agentmind_desktop::graph::State::Elsewhere {
            return Err("Device offline");
        }
        known.insert(session.id.clone(), Copilot::Checking);
        let (backend, id) = (self.backend.clone(), session.id.clone());
        cx.spawn(async move |cx| {
            let asked = id.clone();
            let result = cx.background_spawn(async move { backend.moving(&asked, Agent::Copilot, None) }).await;
            let editor = match result {
                Ok((whole, _)) => Copilot::InEditor(!whole),
                Err(_) => Copilot::Failed(now()),
            };
            cx.update(|cx| {
                cx.default_global::<Copilots>().0.insert(id, editor);
                cx.refresh_windows();
            });
        })
        .detach();
        Err(CHECKING)
    }

    /// `at` in local time as a message of the record has it: `2026-01-31 14:05`. Empty while that is not known.
    pub fn local(&self, at: i64) -> String {
        let (today, offset) = &*self.clock.borrow();
        agentmind_desktop::words::local(at, *offset, today)
    }

    pub fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A rename, a move or the archive: what changes in names, projects and archive goes to the engine, which tells
    /// every connected device. Only memory, as `kept`.
    pub fn change_marks<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> T {
        let mut kept = self.kept();
        let before = kept.three();
        let done = change(&mut kept);
        for (session, marked) in kept.marks_since(&before) {
            match self.backend.mark(&session, marked) {
                Ok(changes) => kept.sent(changes),
                Err(why) => eprintln!("agentmind: a change of a session stays on this device: {why}"),
            }
        }
        done
    }

    /// Never hold two at once: the second one would wait for ever.
    pub fn drafts(&self) -> MutexGuard<'_, Drafts> {
        self.drafts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn share_picks(&self) {
        let picks = std::mem::take(&mut self.drafts().picks);
        picks.into_iter().for_each(|(session, pick, on)| self.backend.pick(&session, pick, on));
    }

    /// The texts that were on their way to the queue at the last Quit come back into their boxes, those of `queued`
    /// excepted. On the window's thread, and every open box shows them in the same step, so that nothing that the
    /// person types writes over them (issue 110).
    pub fn come_back(&self, queued: &[String], cx: &mut App) {
        self.drafts().come_back(queued);
        cx.set_global(composer::CameBack);
        self.save_drafts(cx);
    }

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

    fn page_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width - if folded(self, window) { px(0.) } else { self.sidebar() }
    }

    #[cfg(test)]
    pub fn made_up(data: std::path::PathBuf, cx: &mut TestAppContext) -> Self {
        agentmind_engine::app::without_agents();
        std::fs::create_dir_all(&data).unwrap();
        let folders = agentmind_engine::Folders { data, ..Default::default() };
        Self {
            backend: Arc::new(Backend::open(folders).unwrap()),
            drafts: Default::default(),
            said: Rc::default(),
            // Keeps the drafts of the test out of the person's own folder.
            saving: Rc::new(Cell::new(true)),
            busy: Rc::default(),
            layout: Rc::default(),
            listed: Rc::default(),
            name: Rc::default(),
            last: Rc::default(),
            left: Rc::default(),
            starters: Rc::default(),
            held: Rc::default(),
            sessions: Rc::default(),
            tabs: Rc::default(),
            tab_row: Default::default(),
            kept: Default::default(),
            gone: Rc::default(),
            terminals: Rc::default(),
            runs: cx.new(|_| runs::Runs::default()),
            clock: Rc::default(),
            wishes: cx.new(|_| Default::default()),
            updates: cx.new(|cx| updates::Updates::new(None, None, Default::default(), cx)),
        }
    }

    pub fn next_agents(&self, session: &Session) -> Vec<Agent> {
        next_agents(session, &self.starters.borrow())
    }

    /// The other accounts of its device that can go on with a session, when its agent has several there. AgentMind
    /// offers several only where the terms of the provider do not forbid it (`docs/adr/0029`).
    pub fn other_accounts(&self, session: &Session) -> Vec<Other> {
        let Some((agent, own)) = session.agent.zip(session.account.as_ref()) else { return Vec::new() };
        self.backend.others(&session.id, agent, own.id.as_deref())
    }

    /// As far as it is known. `account` is as in `Login::id`, one of `computer`.
    pub fn whose(&self, computer: &str, agent: Agent, account: Option<&str>) -> Option<Login> {
        self.backend.accounts_on(computer, agent).into_iter().find(|login| login.id.as_deref() == account)
    }

    /// Asks the agent's program, only when the person looks. An answer is good for some minutes.
    pub fn ask_whose<T: 'static>(&self, agent: Agent, account: Option<String>, cx: &mut Context<T>) {
        let backend = self.backend.clone();
        let ask = cx.background_spawn(async move { backend.signed_in(agent, account.as_deref(), false) });
        cx.spawn(async move |this, cx| {
            let _ = ask.await; // What is known stands there without it.
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The added account of `computer` that the person chose last for a new task there. None for the usual one.
    pub fn last_account(&self, computer: &str, agent: Agent) -> Option<Login> {
        let last = self.last.borrow().accounts.get(&account_key(computer, agent)).cloned()?;
        self.backend
            .accounts_on(computer, agent)
            .into_iter()
            .find(|login| !login.empty && login.id.as_ref() == Some(&last))
    }

    /// The shells of a session on a device of this person. One starts now if there is none.
    pub fn terminals(&self, session: &Session, cx: &mut App) -> Option<Entity<Terminals>> {
        let at = match (&session.computer, &session.folder) {
            (None, Some(folder)) => At::Here(folder.clone(), self.environment(session)),
            (Some(name), _) if session.system.is_some() => {
                At::There(self.backend.clone(), session.id.clone(), name.clone().into())
            }
            _ => return None,
        };
        let known = self.terminals.borrow().get(&session.id).filter(|known| !known.read(cx).ended()).cloned();
        Some(known.unwrap_or_else(|| {
            let new = cx.new(|cx| Terminals::new(at, cx));
            self.terminals.borrow_mut().insert(session.id.clone(), new.clone());
            new
        }))
    }

    /// Programs in a shell work with the account of the session, or with the one that is chosen for a new task.
    fn environment(&self, session: &Session) -> Environment {
        let (backend, id) = (self.backend.clone(), session.id.clone());
        if id != new_task::DRAFT {
            return Arc::new(move || (backend.data(), backend.terminal_of(&id)));
        }
        let (agent, account) = (session.agent, session.account.as_ref().and_then(|login| login.id.clone()));
        Arc::new(move || {
            (backend.data(), agent.map(|agent| backend.terminal_for(agent, account.as_deref())).unwrap_or_default())
        })
    }

    fn surround(&self, known: &Entity<Terminals>, session: &Session, cx: &mut App) {
        known.update(cx, |known, _| {
            if let At::Here(_, more) = &mut known.at {
                *more = self.environment(session);
            }
        });
    }

    /// In another folder nobody would see the shells of the task any more, so they end.
    pub fn follow_task(&self, task: &Session, cx: &mut App) {
        let known = self.terminals.borrow().get(&task.id).cloned();
        match known {
            Some(known) if matches!(&known.read(cx).at, At::Here(folder, _) if task.folder.as_ref() == Some(folder)) => {
                self.surround(&known, task, cx)
            }
            _ => self.end_terminals(&task.id, cx),
        }
    }

    /// The new task became this session. Its shells go on there when it works in their folder, and end when it does
    /// not. Returns whether there are any.
    pub fn hand_terminals(&self, session: &Session, same: bool, cx: &mut App) -> bool {
        if !same {
            self.end_terminals(new_task::DRAFT, cx);
        }
        let known = self.terminals.borrow_mut().remove(new_task::DRAFT);
        let Some(known) = known.filter(|known| !known.read(cx).ended()) else { return false };
        self.surround(&known, session, cx);
        self.terminals.borrow_mut().insert(session.id.clone(), known);
        true
    }

    /// A shell in which nothing ran yet, as the open one of its session.
    pub fn new_terminal(&self, session: &Session, cx: &mut App) -> Option<Entity<Terminal>> {
        let known = self.terminals.borrow().get(&session.id).is_some_and(|known| !known.read(cx).ended());
        let all = self.terminals(session, cx)?;
        if known { Some(all.update(cx, |all, cx| all.add(cx))) } else { all.read(cx).front() }
    }

    pub fn end_terminals(&self, session: &str, cx: &mut App) {
        let known = self.terminals.borrow_mut().remove(session);
        if let Some(terminals) = known {
            terminals.update(cx, |terminals, cx| terminals.end(cx));
        }
    }

    /// Not in a test, which would write over what the person has.
    pub fn save_kept(&self, cx: &App) {
        // Every change of the unread marks comes here.
        self.show_badge(cx);
        if cfg!(test) {
            return;
        }
        let (kept, backend) = (self.kept.clone(), self.backend.clone());
        cx.background_spawn(async move {
            let pinned = kept.lock().unwrap_or_else(PoisonError::into_inner).pinned.clone();
            Kept::save(&kept);
            backend.note_pins(&pinned)
        })
        .detach();
    }

    pub fn keep_left(&self, left: WhereLeft, cx: &App) {
        // As in `save_kept`.
        if self.left.replace(left.clone()) != left && !cfg!(test) {
            let save = left.save();
            cx.background_spawn(async move { save() }).detach();
        }
    }

    pub fn keep_layout(&self, change: impl FnOnce(&mut Layout), cx: &App) {
        let mut layout = self.layout.get();
        change(&mut layout);
        // As in `save_kept`.
        if self.layout.replace(layout) != layout && !cfg!(test) {
            let save = layout.save();
            cx.background_spawn(async move { save() }).detach();
        }
    }

    pub fn sidebar(&self) -> Pixels {
        let [least, most] = theme::SIDEBAR_WIDTHS;
        px(self.layout.get().sidebar_width).clamp(least, most)
    }

    pub fn look(&self, look: Look, window: &mut Window, cx: &mut App) {
        self.keep_layout(|layout| layout.look = look, cx);
        theme::show(look, Some(window), cx);
    }

    pub fn accent(&self, accent: Accent, window: &mut Window, cx: &mut App) {
        self.keep_layout(|layout| layout.accent = accent, cx);
        theme::paint(accent, cx);
        theme::show(self.layout.get().look, Some(window), cx);
    }
}

/// A click on a skill. `task` is the device, the agent and the folder of a new task, else it is of the session.
#[derive(Clone)]
pub struct OpenSkill {
    pub name: String,
    pub task: Option<(String, agentmind_desktop::graph::Agent, String)>,
    /// The copy of a long pasted text, which opens in the same place. Then `name` is its first words.
    pub paste: Option<String>,
}

#[derive(Clone)]
pub struct OpenSession {
    pub id: String,
    pub hit: Option<Hit>,
}

/// Each device has its own accounts. The engine reads those of this one too, see `Last` in `wanted.rs`.
fn account_key(computer: &str, agent: Agent) -> String {
    if computer == HERE { agent.name().into() } else { format!("{computer}/{}", agent.name()) }
}

fn folded(shared: &Shared, window: &Window) -> bool {
    !shared.listed.get().unwrap_or(window.viewport_size().width >= theme::ROOMY && shared.layout.get().sidebar_open)
}

/// Where the sidebar's button starts: after the window's buttons when they are at the left.
fn toggle_at(window: &Window, cx: &App) -> Pixels {
    if on_mac(window) {
        theme::TRAFFIC_LIGHTS_WIDTH
    } else {
        theme::CLOSE + shell::WINDOW_BUTTON * window_buttons(window, cx)[0].len() as f32
    }
}

fn header_side(shared: &Shared, window: &Window, cx: &App) -> Pixels {
    if folded(shared, window) { toggle_at(window, cx) + theme::TOGGLE + theme::CLOSE } else { theme::PAGE }
}

fn on_mac(window: &Window) -> bool {
    cfg!(target_os = "macos") && !window.is_fullscreen()
}

/// Always on Windows, and on Linux when the app draws them there. The page header then goes over the panel too.
fn buttons_at_right(window: &Window, cx: &App) -> bool {
    cfg!(windows) || !window_buttons(window, cx)[1].is_empty()
}

/// A button in a title bar, or a row of them. On Windows a press there moves the window, unless something hides the bar
/// from the pointer completely: `block_mouse_except_scroll` does not.
fn in_bar(button: impl IntoElement) -> Div {
    div().flex_none().occlude().child(button)
}

/// On Windows and Linux it ends with the window's buttons. Those that a Linux desktop puts at the left the shell draws.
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
    // The kit's bar is never narrower than what is in it, so the content stands outside its layout. Then a long title
    // is cut.
    let content = h_flex().absolute().inset_0().pr(theme::NEAR).gap(px(10.)).child(content);
    div()
        .id("page-header")
        .flex_none()
        .w_full()
        .child(bar.child(div().relative().flex_1().h_full().child(content)).children(ours))
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// What only the pointer opened would lie over the menu.
fn in_menu(window: &Window) -> bool {
    window.context_stack().iter().any(|context| context.contains("PopupMenu"))
}

/// Screen readers need it drawn every time.
fn still<V: Render>(view: &Entity<V>, window: &Window) -> AnyElement {
    if window.is_a11y_active() {
        return view.clone().into_any_element();
    }
    AnyView::from(view.clone()).cached(StyleRefinement::default().size_full()).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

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
    fn the_shells_of_a_new_task_go_on_in_its_session_or_end(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-task-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            let of = |id: &str, folder: Option<&str>| Session {
                id: id.into(),
                folder: folder.map(Into::into),
                ..Session::default()
            };
            let (shop, session) = (of(new_task::DRAFT, Some("shop")), of("session:a", Some("shop")));
            let first = shared.terminals(&shop, cx).unwrap();
            shared.follow_task(&shop, cx);
            assert!(shared.hand_terminals(&session, true, cx));
            assert!(shared.terminals(&session, cx) == Some(first), "the same shell");
            assert!(!shared.hand_terminals(&session, true, cx), "the next task has none");
            let leave: [&dyn Fn(&mut App); 3] = [
                &|cx| shared.follow_task(&of(new_task::DRAFT, Some("blog")), cx),
                &|cx| shared.follow_task(&of(new_task::DRAFT, None), cx),
                &|cx| assert!(!shared.hand_terminals(&of("session:b", Some("tree")), false, cx)),
            ];
            for leave in leave {
                let shells = shared.terminals(&shop, cx).unwrap();
                leave(cx);
                assert!(shells.read(cx).ended());
                assert_eq!(shared.terminals.borrow().len(), 1);
            }
        });
        let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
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
