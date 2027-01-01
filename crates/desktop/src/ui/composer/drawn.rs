use super::choice::{mode_rows, model_rows};
use super::other::modes;
use super::pieces::{field, outside, quiet_line, refused, ring, send_button, small_button, tipped, writing};
use super::send::COMES;
use super::{Composer, Did, chooser};
use crate::theme;
use crate::ui::model_menu::{self, Shown};
use crate::ui::parts;
use crate::ui::picker::{self, Looks};
use crate::ui::popup::Opens;
use crate::ui::{SendNow, StopEditing, folder, icons, session_menu};
use agentmind_desktop::app::{Blocked, Mode, Other};
use agentmind_desktop::drafts::Another;
use agentmind_desktop::graph::{Paused, Session, State};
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
    pub(super) fn step_button(&self, step: Step, session: &Session, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = session.folder.clone().filter(|_| session.computer.is_none());
        Some(match step {
            Step::Continue => parts::starts(small_button("go-on", "Continue", cx), IconName::Play, self.runs(0))
                .disabled(self.is_busy() && !self.runs(0))
                .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx)))
                .into_any_element(),
            Step::Come => self.come_button("come", None, cx),
            Step::Stay => {
                let waits = self.queue.iter().any(|f| f.failed.is_none());
                let name = match session.comes() {
                    true if waits && words::goes_there(session) => "Send it there",
                    true => "Cancel",
                    false => "OK",
                };
                parts::starts(small_button("stay", name, cx), IconName::Close, self.runs(COMES))
                    .disabled(self.is_busy() && !self.runs(COMES))
                    .on_click(cx.listener(|this, _, window, cx| this.stay(window, cx)))
                    .into_any_element()
            }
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
            // Its place in the box has the button that sends.
            Step::Stop => small_button("stop", if self.is_stopping() { "Stopping" } else { "Stop" }, cx)
                .disabled(self.is_stopping() || self.turn.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .into_any_element(),
            Step::Restore => small_button("restore", "Restore worktree", cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Did::Restore)))
                .into_any_element(),
            Step::OwnModel | Step::OwnMode => {
                let name = if step == Step::OwnModel { "Keep its model" } else { "Keep its mode" };
                small_button("keep-own", name, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.keep_own(step, cx)))
                    .into_any_element()
            }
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

struct Now {
    session: Arc<Session>,
    other: Option<Another>,
    /// The other one cannot begin yet, or not with what was chosen.
    waits: bool,
    /// The one that is about to go on with the session. What is written now is for that one.
    starting: Option<Another>,
    mode: Option<Mode>,
    editing: bool,
    open: bool,
    empty: bool,
    /// Good to know before sending, or why the session takes nothing.
    sentence: Option<String>,
    takes: bool,
}

struct Trouble {
    why: String,
    kind: Kind,
}

enum Kind {
    /// After a moment, by itself.
    Goes,
    /// The button of the line in whose place it stands can still help.
    Helps,
    Stays,
}

/// How long the page of a session takes to hear what the turn that runs is called.
pub(super) const NAMES: Duration = Duration::from_secs(3);

fn chip() -> Div {
    h_flex().min_w_0().gap(px(6.))
}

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
    // Where there is no room for all, this name gives way before that of the model.
    Some(chip().flex_shrink(1000.).child(icons::computer(false).with_size(theme::SMALL_ICON).flex_none()).child(words))
}

impl Composer {
    fn is_gone(session: &Session) -> bool {
        session.removed.is_some() || session.blocked.as_deref().and_then(Blocked::named) == Some(Blocked::FolderGone)
    }

    /// From the click on, and then for as long as the engine says so.
    fn is_stopping(&self) -> bool {
        let session = self.session.as_ref().is_some_and(|session| session.state == State::Stopping);
        session || self.turn.is_some() && self.stopping == self.turn
    }

    /// The one line on the tray: what went wrong last, or else what the person should know. The button of the second stays
    /// where it helps against the first, and else the first can be put away.
    fn told(
        &self,
        now: &Now,
        notice: Option<Notice>,
        trouble: Option<Trouble>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let credit = matches!(now.session.paused, Some(Paused::Credit { .. }))
            && now.starting.is_none()
            && now.other.is_none()
            && now.session.earlier_one().is_none();
        // There is room for one. The menu of the title has all of them.
        let best = credit.then(|| self.shared.other_accounts(&now.session)).and_then(|all| all.into_iter().next());
        let full = best.as_ref().and_then(|other| Some((other.login.clone(), other.full.clone()?)));
        let account = best.filter(|other| other.full.is_none()).map(|Other { login, .. }| {
            let name = SharedString::from(words::go_on_as(&login));
            small_button(name.clone(), name, cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Did::OtherAccount(login.id.clone()))))
                .into_any_element()
        });
        let say = |words: String| Notice { short: words.clone(), whole: words, step: None };
        let notice = notice
            .or_else(|| account.as_ref().and_then(|_| words::out_of_credit(&now.session, &self.today)).map(say))
            .or_else(|| {
                let (login, until) = full.as_ref()?;
                let sooner = words::free_sooner(&now.session, login, until, &self.today)?;
                let credit = words::out_of_credit(&now.session, &self.today);
                Some(say(credit.into_iter().chain([sooner]).collect::<Vec<_>>().join(". ")))
            })
            .or_else(|| {
                let why = now.sentence.clone().filter(|_| !now.takes && !now.editing)?;
                let step = if self.can_come() { Step::Come } else { Step::OpenIn };
                let step = (!Self::is_gone(&now.session)).then_some(step);
                Some(Notice { short: words::brief(&why), whole: why, step })
            });
        let Some(Trouble { why, kind }) = trouble else {
            let notice = notice?;
            let step = notice.step.and_then(|step| self.step_button(step, &now.session, cx));
            return Some(quiet_line(notice, step.into_iter().chain(account).collect(), cx).into_any_element());
        };
        let button = match kind {
            Kind::Helps => {
                notice.and_then(|notice| notice.step).and_then(|step| self.step_button(step, &now.session, cx))
            }
            Kind::Stays => notice.map(|_| {
                let id = now.session.id.clone();
                parts::small(parts::icon("put-away", IconName::Close, "Close"))
                    .w(theme::SMALL_BUTTON)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shared.drafts().forgive(&id);
                        cx.notify();
                    }))
                    .into_any_element()
            }),
            Kind::Goes => None,
        };
        let folder = now.session.folder.clone().filter(|_| now.session.computer.is_none());
        Some(refused(why, folder, button, cx).into_any_element())
    }

    fn doer(&self, now: &Now, cx: &Context<Self>) -> Option<AnyElement> {
        let some = matches!(&self.models, Some(Ok(models)) if now.open && !models.is_empty())
            || !self.others().is_empty()
            || !self.shared.other_accounts(&now.session).is_empty();
        let some = some || self.can_come() && matches!(self.models, Some(Err(_)));
        if some && !now.editing && now.starting.is_none() {
            return Some(self.model(now, cx));
        }
        let session = &now.session;
        let agent = now.starting.as_ref().map_or(session.agent, |another| Some(another.agent));
        let shown = now.starting.as_ref().map(|another| another.picked.clone()).or_else(|| self.picked()).map_or_else(
            || session.clone(),
            |picked| {
                Arc::new(Session {
                    agent,
                    model: picked.model.map(|model| model.name),
                    effort: picked.effort,
                    ..(**session).clone()
                })
            },
        );
        // Nobody knows the agent of some sessions of a teammate.
        let doer = Some(words::doer(&shown)).filter(|doer| !doer.is_empty())?;
        let own = now.open && !now.editing && now.starting.is_none();
        let why = self.models.as_ref().filter(|_| own).and_then(|models| models.as_ref().err());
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
                .child(icons::agent(agent).with_size(theme::SMALL_ICON).flex_none())
                .child(doer)
                .into_any_element(),
        )
    }

    /// The person chose for the next message, and writes that now. A box that takes nothing does not get the keyboard.
    fn back(&self, now: &Now, cx: &App) -> Option<FocusHandle> {
        now.open.then(|| self.input.focus_handle(cx))
    }

    fn model(&self, now: &Now, cx: &Context<Self>) -> AnyElement {
        let session = &now.session;
        // Another account of the same agent begins with what the session has.
        let agent = now.other.as_ref().filter(|other| !self.is_own(other)).map(|other| other.agent);
        let own = || self.picked().unwrap_or_else(|| Picked { effort: session.effort.clone(), ..Picked::default() });
        let chosen = now.other.as_ref().map(|other| other.picked.clone());
        let shown = chosen.filter(|picked| agent.is_some() || picked.model.is_some()).unwrap_or_else(own);
        let name = shown.model.map(|model| model.name).or_else(|| session.model.clone().filter(|_| agent.is_none()));
        let name =
            name.as_deref().map(words::model).or(words::agent(agent.or(session.agent))).unwrap_or("Model").to_string();
        let effort = shown.effort.as_deref().map(words::effort);
        let label =
            format!("Model: {name}{}", effort.as_ref().map(|effort| format!(", effort: {effort}")).unwrap_or_default());
        let words = model_menu::label(name, effort, cx);
        let looks = Looks { small: true, open: self.opener.read(cx).is_open(), ..Looks::default() };
        let button =
            picker::button("Model", icons::agent(agent.or(session.agent)), words, looks, cx).accessibility_label(label);
        let view = cx.entity();
        div()
            .min_w_0()
            .flex_shrink(30.)
            .ml(-theme::CLOSE)
            .child(
                Opens::new("model", "Model", &cx.entity(), model_rows, button)
                    .opener(&self.opener)
                    .back(self.back(now, cx))
                    .anchor(Anchor::BottomLeft)
                    .aside()
                    .on_open_change(move |open, _, cx| {
                        if open {
                            view.update(cx, |this, cx| this.ask_whose(cx));
                        }
                    }),
            )
            .into_any_element()
    }

    fn rights(&self, now: &Now, cx: &Context<Self>) -> Option<AnyElement> {
        if now.starting.is_some() || !now.open {
            return None;
        }
        if let Some(other) = &now.other {
            if self.shared.backend.next_modes(&now.session.id, other.agent).is_empty() {
                return None;
            }
            let mode = self.mode_of(other);
            let id = mode.as_ref().map(|mode| mode.id.as_str());
            let none = if self.is_own(other) { "Mode" } else { "Default mode" };
            let name = mode.as_ref().map_or(none, |mode| &mode.name).to_string();
            let shown = Shown { id, name, narrow: self.narrow, disabled: false, back: self.back(now, cx) };
            let button = model_menu::mode_button(&self.mode_opener, &cx.entity(), modes, shown, cx);
            return Some(button.into_any_element());
        }
        let can = !now.editing && self.modes.as_ref().is_some_and(|modes| !modes.all.is_empty());
        // One that goes on keeps what it was allowed.
        let may = now.session.rights.filter(|_| now.session.is_closed()).and_then(words::may);
        let (id, name) = match (&now.mode, may) {
            (Some(mode), _) => (Some(mode.id.as_str()), mode.name.clone()),
            (None, Some((id, name))) => (Some(id), name.to_string()),
            (None, None) if can => (None, "Mode".to_string()),
            (None, None) => return None,
        };
        if can {
            return Some(
                model_menu::mode_button(
                    &self.mode_opener,
                    &cx.entity(),
                    mode_rows,
                    Shown { id, name, narrow: self.narrow, disabled: false, back: self.back(now, cx) },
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

    fn text(&self, now: &Now) -> impl IntoElement + use<> {
        // Whoever comes here with a screen reader hears at once what the tray and the send button say.
        let label = match &now.sentence {
            _ if now.editing => "Edit the waiting follow-up".to_string(),
            Some(sentence) => format!("Follow-up. {sentence}"),
            None => "Follow-up".to_string(),
        };
        let writing = writing(&self.input, &self.chooser, now.open).aria_label(label).readonly(!now.open);
        // A box that takes nothing does not ask for anything.
        div().w_full().when(!now.open && now.empty, |d| d.opacity(0.)).child(writing)
    }

    /// None where nothing can be sent or stopped. `said` is that the tray says already why, or what happens then.
    fn sends(&self, now: &Now, said: bool, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Now { session, other, editing, open, empty, sentence, waits, .. } = now;
        let (editing, open, empty) = (*editing, *open, *empty);
        let turn = match self.nameless {
            None => Turn::Named,
            Some(since) if since.elapsed() < NAMES => Turn::Open,
            Some(_) => Turn::Nameless,
        };
        let stop = keeper::can(session, turn).stop;
        let there = stop == Able::There;
        // The page can see the end of a turn before the list of sessions says it.
        let runs = !self.ended && (stop.yes() || there);
        let stops = empty && !editing && (runs || self.is_stopping());
        if !open && !stops {
            return None;
        }
        let label: SharedString = match other {
            _ if stops && self.is_stopping() => "Stopping".into(),
            _ if stops && there => words::stop_there(session).into(),
            _ if stops => "Stop the agent".into(),
            _ if editing => "Save the follow-up".into(),
            Some(other) => {
                let login = self.login(other).filter(|login| !self.is_own(other) && login.id.is_some());
                format!("Go on with {}", words::with_account(&self.name_of(other), login.as_ref())).into()
            }
            None => "Send the follow-up".into(),
        };
        let tip = sentence.clone().filter(|_| !stops && !editing && !said).map_or(label.clone(), SharedString::from);
        let can = if stops {
            // The page hears a moment later what the turn is called.
            stop.yes() && self.turn.is_some() && !self.is_stopping()
        } else {
            !empty && !waits && !self.chooser.read(cx).adding()
        };
        let send =
            send_button(label, can, cx)
                .when(editing, |b| b.icon(IconName::Check))
                .when(stops, |b| b.icon(Icon::empty().path("stop.svg")))
                .on_click(cx.listener(
                    move |this, _, window, cx| if stops { this.stop(cx) } else { this.send(false, window, cx) },
                ));
        Some(tipped(tip, send))
    }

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
        let mode = self.mode_next();
        // The mode says what the session may do, also when the person has just chosen another.
        let session = if mode.is_some() && session.rights.is_some() {
            Arc::new(Session { rights: None, ..(*session).clone() })
        } else {
            session
        };
        let (editing, open) = (self.edited().is_some(), self.open());
        let starting = self.shared.drafts().starting(&session.id).cloned();
        let other = self.other().filter(|_| !editing && starting.is_none());
        let unusable = self.unusable().filter(|_| !editing && starting.is_none());
        let (sentence, takes) = match () {
            // What the present agent waits for or cannot do does not matter to the next one.
            _ if other.is_some() || starting.is_some() => (None, true),
            _ => match words::sending(&session) {
                Ok(hint) => {
                    let joins = self.shared.layout.get().enter_joins.then(|| words::joins_now(&session)).flatten();
                    (unusable.as_ref().map(|notice| notice.whole.clone()).or(joins).or(hint), true)
                }
                Err(why) => (Some(why), false),
            },
        };
        let held = words::held(&session, &self.queue, &self.today);
        let waits = other.is_some() && (unusable.is_some() || words::at_work(&session).is_some());
        let notice = match &other {
            Some(other) => {
                let account = self.login(other).filter(|_| self.is_own(other)).map(|login| login.name);
                let waiting = self.queue.iter().filter(|f| f.failed.is_none()).count();
                words::before_next(
                    &session,
                    &self.name_of(other),
                    account.as_deref().map(|name| (name, self.whole)),
                    self.lacks,
                    waiting,
                )
            }
            None => words::notice(&session).filter(|_| starting.is_none()),
        };
        let notice = notice.filter(|_| !self.permission.as_ref().is_some_and(|asked| asked.answerable()));
        let notice = unusable.or(notice);
        let sentence = notice.as_ref().filter(|_| waits).map(|notice| notice.whole.clone()).or(sentence);
        let trouble = {
            let drafts = self.shared.drafts();
            let of = |kind: Kind| move |why: String| Trouble { why, kind };
            // Why a picture or a file was not added.
            let note = self.chooser.read(cx).note().map(|note| note.to_string()).map(of(Kind::Goes));
            note.or_else(|| words::still(&session).filter(|_| !self.is_stopping()).map(of(Kind::Helps)))
                .or_else(|| drafts.problem(&session.id).cloned().map(of(Kind::Stays)))
                .or_else(|| drafts.problem(&add_on(&session)).cloned().map(of(Kind::Helps)))
        };
        let question = self.question(&session, window, cx);
        let focused = self.input.focus_handle(cx).is_focused(window);
        if focused != self.focused {
            (self.focused, self.ringed) = (focused, focused && window.last_input_was_keyboard());
        }
        let empty = self.chooser.read(cx).whole(cx).trim().is_empty();
        let now = Now { session, other, waits, starting, mode, editing, open, empty, sentence, takes };
        let calm = trouble.is_none();
        let told = self.told(&now, notice, trouble, cx);
        let said = calm && told.is_some();
        // That line says already that the credit is used up.
        let credit = said && now.other.is_none() && matches!(now.session.paused, Some(Paused::Credit { .. }));
        let held = held.map(|held| if credit { Notice { short: String::new(), ..held } } else { held });
        let question = question.or_else(|| self.blocked_card(&now.session, cx));
        let tray = self.tray(question, held, told, window, cx);
        // Also where it adds nothing: whether the next agent takes text is known only later, and then the others would move.
        let add = chooser::add_button(&self.chooser, open, cx);
        let receiver = h_flex()
            .flex_1()
            .min_w_0()
            // Above and below, the ring of the one with the keyboard needs the room.
            .overflow_x_hidden()
            // The icon of the model's button stands where that of the words does, and its left edge is not cut off.
            .ml(-theme::CLOSE)
            .pl(theme::CLOSE)
            .gap(theme::APART)
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .children(self.doer(&now, cx))
            .children(computer(&now.session));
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
            let cancel = small_button("stop-editing", "Cancel", cx)
                .on_click(cx.listener(|this, _, window, cx| this.stop_editing(window, cx)));
            parts::keyed(cancel, "Leave the follow-up as it was", &StopEditing, cx)
        });
        let below = h_flex()
            .w_full()
            .pt(theme::ROW_SIDE)
            // The same height without its buttons.
            .min_h(theme::SEND + theme::ROW_SIDE)
            .gap(theme::CLOSE)
            .child(add)
            .child(receiver)
            .children(usage)
            .children(cancel)
            .children(self.rights(&now, cx))
            .children(self.sends(&now, said, cx));
        let this = cx.entity();
        let field = chooser::boxed(&self.chooser, open, field(self.ringed, cx), cx)
            .children(chooser::pictures_row(&self.chooser, open, window, cx))
            .child(self.text(&now))
            .child(below)
            .on_prepaint(move |bounds, _, cx| Self::measure(&this, bounds, cx));
        let id = &now.session.id;
        let before = (open && !editing).then(|| (chooser::Before::In(id.clone()), id.clone()));
        let field = chooser::with_before(&self.chooser, before, field);
        let both = v_flex()
            .id("prompt")
            .test_support()
            .key_context("Prompt")
            .on_action(cx.listener(|this, _: &SendNow, window, cx| this.pressed_send_now(window, cx)))
            .w_full()
            .max_w(theme::MEASURE)
            .on_prepaint(|bounds, window, cx| parts::keep_clear(Some(bounds), window, cx))
            .children(tray)
            .child(chooser::with_list(&self.chooser, field));
        placed(both)
            .when(editing, |d| {
                d.key_context("Editing")
                    .on_action(cx.listener(|this, _: &StopEditing, window, cx| this.stop_editing(window, cx)))
            })
            .into_any_element()
    }
}

impl Composer {
    /// The box of a session that is not there yet, as it will stand there: empty, and it takes nothing.
    pub fn stand_in(&self, cx: &App) -> AnyElement {
        let stop = send_button("Stop the agent", false, cx).icon(Icon::empty().path("stop.svg"));
        let below = h_flex().w_full().pt(theme::ROW_SIDE).min_h(theme::SEND + theme::ROW_SIDE).justify_end();
        let text = div().w_full().opacity(0.).child(writing(&self.input, &self.chooser, false).readonly(true));
        let field = chooser::boxed(&self.chooser, false, field(false, cx), cx).child(text).child(below.child(stop));
        placed(v_flex().id("prompt").test_support().w_full().max_w(theme::MEASURE).child(field)).into_any_element()
    }
}

/// Over the end of the conversation.
fn placed(inner: impl IntoElement) -> Div {
    div()
        .flex_none()
        .w_full()
        .flex()
        .justify_center()
        .mt(-theme::OVERLAP)
        .px(theme::BESIDE)
        .pb(theme::APART)
        .child(inner)
}
