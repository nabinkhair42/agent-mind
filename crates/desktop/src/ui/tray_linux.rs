//! The icon in the tray on Linux, over the StatusNotifierItem protocol on D-Bus. AgentMind goes on behind it when its window
//! is closed. Where no tray shows it, closing the window quits.

use agentmind_desktop::settings::IN_TRAY;
use gpui_kit::{App, AppContext as _, QuitMode};
use ksni::menu::StandardItem;
use ksni::{MenuItem, OfflineReason, TrayMethods};
use std::sync::atomic::Ordering;

enum Told {
    Open,
    Quit,
    /// Whether a tray shows the icon.
    Shows(bool),
}

struct Tray(async_channel::Sender<Told>);

impl Tray {
    fn tell(&self, told: Told) {
        let _ = self.0.try_send(told);
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "agentmind".into()
    }

    fn title(&self) -> String {
        "AgentMind".into()
    }

    /// The one that packaging/linux/build.sh installs.
    fn icon_name(&self) -> String {
        "agentmind".into()
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.tell(Told::Open);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, told: fn() -> Told| {
            let activate = Box::new(move |tray: &mut Self| tray.tell(told()));
            StandardItem { label: label.into(), activate, ..Default::default() }.into()
        };
        vec![item("Open AgentMind", || Told::Open), item("Quit AgentMind", || Told::Quit)]
    }

    fn watcher_online(&self) {
        self.tell(Told::Shows(true));
    }

    /// The desktop can only have restarted its panel, so this goes on. Another start of AgentMind opens the window too.
    fn watcher_offline(&self, _: OfflineReason) -> bool {
        self.tell(Told::Shows(false));
        true
    }
}

pub fn show(open: impl Fn(&mut App) + 'static, cx: &mut App) {
    let (tell, told) = async_channel::unbounded();
    cx.spawn(async move |cx| {
        // An error means that nothing shows it, as in GNOME without an extension.
        let Ok(_tray) = cx.background_spawn(Tray(tell).spawn()).await else { return };
        cx.update(|cx| goes_on(true, cx));
        while let Ok(told) = told.recv().await {
            cx.update(|cx| match told {
                Told::Open => open(cx),
                Told::Quit => cx.quit(),
                Told::Shows(shows) => goes_on(shows, cx),
            });
        }
    })
    .detach();
}

/// Whether AgentMind goes on when its window is closed.
fn goes_on(shows: bool, cx: &mut App) {
    IN_TRAY.store(shows, Ordering::Relaxed);
    cx.set_quit_mode(if shows { QuitMode::Explicit } else { QuitMode::Default });
}
