//! The icon beside the clock on Windows. AgentMind goes on behind it when its window is closed, so there has to be a way to
//! open it again and to quit it.

use agentmind_desktop::settings::IN_TRAY;
use gpui_kit::{App, QuitMode};
use std::sync::atomic::Ordering;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub fn show(open: impl Fn(&mut App) + 'static, cx: &mut App) {
    let tray = match icon() {
        Ok(tray) => tray,
        // Closing the window goes on to quit, or AgentMind would run where nobody can reach it.
        Err(e) => return eprintln!("agentmind: no icon beside the clock: {e}"),
    };
    let (tell, told) = async_channel::unbounded();
    let clicked = tell.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = tell.try_send(event.id.0 == QUIT);
    }));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(event, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) {
            let _ = clicked.try_send(false);
        }
    }));
    cx.spawn(async move |cx| {
        while let Ok(quit) = told.recv().await {
            cx.update(|cx| if quit { cx.quit() } else { open(cx) });
        }
    })
    .detach();
    // Windows leaves the icon of a program that just ends until the pointer comes over it.
    cx.on_app_quit(move |_| {
        let _ = tray.set_visible(false);
        async {}
    })
    .detach();
    cx.set_quit_mode(QuitMode::Explicit);
    IN_TRAY.store(true, Ordering::Relaxed);
}

const QUIT: &str = "quit";

fn icon() -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::with_items(&[
        &MenuItem::with_id("open", "Open AgentMind", true, None),
        &MenuItem::with_id(QUIT, "Quit AgentMind", true, None),
    ])?;
    // `build.rs` puts the icon into the program under this number.
    let icon = Icon::from_resource(1, None)?;
    Ok(TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("AgentMind")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?)
}
