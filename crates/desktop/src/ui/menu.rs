//! The menu of the app: the menu bar on a Mac, and a row in the window on Windows.

use super::settings::Page;
use super::sidebar::Go;
use super::updates::Updates;
use super::{
    Back, NewTask, NextQuestion, NextSession, OpenSettings, PageDown, PageUp, PreviousQuestion, PreviousSession, Quit,
    Search, SendNow, Shell, ToggleChanges, ToggleSidebar, ToggleTerminal, parts,
};
use crate::theme;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::global_state::GlobalState;
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

actions!(
    agentmind,
    [
        About,
        CheckForUpdates,
        RestartToUpdate,
        HideApp,
        HideOthers,
        ShowAll,
        CloseWindow,
        ShowBoard,
        FullScreen,
        Minimize,
        Zoom,
        BringToFront,
        Shortcuts
    ]
);
// Nothing handles it, so its item is dimmed.
actions!(agentmind, [Unavailable]);

/// Windows has no menu bar, so there it is part of the window, as in Codex.
pub const IN_WINDOW: bool = cfg!(windows);

/// What the names of the items and what can be chosen depend on.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Now {
    pub window: bool,
    pub full: bool,
    pub sidebar: bool,
    /// Whether the side panel of the session on screen is open. None without a session.
    pub changes: Option<bool>,
    pub back: bool,
    pub previous: bool,
    pub next: bool,
    /// A newer version waits for the next start.
    pub update: bool,
}

struct Shown(Now);

impl Global for Shown {}

pub fn bind_keys(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("f11", FullScreen, None)]);
    }
}

/// Shows the menu as it is now. Returns whether it looked different before.
pub fn show(now: Now, cx: &mut App) -> bool {
    if cx.try_global::<Shown>().is_some_and(|shown| shown.0 == now) {
        return false;
    }
    cx.set_global(Shown(now));
    let menus = menus(cfg!(target_os = "macos"), now);
    if IN_WINDOW {
        GlobalState::global_mut(cx).set_app_menus(menus.into_iter().map(Menu::owned).collect());
    } else {
        cx.set_menus(menus);
    }
    true
}

/// The window has closed.
pub fn without_window(cx: &mut App) {
    let update = cx.try_global::<Shown>().is_some_and(|shown| shown.0.update);
    show(Now { update, ..Now::default() }, cx);
}

fn menus(mac: bool, now: Now) -> Vec<Menu> {
    let line = MenuItem::separator;
    // An item that needs the window is dimmed without one.
    fn windowed(name: &'static str, action: impl Action, now: Now) -> MenuItem {
        if now.window { MenuItem::action(name, action) } else { MenuItem::action(name, Unavailable).disabled(true) }
    }
    let update = if now.update {
        MenuItem::action("Restart to Update", RestartToUpdate)
    } else {
        MenuItem::action("Check for Updates…", CheckForUpdates)
    };
    let settings = MenuItem::action("Settings…", OpenSettings);
    let edit = Menu::new("Edit").items([
        MenuItem::os_action("Undo", Undo, OsAction::Undo),
        MenuItem::os_action("Redo", Redo, OsAction::Redo),
        line(),
        MenuItem::os_action("Cut", Cut, OsAction::Cut),
        MenuItem::os_action("Copy", Copy, OsAction::Copy),
        MenuItem::os_action("Paste", Paste, OsAction::Paste),
        line(),
        MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
    ]);
    let view = Menu::new("View").items([
        MenuItem::action("Board", ShowBoard).disabled(!now.window),
        line(),
        MenuItem::action(if now.sidebar { "Hide Sidebar" } else { "Show Sidebar" }, ToggleSidebar)
            .disabled(!now.window),
        MenuItem::action(if now.changes == Some(true) { "Hide Changes" } else { "Show Changes" }, ToggleChanges)
            .disabled(now.changes.is_none()),
        MenuItem::action("Terminal", ToggleTerminal).disabled(now.changes.is_none()),
        line(),
        MenuItem::action("Back", Back).disabled(!now.back),
        MenuItem::action("Previous Session", PreviousSession).disabled(!now.previous),
        MenuItem::action("Next Session", NextSession).disabled(!now.next),
        line(),
        windowed(if now.full { "Exit Full Screen" } else { "Enter Full Screen" }, FullScreen, now),
    ]);
    let file = [MenuItem::action("New Task", NewTask), MenuItem::action("Search…", Search), line()];
    let shortcuts = MenuItem::action("Keyboard Shortcuts", Shortcuts);
    if !mac {
        return vec![
            Menu::new("File").items(file.into_iter().chain([
                settings,
                line(),
                MenuItem::action("Quit AgentMind", Quit),
            ])),
            edit,
            view,
            Menu::new("Help").items([shortcuts, line(), update, MenuItem::action("About AgentMind", About)]),
        ];
    }
    vec![
        Menu::new("AgentMind").items([
            MenuItem::action("About AgentMind", About),
            update,
            line(),
            settings,
            line(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            line(),
            MenuItem::action("Hide AgentMind", HideApp),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            line(),
            MenuItem::action("Quit AgentMind", Quit),
        ]),
        Menu::new("File").items(file.into_iter().chain([windowed("Close Window", CloseWindow, now)])),
        edit,
        view,
        // macOS adds the list of windows to a menu with this name.
        Menu::new("Window").items([
            windowed("Minimize", Minimize, now),
            windowed("Zoom", Zoom, now),
            line(),
            windowed("Bring All to Front", BringToFront, now),
        ]),
        Menu::new("Help").items([shortcuts]),
    ]
}

/// What is asked of the window from outside it.
pub type Ask = Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

/// Opens this page, over whatever is there.
pub fn to(go: Go) -> Ask {
    Box::new(move |shell, window, cx| {
        // An open search stays as it is.
        if go != Go::Search {
            window.close_all_dialogs(cx);
        }
        shell.go(go, window, cx)
    })
}

/// What works also when there is nothing to show but a reason.
pub fn handle(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringToFront, cx| cx.activate(true));
    cx.on_action(|_: &About, cx| about(cx));
    cx.on_action(|_: &CloseWindow, cx| in_window(cx, |window, _| window.remove_window()));
    cx.on_action(|_: &Minimize, cx| in_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_window(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &FullScreen, cx| in_window(cx, |window, _| window.toggle_fullscreen()));
}

/// What needs the window's data. `ask` opens the window when it is closed.
pub fn handle_asks(updates: Entity<Updates>, ask: impl Fn(Ask, &mut App) + Clone + 'static, cx: &mut App) {
    let open = ask.clone();
    cx.on_action(move |_: &NewTask, cx| open(to(Go::NewTask), cx));
    let open = ask.clone();
    cx.on_action(move |_: &Search, cx| open(to(Go::Search), cx));
    let open = ask.clone();
    cx.on_action(move |_: &OpenSettings, cx| open(to(Go::Settings(Page::General)), cx));
    let open = ask.clone();
    cx.on_action(move |_: &CheckForUpdates, cx| {
        updates.update(cx, |updates, cx| updates.look(false, cx));
        open(to(Go::Settings(Page::General)), cx)
    });
    cx.on_action(move |_: &Shortcuts, cx| ask(Box::new(|_, window, cx| shortcuts(window, cx)), cx));
    // The new version is put in place at the end of this one, in `main`.
    cx.on_action(|_: &RestartToUpdate, cx| cx.restart());
}

/// Later, because the window is taken while an action from it runs. There is only one.
fn in_window(cx: &mut App, act: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        if let Some(window) = cx.windows().first() {
            let _ = window.update(cx, |_, window, cx| act(window, cx));
        }
    });
}

/// macOS has a panel for it, with the icon, the name and the version of the app.
#[cfg(target_os = "macos")]
fn about(cx: &mut App) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    cx.defer(|_| {
        if let Some(main) = MainThreadMarker::new() {
            NSApplication::sharedApplication(main).orderFrontStandardAboutPanel(None);
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn about(cx: &mut App) {
    in_window(cx, |window, cx| {
        drop(window.prompt(PromptLevel::Info, "AgentMind", Some(&super::updates::name()), &["OK"], cx))
    });
}

/// The keys that work, as they are bound here.
pub fn shortcuts(window: &mut Window, cx: &mut App) {
    window.close_all_dialogs(cx);
    window.open_dialog(cx, |dialog, _, cx| {
        let all: [(&str, &dyn Action); 16] = [
            ("New task", &NewTask),
            ("Search", &Search),
            ("Settings", &OpenSettings),
            ("Show or hide the sidebar", &ToggleSidebar),
            ("Show or hide the changes", &ToggleChanges),
            ("Show or hide the terminal", &ToggleTerminal),
            ("Back", &Back),
            ("Previous session", &PreviousSession),
            ("Next session", &NextSession),
            ("Previous question", &PreviousQuestion),
            ("Next question", &NextQuestion),
            ("Scroll a page up", &PageUp),
            ("Scroll a page down", &PageDown),
            ("Send a follow-up now", &SendNow),
            ("Full screen", &FullScreen),
            ("These shortcuts", &Shortcuts),
        ];
        let rows = all.map(|(name, action)| {
            h_flex()
                .h(theme::NAV_ROW)
                .justify_between()
                .child(name)
                .children(parts::keys(action, cx).map(|keys| parts::caps(&keys, cx)))
        });
        dialog
            .entrance(DialogEntrance::Fade)
            .centered()
            .rounded(theme::CARD_RADIUS)
            .title("Keyboard shortcuts")
            .w(theme::SHORTCUTS)
            .child(v_flex().text_size(theme::BODY).children(rows))
    });
}

#[cfg(test)]
mod tests {
    use super::{Now, menus};
    use gpui_kit::{Menu, OwnedMenuItem};

    /// Each menu with its items; a dimmed one stands in brackets.
    fn read(menus: Vec<Menu>) -> Vec<(String, Vec<String>)> {
        let item = |item: OwnedMenuItem| match item {
            OwnedMenuItem::Action { name, disabled: true, .. } => Some(format!("({name})")),
            OwnedMenuItem::Action { name, .. } => Some(name),
            OwnedMenuItem::SystemMenu(menu) => Some(menu.name.to_string()),
            _ => None,
        };
        menus
            .into_iter()
            .map(Menu::owned)
            .map(|menu| (menu.name.to_string(), menu.items.into_iter().filter_map(item).collect()))
            .collect()
    }

    #[test]
    fn the_menu_follows_the_window() {
        let session = Now {
            window: true,
            full: true,
            sidebar: true,
            changes: Some(false),
            back: true,
            previous: false,
            next: true,
            update: true,
        };
        let mac = read(menus(true, session));
        assert_eq!(
            mac.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
            ["AgentMind", "File", "Edit", "View", "Window", "Help"]
        );
        assert_eq!(
            mac[0].1,
            [
                "About AgentMind",
                "Restart to Update",
                "Settings…",
                "Services",
                "Hide AgentMind",
                "Hide Others",
                "Show All",
                "Quit AgentMind"
            ]
        );
        assert_eq!(mac[1].1, ["New Task", "Search…", "Close Window"]);
        assert_eq!(
            mac[3].1,
            [
                "Board",
                "Hide Sidebar",
                "Show Changes",
                "Terminal",
                "Back",
                "(Previous Session)",
                "Next Session",
                "Exit Full Screen"
            ]
        );

        let closed = read(menus(true, Now::default()));
        assert_eq!(closed[0].1[1], "Check for Updates…");
        assert_eq!(closed[1].1, ["New Task", "Search…", "(Close Window)"], "the first two open it");
        assert!(closed[3].1.iter().chain(&closed[4].1).all(|name| name.starts_with('(')));

        let windows = read(menus(false, session));
        assert_eq!(windows.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["File", "Edit", "View", "Help"]);
        assert_eq!(windows[0].1, ["New Task", "Search…", "Settings…", "Quit AgentMind"]);
        assert_eq!(windows[3].1, ["Keyboard Shortcuts", "Restart to Update", "About AgentMind"]);
    }
}
