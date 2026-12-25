// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod changes_view;
mod theme;
mod ui;

use agentmind_desktop::app::App as Backend;
use agentmind_desktop::drafts::Drafts;
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::{LastTask, Layout};
use agentmind_engine::Folders;
use gpui_kit::component::{ActiveTheme as _, TitleBar};
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn main() {
    let engine = Folders::find().map_err(|e| e.to_string()).and_then(Backend::open).map(Arc::new);
    let changes = async_channel::bounded(1);
    if let Ok(engine) = &engine {
        let changed = changes.0.clone();
        engine.start(move || {
            // A full channel means the window already knows it is out of date.
            let _ = changed.try_send(());
        });
    }
    let layout = Layout::load();
    // Outside the window, so what was typed is still there when it opens again.
    let last = Rc::new(RefCell::new(LastTask::load()));
    let kept = Arc::new(Mutex::new(Kept::load()));
    let drafts = Arc::new(Mutex::new(Drafts::load()));
    std::thread::spawn(ui::folder::find_code);
    let shared = engine.map(|backend| ui::Shared { backend, drafts: drafts.clone(), saving: Rc::default(), busy: Rc::default(), layout: Rc::new(Cell::new(layout)), last, name: Rc::default(), sessions: Rc::default(), kept });
    let running = shared.as_ref().ok().map(|shared| shared.backend.clone());
    let show = Rc::new(move |cx: &mut App| match shared.clone() {
        Ok(shared) => {
            let changes = changes.clone();
            open(cx, move |window, cx| cx.new(|cx| ui::Shell::new(shared, changes, window, cx)))
        }
        Err(why) => open(cx, |_, cx| cx.new(|_| Refused(why))),
    });
    // Before the first letter is drawn, because it is read only once.
    #[cfg(target_os = "macos")]
    theme::thin_letters();
    let app = gpui_kit::application().with_assets(ui::Icons);
    let again = show.clone();
    app.on_reopen(move |cx| again(cx));
    app.run(move |cx| {
        gpui_kit::init(cx);
        // Before the window opens, so it never shows the wrong look first.
        theme::apply(cx);
        theme::show(layout.look, None, cx);
        changes_view::bind_keys(cx);
        ui::bind_keys(cx);
        cx.on_action(|_: &ui::Quit, cx| cx.quit());
        // Closing the window quits everywhere but on a Mac. There the Dock opens it again and this menu quits.
        cx.set_menus([Menu::new("AgentMind").items([MenuItem::action("Settings…", ui::OpenSettings), MenuItem::separator(), MenuItem::action("Quit AgentMind", ui::Quit)])]);
        match running {
            Some(engine) => cx.on_app_quit(move |_| {
                Drafts::save(&drafts);
                engine.stop();
                async {}
            })
            .detach(),
            None => cx.set_quit_mode(QuitMode::LastWindowClosed),
        }
        show(cx);
    });
}

fn open<V: Render>(cx: &mut App, build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static) {
    let mut options = TitleBar::window_options();
    options.window_bounds = Some(WindowBounds::centered(None, theme::WINDOW, cx));
    options.window_min_size = Some(theme::SMALLEST_WINDOW);
    // On Linux the taskbar finds the name and the icon by it, in packaging/linux/agentmind.desktop.
    options.app_id = Some("agentmind".into());
    if let Some(bar) = &mut options.titlebar {
        bar.title = Some("AgentMind".into());
        bar.traffic_light_position = Some(theme::TRAFFIC_LIGHTS);
    }
    let opened = gpui_kit::open_window(options, cx, build);
    cx.spawn(async move |_| {
        // Without a window there is nothing to close, so the program would run on unseen.
        if let Err(e) = opened.await {
            eprintln!("agentmind: could not open the window: {e:#}");
            std::process::exit(1);
        }
    })
    .detach();
    cx.activate(true);
}

/// Why there is nothing to show, such as another AgentMind that is already running.
struct Refused(String);

impl Render for Refused {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = div().id("refused").role(Role::Status).text_size(theme::BODY).text_color(cx.theme().foreground);
        div().size_full().flex().items_center().justify_center().child(text.child(self.0.clone()))
    }
}
