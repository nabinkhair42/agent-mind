//! The model and the mode that the next message goes with.

use super::Composer;
use crate::ui::model_menu;
use crate::ui::popup::Row;
use agentmind_desktop::app::Mode;
use agentmind_desktop::task::{Picked, works_with};
use gpui_kit::*;
use std::rc::Rc;

impl Composer {
    pub(super) fn ask_models(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.asking = cx.spawn(async move |this, cx| {
            let models = cx.background_spawn(async move { backend.session_models(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.models = Some(models);
                cx.notify();
            });
        });
    }

    pub(super) fn ask_modes(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.asking_modes = cx.spawn(async move |this, cx| {
            // Without an answer nothing is known, and then nothing stands there.
            let modes = cx.background_spawn(async move { backend.session_modes(&asked) }).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.shared.drafts().is_in(&id, modes.now.as_ref());
                this.modes = Some(modes);
                cx.notify();
            });
        });
    }

    /// The mode that the person chose and that the session is not in yet.
    pub(super) fn mode(&self) -> Option<Mode> {
        self.shared.drafts().mode(&self.session.as_ref()?.id, self.modes.as_ref())
    }

    /// The model that the person chose and that the session does not show yet.
    pub(super) fn picked(&self) -> Option<Picked> {
        self.shared.drafts().chosen(&self.session.as_ref()?.id, self.models.as_ref())
    }
}

pub(super) fn mode_rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(id), Some(modes)) = (composer.id(), composer.modes.clone()) else { return Vec::new() };
    let now = composer.mode().or(modes.now.clone());
    let this = this.clone();
    let pick = move |mode: Option<Mode>, cx: &mut App| {
        this.update(cx, |this, cx| {
            if let Some(mode) = mode {
                this.shared.drafts().choose_mode(&id, mode, modes.now.as_ref());
            }
            this.shared.save_drafts(cx);
            cx.notify();
        });
    };
    model_menu::modes(&modes.all, now.as_ref().map(|mode| mode.id.as_str()), None, Rc::new(pick))
}

pub(super) fn rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(session), Some(Ok(models))) = (composer.session.clone(), composer.models.clone()) else { return Vec::new() };
    let now = composer.picked().unwrap_or_else(|| works_with(&session, &models));
    let this = this.clone();
    let pick = move |picked: Picked, cx: &mut App| {
        this.update(cx, |this, cx| {
            this.shared.drafts().choose(&session, picked);
            this.shared.save_drafts(cx);
            cx.notify();
        });
    };
    model_menu::models(&models, &now, Rc::new(pick))
}
