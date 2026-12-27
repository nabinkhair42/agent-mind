//! How the box looks.

use super::choice::mode_rows;
use super::other::rows;
use super::pieces::{field, known, send_button, tipped, writing};
use super::pieces::{outside, ring, small_button};
use super::{Composer, Did, chooser};
use crate::theme;
use crate::ui::model_menu::{self, Shown};
use crate::ui::parts::{self, Tone};
use crate::ui::picker::{self, Looks};
use crate::ui::popup::Opens;
use crate::ui::{SendNow, StopEditing, folder, icons, session_menu};
use agentmind_desktop::app::Mode;
use agentmind_desktop::graph::{Agent, Paused, Session, State};
use agentmind_desktop::keeper::{self, Able, Turn};
use agentmind_desktop::task::Picked;
use agentmind_desktop::words::{self, AddOn, Notice, Step};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

impl Composer {
    /// The button for the one thing that can be done about what the line says.
    pub(super) fn step_button(&self, step: Step, session: &Session, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = session.folder.clone().filter(|_| session.computer.is_none());
        Some(match step {
            Step::Continue => parts::starts(small_button("go-on", "Continue", cx), IconName::Play, self.runs(0))
                .disabled(self.is_busy() && !self.runs(0))
                .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx)))
                .into_any_element(),
            Step::AddOn(change) => parts::starts(
                small_button("add-on", change.name(), cx),
                if change == AddOn::Remove { IconName::Close } else { IconName::Plus },
                self.adding,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.add(change, cx)))
            .into_any_element(),
            Step::OpenIn => {
                let path = path?;
                Opens::new(
                    "open-in",
                    "Open in",
                    &cx.entity(),
                    move |_, _| session_menu::places(&path),
                    small_button("open-in", "Open in", cx),
                )
                .into_any_element()
            }
            Step::Attach => {
                let line = session.attach.clone()?;
                small_button("attach", "Answer in the terminal", cx)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Did::Attached(line.clone()))))
                    .into_any_element()
            }
            Step::Restore => small_button("restore", "Restore worktree", cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Did::Restore)))
                .into_any_element(),
            Step::OpenCode => {
                let path = path.filter(|_| folder::has_code())?;
                small_button("open-code", "Open VS Code", cx)
                    .on_click(move |_, window, cx| folder::open_in_code(path.clone(), window, cx))
                    .into_any_element()
            }
        })
    }
}

/// Where the drafts keep why the add-on could not be added. It is old once something else is missing, or nothing.
pub(super) fn add_on(session: &Session) -> String {
    format!("{} {}", session.id, session.blocked.as_deref().unwrap_or_default())
}

/// The box as it is while it is drawn once.
struct Now {
    session: Arc<Session>,
    /// The agent that goes on with the text in place of the one of the session.
    other: Option<(Agent, Picked)>,
    /// The session of that agent is about to start.
    starting: bool,
    mode: Option<Mode>,
    /// A waiting follow-up is in the box.
    editing: bool,
    open: bool,
    /// There is no text.
    empty: bool,
    /// What became of a picture.
    note: Option<SharedString>,
    /// Good to know before sending, or why the session takes nothing.
    sentence: Option<String>,
    takes: bool,
}

/// How long the page of a session takes to hear what the turn that runs is called.
pub(super) const NAMES: Duration = Duration::from_secs(3);

fn chip() -> Div {
    h_flex().min_w_0().gap(px(6.))
}

/// The computer that receives the text, when it is not this one.
fn computer(session: &Session) -> Option<Div> {
    let name = SharedString::from(words::computer(session)?.to_string());
    let long = name.chars().count() > 20;
    let words = div()
        .id("computer")
        .min_w_0()
        .truncate()
        .child(name.clone())
        .when(long, |d| outside(d, name))
        .max_w(theme::COMPUTER);
    // Where there is no room for all, this name gives way first, then that of the model, and the line after them last.
    Some(chip().flex_shrink(1000.).child(icons::computer(false).with_size(theme::SMALL_ICON).flex_none()).child(words))
}

impl Composer {
    /// From the click on, and then for as long as the engine says so.
    fn is_stopping(&self) -> bool {
        let session = self.session.as_ref().is_some_and(|session| session.state == State::Stopping);
        session || self.turn.is_some() && self.stopping == self.turn
    }

    /// A few words below the text, all of it for the pointer, and what can be done about it.
    fn line(&self, now: &Now, notice: Option<Notice>, cx: &mut Context<Self>) -> Option<Div> {
        let credit = matches!(now.session.paused, Some(Paused::Credit { .. })) && now.session.earlier_one().is_none();
        let accounts = if credit { self.shared.other_accounts(&now.session) } else { Vec::new() };
        // There is room for one. The menu of the title has all of them.
        let accounts: Vec<_> = accounts
            .into_iter()
            .take(1)
            .map(|login| {
                let name = SharedString::from(words::go_on_as(&login));
                small_button(name.clone(), name, cx)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Did::OtherAccount(login.id.clone()))))
            })
            .collect();
        let notice = match words::out_of_credit(&now.session, &self.today) {
            Some(out) if !accounts.is_empty() => {
                // The buttons need the room. The pointer shows until when.
                let step = notice.and_then(|notice| notice.step);
                Some(Notice { short: "Out of credit".into(), whole: out, step })
            }
            _ => notice,
        };
        let Notice { short, whole, step } = match notice {
            _ if let Some(note) = &now.note => Notice { short: note.to_string(), whole: note.to_string(), step: None },
            _ if self.is_stopping() => Notice { short: "Stopping".into(), whole: "Stopping".into(), step: None },
            _ if now.editing => Notice {
                short: "Editing a waiting follow-up".into(),
                whole:
                    "It is not sent while you edit it. Enter saves the change. Escape leaves the follow-up as it was."
                        .into(),
                step: None,
            },
            Some(notice) => notice,
            // Where the reason would stand is a text that was typed before.
            None => now.sentence.clone().filter(|_| !now.takes && !now.empty).map(|why| Notice {
                short: words::brief(&why),
                whole: why,
                step: None,
            })?,
        };
        let step = step.and_then(|step| self.step_button(step, &now.session, cx));
        let words = match self.narrow && now.note.is_none() {
            // Cut words would say less than none.
            true => {
                let dot = div().flex_none().child(parts::sign(Tone::Calm, cx));
                outside(dot.id("known").role(Role::Status).aria_label(whole.clone()), whole.into()).into_any_element()
            }
            false => known(short, whole).into_any_element(),
        };
        Some(h_flex().min_w_0().gap(theme::CLOSE).child(words).children(step).children(accounts))
    }

    /// Who receives the text: a menu, or only words where nothing can be chosen.
    fn doer(&self, now: &Now, cx: &Context<Self>) -> Option<AnyElement> {
        let some =
            matches!(&self.models, Some(Ok(models)) if now.open && !models.is_empty()) || !self.others().is_empty();
        if some && !now.editing && !now.starting {
            return Some(self.model(now, cx));
        }
        let session = &now.session;
        let shown = self.picked().map_or_else(
            || session.clone(),
            |picked| {
                Arc::new(Session {
                    model: picked.model.map(|model| model.name),
                    effort: picked.effort,
                    ..(**session).clone()
                })
            },
        );
        // Nobody knows the agent of some sessions of a teammate.
        let doer = Some(words::doer(&shown)).filter(|doer| !doer.is_empty())?;
        let why = self.models.as_ref().filter(|_| now.open && !now.editing).and_then(|models| models.as_ref().err());
        // The name is said again only where the box cuts it.
        let cut = doer.chars().count() > 30;
        let whole = [cut.then(|| doer.clone()), why.map(|why| words::plainly(why))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(". ");
        let more = !whole.is_empty();
        let doer = div().id("doer").min_w_0().truncate().child(doer).when(more, |d| outside(d, whole.into()));
        Some(
            chip()
                .flex_shrink(30.)
                .child(icons::agent(session.agent).with_size(theme::MARK).flex_none())
                .child(doer)
                .into_any_element(),
        )
    }

    /// The menu of the models and of the other agents.
    fn model(&self, now: &Now, cx: &Context<Self>) -> AnyElement {
        let session = &now.session;
        let agent = now.other.as_ref().map(|(agent, _)| *agent);
        let own = || self.picked().unwrap_or_else(|| Picked { effort: session.effort.clone(), ..Picked::default() });
        let shown = now.other.as_ref().map_or_else(own, |(_, picked)| picked.clone());
        let name = shown.model.map(|model| model.name).or_else(|| session.model.clone().filter(|_| agent.is_none()));
        // Without a model the agent decides.
        let name =
            name.as_deref().map(words::model).or(words::agent(agent.or(session.agent))).unwrap_or("Model").to_string();
        let effort = shown.effort.as_deref().map(words::effort);
        let label =
            format!("Model: {name}{}", effort.as_ref().map(|effort| format!(", effort: {effort}")).unwrap_or_default());
        let words = model_menu::label(name, effort, cx);
        let looks = Looks { small: true, open: self.opener.read(cx).is_open(), ..Looks::default() };
        let button =
            picker::button("Model", icons::agent(agent.or(session.agent)), words, looks, cx).accessibility_label(label);
        div()
            .min_w_0()
            .flex_shrink(30.)
            .ml(-theme::CLOSE)
            .child(
                Opens::new("model", "Model", &cx.entity(), rows, button)
                    .opener(&self.opener)
                    .anchor(Anchor::BottomLeft)
                    .aside(),
            )
            .into_any_element()
    }

    /// What the agent may do: a menu, or only words where nothing can be chosen.
    fn rights(&self, now: &Now, cx: &Context<Self>) -> Option<AnyElement> {
        if now.other.is_some() {
            return None;
        }
        let can = now.open && !now.editing && self.modes.as_ref().is_some_and(|modes| !modes.all.is_empty());
        let (id, name) = match &now.mode {
            Some(mode) => (Some(mode.id.as_str()), mode.name.clone()),
            None if can => (None, "Mode".to_string()),
            None => return None,
        };
        if can {
            return Some(
                model_menu::mode_button(
                    &self.mode_opener,
                    &cx.entity(),
                    mode_rows,
                    Shown { id, name, narrow: self.narrow, disabled: false },
                    cx,
                )
                .into_any_element(),
            );
        }
        let whole = SharedString::from(format!("Mode: {name}"));
        let words = div().min_w_0().truncate().child(name);
        let quiet = chip()
            .id("mode")
            .flex_none()
            .max_w(theme::BRANCH)
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .role(Role::Status)
            .aria_label(whole.clone());
        let quiet = quiet.child(icons::mode(id).with_size(theme::SMALL_ICON).flex_none());
        Some(if self.narrow { outside(quiet, whole).into_any_element() } else { quiet.child(words).into_any_element() })
    }

    /// Where the person writes, or why nobody can.
    fn text(&self, now: &Now, cx: &App) -> AnyElement {
        // Whoever comes here with a screen reader hears at once what the line below says.
        let label = match &now.sentence {
            _ if now.editing => "Edit the waiting follow-up".to_string(),
            Some(sentence) => format!("Follow-up. {sentence}"),
            None => "Follow-up".to_string(),
        };
        if now.open || !now.empty {
            return writing(&self.input, &self.chooser, now.open)
                .aria_label(label)
                .readonly(!now.open)
                .into_any_element();
        }
        // Nobody can write here now, so the reason stands where one would write.
        let why = div().id("closed").min_h(theme::CLOSED).px(theme::ROW_SIDE).py(theme::TIGHT);
        let why = why
            .text_size(theme::READING)
            .line_height(relative(theme::READING_LINES))
            .text_color(cx.theme().muted_foreground);
        why.children(now.sentence.clone().map(|why| known(words::brief(&why), why))).into_any_element()
    }

    /// The button at the end, which sends the text, saves it or stops the agent. Where nobody can stop it from here, the words
    /// say where.
    fn sends(&self, now: &Now, cx: &Context<Self>) -> AnyElement {
        let Now { session, other, editing, open, empty, .. } = now;
        let (editing, open, empty) = (*editing, *open, *empty);
        let turn = match self.nameless {
            None => Turn::Named,
            Some(since) if since.elapsed() < NAMES => Turn::Open,
            Some(_) => Turn::Nameless,
        };
        let stop = keeper::can(session, turn).stop;
        let free = empty && !editing && other.is_none();
        // Until the page knows the turn, there is no button for it.
        let stops = free && (stop.yes() && self.turn.is_some() || self.is_stopping());
        if free && !stops && stop == Able::There {
            let there = SharedString::from(words::stop_there(session));
            let words = div().max_w(theme::COMPUTER).text_size(theme::SMALL).text_color(cx.theme().muted_foreground);
            return words.child(known(there.clone(), there)).into_any_element();
        }
        let sends: SharedString = match other {
            _ if stops => "Stop the agent".into(),
            _ if editing => "Save the follow-up".into(),
            Some((agent, _)) => format!("Go on with {}", words::agent(Some(*agent)).unwrap_or_default()).into(),
            None => "Send the follow-up".into(),
        };
        let can = if stops {
            self.turn.is_some() && !self.is_stopping()
        } else {
            open && !empty && !self.chooser.read(cx).adding()
        };
        let send =
            send_button(sends.clone(), can, cx)
                .when(editing, |b| b.icon(IconName::Check))
                .when(stops, |b| b.icon(Icon::empty().path("stop.svg")))
                .on_click(cx.listener(
                    move |this, _, window, cx| if stops { this.stop(cx) } else { this.send(false, window, cx) },
                ));
        tipped(sends, send).into_any_element()
    }

    /// Finds out whether the box has room for all its words.
    fn measure(this: &Entity<Self>, bounds: Bounds<Pixels>, cx: &mut App) {
        let narrow = bounds.size.width < theme::NARROW_BOX;
        // Later, because a page is drawn at this moment.
        if this.read(cx).narrow != narrow {
            let this = this.clone();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| {
                    this.narrow = narrow;
                    cx.notify();
                })
            });
        }
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(session) = self.session.clone() else { return div().into_any_element() };
        let mode = self.mode().or_else(|| self.modes.as_ref()?.now.clone());
        // The mode says what the session may do, also when the person has just chosen another.
        let session = if mode.is_some() && session.rights.is_some() {
            Arc::new(Session { rights: None, ..(*session).clone() })
        } else {
            session
        };
        let (editing, open) = (self.edited().is_some(), self.open());
        let starting = self.starting.as_ref().filter(|(id, _)| *id == session.id).map(|(_, agent)| *agent);
        let other = self.other().filter(|_| !editing);
        let (sentence, takes) = match starting {
            Some(agent) => (Some(format!("Starting {}", words::agent(Some(agent)).unwrap_or_default())), false),
            // What the present agent waits for or cannot do does not matter to the next one.
            None if other.is_some() => (None, true),
            None => match words::sending(&session) {
                Ok(hint) => (hint, true),
                Err(why) => (Some(why), false),
            },
        };
        let held = words::held(&session, &self.queue, &self.today);
        // Nothing is said twice.
        let notice = words::notice(&session)
            .filter(|_| other.is_none() && starting.is_none())
            .filter(|notice| notice.step.is_some() || held.is_none());
        // The answers stand above the box.
        let notice = notice.filter(|_| !self.permission.as_ref().is_some_and(|asked| asked.answerable()));
        let trouble = {
            let drafts = self.shared.drafts();
            let known = drafts.problem(&session.id).or_else(|| drafts.problem(&add_on(&session))).cloned();
            words::still(&session).filter(|_| !self.is_stopping()).or(known)
        };
        let question = self.question(&session, window, cx);
        let (tray, add) =
            (self.tray(question, held, trouble, window, cx), chooser::add_button(&self.chooser, open, cx));
        let focused = self.input.focus_handle(cx).is_focused(window);
        if focused != self.focused {
            (self.focused, self.ringed) = (focused, focused && window.last_input_was_keyboard());
        }
        let (empty, note) = (self.chooser.read(cx).whole(cx).trim().is_empty(), self.chooser.read(cx).note());
        let now =
            Now { session, other, starting: starting.is_some(), mode, editing, open, empty, note, sentence, takes };
        let line = self.line(&now, notice, cx);
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            // The icon of the model's button stands where that of the words does, and its left edge is not cut off.
            .ml(-theme::CLOSE)
            .pl(theme::CLOSE)
            .gap(theme::APART)
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .children(self.doer(&now, cx))
            .children(computer(&now.session))
            .children(line);
        let usage = self.usage.as_ref().map(|usage| {
            ring(
                usage,
                &now.session,
                self.inside.as_ref(),
                self.left.as_ref(),
                cx.listener(|_, _, _, cx| cx.emit(Did::Asked)),
                cx,
            )
        });
        let cancel = editing.then(|| {
            small_button("stop-editing", "Cancel", cx)
                .on_click(cx.listener(|this, _, window, cx| this.stop_editing(window, cx)))
        });
        let below = h_flex()
            .w_full()
            .pt(theme::ROW_SIDE)
            .gap(theme::CLOSE)
            .child(add)
            .child(receiver)
            .children(usage)
            .children(cancel)
            .children(self.rights(&now, cx))
            .child(self.sends(&now, cx));
        let this = cx.entity();
        let field = chooser::boxed(&self.chooser, open, field(self.ringed, cx), cx)
            .children(chooser::pictures_row(&self.chooser, open, window, cx))
            .child(self.text(&now, cx))
            .child(below)
            .on_prepaint(move |bounds, _, cx| Self::measure(&this, bounds, cx));
        let both = v_flex()
            .key_context("Prompt")
            .when(keeper::can(&now.session, Turn::Open).now.yes() && !editing, |d| {
                d.on_action(cx.listener(|this, _: &SendNow, window, cx| this.send_at_once(window, cx)))
            })
            .w_full()
            .max_w(theme::MEASURE)
            .on_prepaint(|bounds, window, cx| parts::keep_clear(Some(bounds), window, cx))
            .children(tray)
            .child(chooser::with_list(&self.chooser, field));
        div()
            .when(editing, |d| {
                d.key_context("Editing")
                    .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.stop_editing(window, cx)))
            })
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .mt(-theme::OVERLAP)
            .px(theme::BESIDE)
            .pb(theme::APART)
            .child(both)
            .into_any_element()
    }
}
