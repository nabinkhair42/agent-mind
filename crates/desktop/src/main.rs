// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod changes_view;
mod theme;
mod ui;

use agentmind_desktop::layout::Layout;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() {
    gpui_kit::application().with_assets(ui::Icons).run(|cx| {
        gpui_kit::init(cx);
        // Before the window opens, so it never shows the wrong look first.
        let layout = Layout::load();
        theme::apply(cx);
        theme::show(layout.look, None, cx);
        changes_view::bind_keys(cx);
        ui::bind_keys(cx);
        cx.on_action(|_: &ui::Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let mut options = TitleBar::window_options();
        options.window_bounds = Some(WindowBounds::centered(None, theme::WINDOW, cx));
        options.window_min_size = Some(theme::SMALLEST_WINDOW);
        if let Some(bar) = &mut options.titlebar {
            bar.title = Some("AgentMind".into());
            bar.traffic_light_position = Some(theme::TRAFFIC_LIGHTS);
        }
        let opened = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| ui::Shell::new(layout, window, cx)));
        cx.spawn(async move |_| {
            // Without a window there is nothing to close, so the program would run on unseen.
            if let Err(e) = opened.await {
                eprintln!("agentmind: could not open the window: {e:#}");
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
}
