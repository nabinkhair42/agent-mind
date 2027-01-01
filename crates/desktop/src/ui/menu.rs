//! The menu of the app: the menu bar on a Mac, and a row in the window on Windows.

use super::settings::Page;
use super::shortcuts::{self, FEATURES};
use super::sidebar::Go;
use super::updates::Updates;
use super::{
    Back, NewTask, NextQuestion, NextSession, OpenSettings, PageDown, PageUp, PreviousQuestion, PreviousSession, Quit,
    Search, Shell, ToggleChanges, ToggleSidebar, ToggleTerminal, parts,
};
use crate::theme;
use crate::ui::parts::{Toast, Tone};
use gpui_kit::component::global_state::GlobalState;
use gpui_kit::component::input::{Copy, Cut, MoveUp, Paste, Redo, SelectAll, Undo};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use std::time::{Duration, Instant};

actions!(
    agentmind,
    [
        About,
        AskToQuit,
        CheckForUpdates,
        ShowUpdates,
        RestartToUpdate,
        HideApp,
        HideOthers,
        ShowAll,
        Close,
        CloseWindow,
        ShowBoard,
        FullScreen,
        Minimize,
        Zoom,
        BringToFront,
        Shortcuts,
        ToggleStatusBar
    ]
);
// Nothing handles it, so its item is dimmed.
actions!(agentmind, [Unavailable]);

/// Windows has no menu bar, so there it is part of the window, as in Codex.
pub const IN_WINDOW: bool = cfg!(windows);

#[derive(Clone, Copy, PartialEq, Default)]
pub struct Now {
    pub window: bool,
    pub full: bool,
    pub sidebar: bool,
    /// Whether the side panel is open. None without a session.
    pub changes: Option<bool>,
    pub back: bool,
    pub previous: bool,
    pub next: bool,
    /// What `Close` closes before the window: a tab, Settings or New task.
    pub closes: Option<&'static str>,
    pub update: bool,
    pub status_bar: bool,
}

/// So long a second press of the key still quits.
const AGAIN: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Leaving(Option<Instant>);

impl Global for Leaving {}

struct Shown(Now);

impl Global for Shown {}

pub fn bind_keys(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("shift-cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("f11", FullScreen, None)]);
    }
}

/// Returns whether it looked different before.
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

/// The keys have changed, and the menu bar shows them.
pub fn again(cx: &mut App) {
    if cx.has_global::<Shown>() {
        let Shown(now) = cx.remove_global();
        show(now, cx);
    }
}

pub fn without_window(cx: &mut App) {
    let update = cx.try_global::<Shown>().is_some_and(|shown| shown.0.update);
    show(Now { update, ..Now::default() }, cx);
}

fn menus(mac: bool, now: Now) -> Vec<Menu> {
    let line = MenuItem::separator;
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
        windowed(
            if now.status_bar { "Hide Status Bar (Beta)" } else { "Show Status Bar (Beta)" },
            ToggleStatusBar,
            now,
        ),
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
        Menu::new("File").items(
            file.into_iter()
                .chain([windowed(now.closes.unwrap_or("Close Window"), Close, now)])
                .chain(now.closes.map(|_| MenuItem::action("Close Window", CloseWindow))),
        ),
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

pub type Ask = Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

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
    cx.on_action(|_: &Quit, cx| crate::files_view::edit::quit(cx));
    cx.on_action(|_: &AskToQuit, cx| ask_to_quit(cx));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringToFront, cx| cx.activate(true));
    cx.on_action(|_: &About, cx| about(cx));
    // Only where the shell has nothing to close.
    cx.on_action(|_: &Close, cx| {
        in_window(
            cx,
            |window, cx| {
                if window.has_active_dialog(cx) { window.close_dialog(cx) } else { window.remove_window() }
            },
        )
    });
    cx.on_action(|_: &CloseWindow, cx| in_window(cx, |window, _| window.remove_window()));
    cx.on_action(|_: &Minimize, cx| in_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_window(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &FullScreen, cx| in_window(cx, |window, _| window.toggle_fullscreen()));
}

/// `ask` opens the window when it is closed.
pub fn handle_asks(updates: Entity<Updates>, ask: impl Fn(Ask, &mut App) + Clone + 'static, cx: &mut App) {
    let open = ask.clone();
    cx.on_action(move |_: &NewTask, cx| open(to(Go::NewTask), cx));
    let open = ask.clone();
    cx.on_action(move |_: &Search, cx| open(to(Go::Search), cx));
    let open = ask.clone();
    cx.on_action(move |_: &OpenSettings, cx| open(to(Go::Settings(Page::General)), cx));
    let open = ask.clone();
    let all = updates.clone();
    // The new version is put in place at the end of this one, in `main`.
    cx.on_action(move |_: &RestartToUpdate, cx| all.update(cx, |all, cx| all.restart(cx)));
    let show = move |cx: &mut App| {
        let ask: Ask = Box::new(|shell, window, cx| {
            window.close_all_dialogs(cx);
            shell.show_updates(false, window, cx)
        });
        open(ask, cx)
    };
    let look = show.clone();
    cx.on_action(move |_: &CheckForUpdates, cx| {
        updates.update(cx, |updates, cx| updates.look(false, cx));
        look(cx)
    });
    cx.on_action(move |_: &ShowUpdates, cx| show(cx));
    cx.on_action(move |_: &Shortcuts, cx| ask(Box::new(|_, window, cx| shortcuts(window, cx)), cx));
}

/// The key is beside others, and the agents that AgentMind runs end with it. So it is pressed twice, as in Chrome.
fn ask_to_quit(cx: &mut App) {
    if cx.default_global::<Leaving>().0.replace(Instant::now()).is_some_and(|at| at.elapsed() < AGAIN) {
        return crate::files_view::edit::quit(cx);
    }
    in_window(cx, |window, cx| {
        let keys = parts::keys(&Quit, cx).map(|keys| Kbd::format(&keys)).unwrap_or_default();
        Toast::new("quit", Tone::Calm, format!("Press {keys} again to quit")).show(window, cx);
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(AGAIN).await;
                let _ = cx.update(|window, cx| Toast::close(&"quit".into(), window, cx));
            })
            .detach();
    });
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

/// Beside those that can be changed.
pub const OTHERS: [(&str, &dyn Action); 8] = [
    ("Back", &Back),
    ("Previous question", &PreviousQuestion),
    ("Next question", &NextQuestion),
    ("Scroll a page up", &PageUp),
    ("Scroll a page down", &PageDown),
    ("Bring back what you wrote before", &MoveUp),
    ("Full screen", &FullScreen),
    ("These shortcuts", &Shortcuts),
];

pub fn shortcuts(window: &mut Window, cx: &mut App) {
    window.close_all_dialogs(cx);
    let scroll = ScrollHandle::new();
    window.open_dialog(cx, move |dialog, window, cx| {
        let main =
            FEATURES.into_iter().flat_map(|(_, features)| features).map(|one| (shortcuts::title(one, cx), one.action));
        let rows = main.chain(OTHERS).filter_map(|(name, action)| {
            let caps = parts::caps(&parts::keys(action, cx)?, cx);
            Some(h_flex().h(theme::NAV_ROW).justify_between().child(name).child(caps))
        });
        let content = parts::Content {
            title: "Keyboard shortcuts".into(),
            about: "".into(),
            wide: theme::DIALOG,
            scroll: scroll.clone(),
            body: v_flex().text_size(theme::BODY).children(rows).into_any_element(),
            buttons: Vec::new(),
        };
        content.on(dialog, window, cx)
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
            closes: Some("Close Tab"),
            update: true,
            status_bar: false,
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
        assert_eq!(mac[1].1, ["New Task", "Search…", "Close Tab", "Close Window"]);
        assert_eq!(
            mac[3].1,
            [
                "Board",
                "Hide Sidebar",
                "Show Changes",
                "Terminal",
                "Show Status Bar (Beta)",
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
