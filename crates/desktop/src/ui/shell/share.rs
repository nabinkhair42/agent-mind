//! "What do you share with Ben's PC?" comes by itself once for each new device, one after the other (issue 138).

use super::Shell;
use crate::ui::share::choose;
use agentmind_desktop::share::{asks, not_looked_at};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Duration;

/// A device can come in without this window: another device of the team may let it in.
const LOOKS: Duration = Duration::from_secs(2);

/// In all windows, so that two windows never ask about one device.
static LOOKED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

#[derive(Default)]
pub(super) struct ToAsk {
    waiting: VecDeque<(String, String)>,
    open: bool,
}

impl Shell {
    pub(super) fn look_at_devices(window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOKS).await;
                if this.update_in(cx, |this, window, cx| this.look_for_new_devices(window, cx)).is_err() {
                    return;
                }
            }
        })
    }

    fn look_for_new_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let team = self.shared.backend.computers();
        let new = not_looked_at(team, &mut LOOKED.lock().unwrap_or_else(|held| held.into_inner()));
        if !new.is_empty() {
            let backend = self.shared.backend.clone();
            let read = cx.background_spawn(async move {
                let new = new.into_iter().filter(|device| asks(&backend.sharing(&device.id)));
                new.map(|device| (device.id, device.name)).collect::<Vec<_>>()
            });
            cx.spawn_in(window, async move |this, cx| {
                let new = read.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.to_ask.waiting.extend(new);
                    this.ask_next_device(window, cx);
                });
            })
            .detach();
        }
        self.ask_next_device(window, cx);
    }

    /// Never over another dialog, and after the question about the import.
    fn ask_next_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.to_ask.open || self.import_waits(false) || window.has_active_dialog(cx) {
            return;
        }
        let team = self.shared.backend.computers();
        // A device that was removed meanwhile is not asked about.
        let Some(device) = std::iter::from_fn(|| self.to_ask.waiting.pop_front())
            .find(|(id, _)| team.iter().any(|device| device.id == *id))
        else {
            return;
        };
        self.to_ask.open = true;
        let this = cx.weak_entity();
        let closed = Rc::new(move |_: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, _| this.to_ask.open = false);
        });
        choose(&self.shared, device, true, window, cx, closed);
    }
}
