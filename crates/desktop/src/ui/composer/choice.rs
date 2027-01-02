use super::Composer;
use super::other::{modes, rows, rows_while};
use crate::ui::model_menu;
use crate::ui::popup::{Item, Row};
use agentmind_desktop::app::{Followup, Mode, from_computer, known};
use agentmind_desktop::drafts::Another;
use agentmind_desktop::graph::{Agent, State};
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::queue;
use agentmind_desktop::task::{self, Picked};
use agentmind_desktop::words::{self, Notice, Step};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use std::rc::Rc;

impl Composer {
    /// The session, when another model or mode can be asked for.
    pub(super) fn chooses(&self) -> Option<String> {
        self.id().filter(|_| self.session.as_ref().is_some_and(|session| keeper::can(session, Turn::Open).choose.yes()))
    }

    pub(super) fn ask_models(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chooses() else { return };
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
        let Some(id) = self.chooses() else { return };
        let (backend, asked) = (self.shared.backend.clone(), id.clone());
        self.asking_modes = cx.spawn(async move |this, cx| {
            // Without an answer nothing is known, and then nothing stands there.
            let modes = cx.background_spawn(async move { backend.session_modes(&asked) }).await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(modes) = &modes {
                    this.shared.drafts().is_in(&id, modes);
                }
                this.switching = false;
                this.shared.share_picks();
                this.modes = modes;
                cx.notify();
            });
        });
    }

    /// The mode of the running turn, as far as anybody knows.
    pub(super) fn mode_now(&self) -> Option<String> {
        let turned = self.shared.drafts().turned(&self.session.as_ref()?.id).map(String::from);
        turned.or_else(|| Some(self.modes.as_ref()?.now.as_ref()?.id.clone()))
    }

    /// The mode of the running turn, and the one that the person chose, while these differ.
    pub(super) fn mode_waits(&self) -> Option<(Mode, Mode)> {
        let (session, next, modes) = (self.session.as_ref()?, self.mode()?, self.modes.as_ref()?);
        let own = self.other().is_none() && self.starting().is_none();
        let runs = own && session.works() && session.state != State::Starting;
        let id = self.mode_now().filter(|id| runs && *id != next.id)?;
        let listed = modes.all.iter().chain(&modes.now).find(|mode| mode.id == id).cloned();
        Some((listed.or_else(|| known(session.agent?, &id))?, next))
    }

    /// Why, in one line. Not while the session is still asked to take it.
    pub(super) fn mode_stays(&self) -> Option<Notice> {
        let (now, next) = self.mode_waits().filter(|_| !self.switching)?;
        Some(words::stays_in(&now, &next, self.modes.as_ref()?))
    }

    /// The mode in which the next message goes: the one that was chosen for it, else the one that the session is in by then.
    pub(super) fn mode_next(&self) -> Option<Mode> {
        let session = self.session.as_ref()?;
        let drafts = self.shared.drafts();
        let then = || Some((drafts.mode_then(&session.id)?.to_string(), session.agent?));
        let named = |(id, agent): (String, Agent)| known(agent, &id);
        drafts.mode(&session.id).or_else(|| then().and_then(named)).or_else(|| self.modes.as_ref()?.now.clone())
    }

    /// Whether the running turn takes this follow-up, or why it takes only others.
    #[cfg(test)]
    pub(super) fn goes_now(&self, followup: &Followup) -> Option<Result<(), Notice>> {
        self.goes_with(followup, self.mode_now().as_deref())
    }

    /// `goes_now` with the mode of `mode_now`, which locks the drafts.
    pub(super) fn goes_with(&self, followup: &Followup, mode: Option<&str>) -> Option<Result<(), Notice>> {
        let session = self
            .session
            .as_ref()
            .filter(|s| keeper::can(s, Turn::Open).now.yes() && queue::joins(s.agent, followup))?;
        if task::joins(session, &followup.choice, mode) {
            return Some(Ok(()));
        }
        let changes = task::changes(session, &followup.choice, mode);
        let modes = self.modes.as_ref().map(|modes| &*modes.all).unwrap_or_default();
        Some(Err(words::starts_with(&changes, modes, session)))
    }

    /// The mode that the person chose and that the session is not in yet.
    pub(super) fn mode(&self) -> Option<Mode> {
        self.shared.drafts().mode(&self.session.as_ref()?.id)
    }

    /// The model that the person chose and that the session does not show yet.
    pub(super) fn picked(&self) -> Option<Picked> {
        self.shared.drafts().chosen(&self.session.as_ref()?.id)
    }

    /// Why the next message cannot go with what is chosen for the session itself, see `cannot` for another agent. While nobody
    /// can ask the session, it goes, and its agent says so.
    pub(super) fn unusable(&self) -> Option<Notice> {
        // It waits with the message until the session is here.
        let id = self.chooses().filter(|_| self.session.as_ref().is_some_and(|session| !session.comes()))?;
        let notice = self.shared.drafts().unusable(&id, self.models.as_ref(), self.modes.as_ref())?;
        Some(if self.can_come() { Notice { step: Some(Step::Come), ..notice } } else { notice })
    }

    pub(super) fn keep_own(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if let Some(other) = self.other() {
            return self.take_other(Some(Another { picked: Picked::default(), ..other }), cx);
        }
        match step {
            Step::OwnModel => self.shared.drafts().drop_model(&id),
            _ => self.shared.drafts().drop_mode(&id),
        }
        self.shared.share_picks();
        self.shared.save_drafts(cx);
        cx.notify();
    }
}

/// The models and the other agents, with when a chosen model holds.
pub(super) fn model_rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let mut rows = rows(this, cx);
    let composer = this.read(cx);
    if composer.starting().is_some() {
        return rows;
    }
    let listed = matches!(&composer.models, Some(Ok(models)) if !models.is_empty());
    if let Some(session) = composer.session.as_ref().filter(|_| listed && composer.other().is_none()) {
        let ours = composer.modes.as_ref().is_some_and(|modes| modes.at_once);
        rows.extend(last_line(words::model_holds(session, ours)));
    }
    if matches!(composer.models, Some(Err(_))) && composer.other().is_none() {
        rows.extend(come_row(this, cx));
    }
    rows
}

fn last_line(words: Option<impl Into<SharedString>>) -> impl Iterator<Item = Row> {
    words.into_iter().flat_map(|words| [Row::Rule, Row::Line(words.into())])
}

/// In place of what only the program that has it open can do.
fn come_row(this: &Entity<Composer>, cx: &App) -> Vec<Row> {
    let to = this.clone();
    let take = move |window: &mut Window, cx: &mut App| to.update(cx, |this, cx| this.come(None, window, cx));
    let item = Item::new("Continue here", IconName::LogIn, take);
    if this.read(cx).can_come() { vec![Row::Rule, Row::Item(item)] } else { Vec::new() }
}

pub(super) fn mode_rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    if let Some(other) = composer.starting() {
        return rows_while(&composer.name_of(&other));
    }
    if composer.other().is_some() {
        return modes(this, cx);
    }
    let Some(id) = composer.id() else { return Vec::new() };
    let Some(modes) = composer.modes.clone() else { return vec![Row::Soon("Looking for modes".into())] };
    // What the turn is in. So a choice for the next message can be made for the turn too.
    let now = composer.mode_waits().map(|(now, _)| now).or_else(|| composer.mode_next());
    let agent = composer.session.as_ref().and_then(|session| session.agent);
    let risk = words::without_checks(agent, from_computer(&id).is_none());
    let holds = composer.session.as_ref().and_then(|session| words::mode_holds(session, &modes));
    let come = come_row(this, cx);
    let this = this.clone();
    let pick = move |mode: Option<Mode>, cx: &mut App| {
        this.update(cx, |this, cx| {
            if let Some(mode) = mode {
                this.shared.drafts().choose_mode(&id, mode);
                this.shared.share_picks();
                this.switching = true;
                this.ask_modes(cx);
            }
            this.shared.save_drafts(cx);
            cx.notify();
        });
    };
    let now = now.as_ref().map(|mode| mode.id.as_str());
    let note = if modes.note.is_empty() && !modes.all.is_empty() { words::checks(agent) } else { modes.note };
    let mut rows = model_menu::modes(&modes.all, now, None, &risk, &note, Rc::new(pick));
    // The note stands behind a rule of its own.
    rows.extend(last_line(holds).skip(usize::from(!note.is_empty())));
    rows.extend(come);
    rows
}
