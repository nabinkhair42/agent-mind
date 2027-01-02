// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod changes_view;
mod files_view;
mod theme;
mod ui;

use agentmind_desktop::app::App as Backend;
use agentmind_desktop::drafts::Drafts;
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::{LastTask, Layout, Place, Shortcuts, WhereLeft};
use agentmind_desktop::update::{self, Source};
use agentmind_engine::Folders;
use agentmind_engine::start::{Start, VERSION, start};
use gpui_kit::component::{ActiveTheme as _, TitleBar, v_flex};
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ui::menu::Ask;
use ui::sidebar::Go;
use ui::updates::Updates;

/// How long a start waits for the AgentMind that runs before it says so.
const SOON: Duration = Duration::from_secs(1);

type Changes = (async_channel::Sender<()>, async_channel::Receiver<()>);

fn main() {
    // Asked by an AgentMind that is about to put this one in its place.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        return println!("{VERSION}");
    }
    let folders = Folders::find().map_err(|e| e.to_string());
    // Before the start, which makes the graph.
    let first = folders.as_ref().is_ok_and(|folders| !folders.graph().exists());
    let started = folders.as_ref().map_err(String::clone).and_then(|folders| start(folders, SOON));
    let started = match started {
        Ok(Start::Theirs) => return,
        Ok(Start::Mine(engine)) => Ok(Some(read_first(*engine))),
        Ok(Start::Waiting) => Ok(None),
        Err(why) => Err(why),
    };
    std::thread::spawn(ui::folder::find_code);
    // Before the first letter is drawn, because it is read only once.
    #[cfg(target_os = "macos")]
    theme::thin_letters();
    let app = gpui_kit::application().with_assets(ui::Icons);
    let main = Rc::new(Main {
        shared: RefCell::new(Err(WAITING.into())),
        changes: async_channel::bounded(1),
        front: RefCell::default(),
        alone: RefCell::new(Task::ready(())),
        first,
    });
    let again = main.clone();
    app.on_reopen(move |cx| again.show(None, cx));
    app.run(move |cx| {
        theme::apply(cx);
        gpui_kit::init(cx);
        cx.set_app_identity(APP_ID, "AgentMind");
        // Before the window opens, so it never shows the wrong look first.
        let layout = Layout::load();
        theme::paint(layout.accent, cx);
        theme::show(layout.look, None, cx);
        changes_view::bind_keys(cx);
        files_view::edit::bind_keys(cx);
        ui::bind_keys(Shortcuts::load(), cx);
        cx.set_global(ui::EnterJoins(layout.enter_joins));
        ui::menu::handle(cx);
        ui::menu::show(ui::menu::Now { window: true, ..Default::default() }, cx);
        let closed = main.clone();
        cx.on_window_closed(move |cx, _| {
            if cx.windows().is_empty() {
                ui::menu::without_window(cx);
                closed.read_alone(cx);
            }
        })
        .detach();
        match started {
            Ok(Some(engine)) => main.begin(engine, cx),
            Ok(None) => main.wait(folders.expect("there was something to wait for"), cx),
            Err(why) => {
                *main.shared.borrow_mut() = Err(why);
                cx.set_quit_mode(QuitMode::LastWindowClosed);
            }
        }
        // Only a test build has the page of all parts (ui/all_parts.rs).
        #[cfg(feature = "driver")]
        if std::env::var_os("AGENTMIND_ALL_PARTS").is_some() {
            return open(None, cx, |window, cx| cx.new(|cx| ui::all_parts::AllParts::new(window, cx)));
        }
        main.open(None, cx);
    });
}

/// While the window is made, so that its first picture has the sessions. Before the engine begins its work, because
/// whoever opens the graph then waits for who writes into it.
fn read_first(engine: Backend) -> Arc<Backend> {
    let engine = Arc::new(engine);
    let backend = engine.clone();
    std::thread::spawn(move || backend.first());
    engine
}

/// Windows shows notifications by it. The shortcut in packaging/windows/agentmind.nsi has the same one.
const APP_ID: &str = "local.agentmind.desktop";

/// Between two readings while there is no window.
const ALONE: Duration = Duration::from_secs(1);

const WAITING: &str = "Another AgentMind is still running on this device. This one opens as soon as that has closed.";

struct Main {
    shared: RefCell<Result<ui::Shared, String>>,
    changes: Changes,
    /// The window, also while it is closed.
    front: RefCell<Option<(AnyWindowHandle, WeakEntity<ui::Shell>)>>,
    alone: RefCell<Task<()>>,
    /// No AgentMind ran on this device before.
    first: bool,
}

impl Main {
    /// Reads what the person left only now, because the AgentMind before this one may just have saved it.
    fn begin(self: &Rc<Self>, engine: Arc<Backend>, cx: &mut App) {
        let changed = self.changes.0.clone();
        let drafts = Drafts::load();
        drafts.keep_files_of_drafts(&engine.data());
        let unsent = drafts.unsent();
        engine.start(move || {
            // A full channel means the window already knows it is out of date.
            let _ = changed.try_send(());
        });
        let (tell, told) = async_channel::unbounded();
        engine.on_start(move |newer| tell.try_send(newer).is_ok());
        let failed = update::clean();
        let mut kept = Kept::load();
        kept.begin(self.first);

        let layout = Rc::new(Cell::new(Layout::load()));
        engine.stay_awake(layout.get().awake);
        engine.go_on_after_reset(layout.get().after_reset);
        let (backend, most, put_away) = (engine.clone(), layout.get().at_once, layout.get().put_away);
        let pinned = kept.pinned.clone();
        cx.background_spawn(async move {
            backend.start_at_once(most).and(backend.put_finished_away(put_away)).and(backend.note_pins(&pinned))
        })
        .detach();
        let updates = cx.new(|cx| Updates::new(Source::find(), failed, kept.seen.clone(), cx));
        let shared = ui::Shared {
            backend: engine,
            drafts: Arc::new(Mutex::new(drafts)),
            said: Default::default(),
            saving: Rc::default(),
            busy: Rc::default(),
            layout,
            listed: Rc::default(),
            // Outside the window, so what was typed is still there when it opens again.
            last: Rc::new(RefCell::new(LastTask::load())),
            left: Rc::new(RefCell::new(WhereLeft::load())),
            name: Rc::default(),
            starters: Rc::default(),
            held: Rc::new(Cell::new(true)),
            sessions: Rc::default(),
            tabs: Rc::default(),
            tab_row: Default::default(),
            kept: Arc::new(Mutex::new(kept)),
            gone: Rc::default(),
            wishes: cx.new(|_| Default::default()),
            terminals: Rc::default(),
            runs: cx.new(|_| ui::runs::Runs::default()),
            clock: Rc::default(),
            updates: updates.clone(),
        };
        if self.first {
            shared.save_kept(cx);
        }
        if !unsent.is_empty() {
            let shared = shared.clone();
            cx.spawn(async move |cx| {
                let backend = shared.backend.clone();
                // Without an answer all of them come back, as before keys: the person sees them and decides.
                let queued = cx.background_spawn(async move { backend.queued_keys(&unsent) }).await;
                cx.update(|cx| shared.come_back(&queued.unwrap_or_default(), cx));
            })
            .detach();
        }
        shared.backend.on_archive();
        ui::keep_looking(shared.clone(), cx);
        let main = self.clone();
        ui::menu::handle_asks(updates.clone(), move |ask, cx| main.show(Some(ask), cx), cx);
        // Another start: a newer AgentMind gets the place, and for any other one this window comes to the front.
        let main = self.clone();
        cx.spawn(async move |cx| {
            while let Ok(newer) = told.recv().await {
                cx.update(|cx| if newer { cx.quit() } else { main.show(None, cx) });
            }
        })
        .detach();
        let backend = shared.backend.clone();
        cx.background_spawn(async move { agentmind_desktop::settings::move_add_on(&backend) }).detach();
        let (backend, drafts) = (shared.backend.clone(), shared.drafts.clone());
        if let Ok(folders) = Folders::find() {
            files_view::edit::read_left(folders.data, cx);
        }
        cx.on_app_quit(move |cx| {
            Drafts::save(&drafts);
            if let Ok(folders) = Folders::find() {
                files_view::edit::keep(&folders.data, cx);
            }
            // Never while a follow-up is being sent.
            let stopped = backend.stop();
            updates.read(cx).install(stopped);
            async {}
        })
        .detach();
        ui::badge::at_quit(cx);
        // On a Mac the Dock opens a closed window again, and elsewhere the icon in the tray. Without one, closing quits.
        cx.set_quit_mode(QuitMode::Default);
        #[cfg(any(windows, target_os = "linux"))]
        {
            let main = self.clone();
            ui::tray::show(move |cx| main.show(None, cx), cx);
        }
        let main = self.clone();
        ui::notify::on_click(move |session, cx| main.show(Some(ui::menu::to(Go::Session(session))), cx), cx);
        *self.shared.borrow_mut() = Ok(shared);
    }

    /// The window reads the sessions as long as it is there. After that this does, so that notifications still come.
    fn read_alone(self: &Rc<Self>, cx: &mut App) {
        let Ok(shared) = self.shared.borrow().as_ref().cloned() else { return };
        let changes = self.changes.1.clone();
        let mut before = shared.backend.seen();
        *self.alone.borrow_mut() = cx.spawn(async move |cx| {
            loop {
                let backend = shared.backend.clone();
                if let Ok(overview) = cx.background_spawn(async move { backend.overview() }).await {
                    cx.update(|cx| {
                        ui::notify::see(&overview, &shared.layout, &shared.kept, cx);
                        let mut kept = shared.kept();
                        let moved = before.as_ref().is_some_and(|before| {
                            // Both, because the window compares only with what it saw itself.
                            kept.moved(&before.sessions, &overview.sessions)
                                | kept.notice(&before.sessions, &overview.sessions, None, false)
                        });
                        drop(kept);
                        if moved {
                            shared.save_kept(cx);
                        }
                    });
                    before = Some(overview);
                }
                cx.background_executor().timer(ALONE).await;
                if changes.recv().await.is_err() {
                    return;
                }
            }
        });
    }

    fn wait(self: &Rc<Self>, folders: Folders, cx: &mut App) {
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let main = self.clone();
        cx.spawn(async move |cx| {
            let started = cx.background_spawn(async move { start(&folders, Duration::MAX) }).await;
            let waiting = cx.update(|cx| {
                match started {
                    Ok(Start::Mine(engine)) => main.begin(read_first(*engine), cx),
                    Ok(_) => cx.quit(),
                    Err(why) => *main.shared.borrow_mut() = Err(why),
                }
                cx.refresh_windows();
                cx.windows()
            });
            if main.shared.borrow().is_err() {
                return;
            }
            cx.update(|cx| main.show(None, cx));
            // Without any window the program would quit where closing the last one does that.
            while main.front.borrow().is_none() {
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            for window in waiting {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }

    /// Later, because the window is taken while an action from it runs.
    fn show(self: &Rc<Self>, ask: Option<Ask>, cx: &mut App) {
        let main = self.clone();
        cx.defer(move |cx| {
            let front = main.front.borrow().clone().filter(|(window, _)| cx.windows().contains(window));
            let Some((window, shell)) = front else { return main.open(ask, cx) };
            cx.activate(true);
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(ask) = ask {
                    let _ = shell.update(cx, |shell, cx| ask(shell, window, cx));
                }
            });
        });
    }

    fn open(self: &Rc<Self>, ask: Option<Ask>, cx: &mut App) {
        let main = self.clone();
        let Ok(shared) = self.shared.borrow().as_ref().cloned() else {
            return open(None, cx, |_, cx| cx.new(|_| Refused(main)));
        };
        *self.alone.borrow_mut() = Task::ready(());
        open(shared.layout.get().window, cx, move |window, cx| {
            let shell = cx.new(|cx| ui::Shell::new(shared, main.changes.clone(), window, cx));
            files_view::edit::guard_window(window, cx);
            main.front.replace(Some((window.window_handle(), shell.downgrade())));
            if let Some(ask) = ask {
                let shell = shell.clone();
                window.defer(cx, move |window, cx| shell.update(cx, |shell, cx| ask(shell, window, cx)));
            }
            shell
        })
    }
}

/// When its screen is gone, it comes to the middle of the first one, as large as it was.
fn bounds(was: Option<Place>, cx: &App) -> (Option<DisplayId>, WindowBounds) {
    let Some(was) = was else { return (None, WindowBounds::centered(None, theme::WINDOW, cx)) };
    let place = |place: Place| Bounds::new(point(px(place.x), px(place.y)), size(px(place.width), px(place.height)));
    let screen = cx
        .displays()
        .into_iter()
        .find(|screen| was.screen.is_some_and(|id| screen.uuid().is_ok_and(|uuid| uuid.into_bytes() == id)));
    let (id, bounds) = match screen {
        Some(screen) => {
            let room = screen.visible_bounds();
            (
                Some(screen.id()),
                place(was.within(
                    (room.origin.x.into(), room.origin.y.into()),
                    (room.size.width.into(), room.size.height.into()),
                )),
            )
        }
        None => (None, Bounds::centered(None, place(was).size, cx)),
    };
    (id, if was.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) })
}

fn open<V: Render>(was: Option<Place>, cx: &mut App, build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static) {
    let mut options = TitleBar::window_options();
    let (screen, bounds) = bounds(was, cx);
    (options.display_id, options.window_bounds) = (screen, Some(bounds));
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

struct Refused(Rc<Main>);

impl Render for Refused {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = div().id("refused").role(Role::Status).text_size(theme::BODY).text_color(cx.theme().foreground);
        let text = text.children(self.0.shared.borrow().as_ref().err().cloned());
        // With the window's own buttons on Windows and Linux.
        v_flex()
            .size_full()
            .child(TitleBar::new())
            .child(div().flex_1().flex().items_center().justify_center().child(text))
    }
}
