//! The next message goes to another agent on the computer of the session, or to another account of the same one, and the
//! page goes on with that.

use super::send::bring;
use super::{Composer, Did};
use crate::ui::parts::{Toast, Tone};
use crate::ui::popup::{Item, Row};
use crate::ui::{Shared, icons, model_menu, now};
use agentmind_desktop::app::{
    CONTINUE, HERE, Login, Mode, Model, Other, RUNNING, Reply, STILL_WORKS, Stopped, Whose, from_computer, hide,
};
use agentmind_desktop::drafts::{Another, Mentioned, whole};
use agentmind_desktop::graph::{Agent, Session, State};
use agentmind_desktop::mention;
use agentmind_desktop::receiver::{self, Receiver, is_sure, mode_then};
use agentmind_desktop::task::{self, Picked, works_with};
use agentmind_desktop::words::{self, Notice};
use gpui_kit::component::Icon;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A new session has a page only when it was read. The person can go on writing meanwhile, and nothing moves until then.
/// One that is not there after so long never comes.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
const NEVER: &str = "It started, but its session did not come. Look for it on the board before you send this again.";
const LOOK: Duration = Duration::from_millis(100);
/// How long the record may take to say that a stopped turn was cut off, where only the agent of the session knows.
pub(super) const WRITTEN: Duration = Duration::from_secs(5);

/// After "Switch now" or "Stop and send": what goes once the turn has stopped, and what the stop said about that turn.
#[derive(Clone)]
pub(super) struct Switch {
    pub next: After,
    /// None until the stop answers.
    pub said: Option<Stopped>,
}

#[derive(Clone, PartialEq)]
pub(super) enum After {
    /// Who goes on with the session.
    Other(Box<Another>),
    /// The follow-up that goes first (issue 133).
    Send(i64),
}

type Turn = Box<dyn Fn(&mut Composer, &mut Context<Composer>)>;

impl Composer {
    /// Who gets the next message, when it is not the agent of the session with its account.
    pub(super) fn other(&self) -> Option<Another> {
        let session = self.session.as_ref()?;
        let other = self.shared.drafts().others.get(&session.id).cloned()?;
        (!other.is_of(session)).then_some(other)
    }

    pub(super) fn others(&self) -> Vec<Agent> {
        let Some(session) = &self.session else { return Vec::new() };
        let mut others = self.shared.next_agents(session);
        // One that was chosen can be taken back, also when its device has gone offline since.
        let chosen = self.other().map(|other| other.agent).filter(|agent| Some(*agent) != session.agent);
        others.extend(chosen.filter(|agent| !others.contains(agent)));
        others
    }

    /// None where its agent has one account.
    pub(super) fn login(&self, other: &Another) -> Option<Login> {
        let all = self.shared.backend.accounts_for(&self.session.as_ref()?.id, other.agent);
        let several = all.len() > 1;
        all.into_iter().find(|login| several && login.id == other.account)
    }

    /// Whose login the next message uses, and whose those are that nobody asked yet. Those of another device are asked there.
    pub(super) fn ask_whose(&self, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref().filter(|session| session.computer.is_none()) else { return };
        let own = || Some((session.agent?, session.account.as_ref().and_then(|login| login.id.clone())));
        let other = self.other();
        if session.in_vscode && other.is_none() {
            return;
        }
        let next = other.map(|other| (other.agent, other.account)).or_else(own);
        let new = self.shared.other_accounts(session).into_iter().map(|other| other.login);
        let new =
            new.filter(|login| login.whose == Whose::NotAsked).filter_map(|login| Some((session.agent?, login.id)));
        for (agent, account) in next.into_iter().chain(new) {
            self.shared.ask_whose(agent, account, cx);
        }
    }

    /// Whether only the account is another one.
    pub(super) fn is_own(&self, other: &Another) -> bool {
        self.session.as_ref().is_some_and(|session| session.agent == Some(other.agent))
    }

    pub(super) fn name_of(&self, other: &Another) -> String {
        let login = self.login(other);
        match login.filter(|_| self.is_own(other)) {
            Some(login) => login.name,
            None => words::agent(Some(other.agent)).unwrap_or_default().into(),
        }
    }

    pub(super) fn models_of(&self, other: &Another) -> Option<&Reply<Vec<Model>>> {
        let of = |(agent, account, _): &&(Agent, _, _)| *agent == other.agent && *account == other.account;
        self.others.iter().find(of).map(|(.., models)| models)
    }

    /// Whether somebody else was chosen and has not begun.
    pub fn is_chosen(&self) -> bool {
        self.starting().is_none() && self.other().is_some()
    }

    pub fn starting(&self) -> Option<Another> {
        self.shared.drafts().starting(&self.session.as_ref()?.id).cloned()
    }

    /// Who goes on with the session, from Enter until its own record says the same.
    fn begun(&self) -> Option<Another> {
        let came = || self.shared.drafts().came(&self.session.as_ref()?.id).cloned().filter(|_| self.came);
        self.starting().or_else(came)
    }

    /// The session as its page shows it, see `receiver::begun`.
    pub fn seen(&self) -> Option<Arc<Session>> {
        let session = self.session.as_ref()?;
        let Some(another) = self.begun() else { return Some(session.clone()) };
        let mut all = self.shared.backend.accounts_for(&session.id, another.agent).into_iter();
        let login = all.find(|login| login.id == another.account);
        let page = receiver::begun(session, &another, login);
        Some(Arc::new(if self.starting().is_some() { receiver::starting(page) } else { page }))
    }

    /// The session with the model and the account of its next message from the click on, as the session panel shows it, and
    /// when a turn that runs takes each, where it does not have it. Another agent stands there only from Enter on.
    pub fn chosen(&self) -> Option<(Arc<Session>, [Option<String>; 2])> {
        let (record, next) = (self.seen()?, self.receiver()?);
        if self.begun().is_some() || next.agent != record.agent {
            return Some((record, [None, None]));
        }
        let login = self.other().and_then(|other| self.login(&other));
        let had = (record.model.clone().filter(|model| !model.is_empty()), record.effort.clone());
        let ours = self.modes.as_ref().is_some_and(|modes| modes.at_once);
        let holds = (had != (next.model.clone(), next.effort.clone()))
            .then(|| words::model_holds(&record, ours))
            .flatten()
            .map(|holds| holds.strip_prefix("Holds ").unwrap_or(holds).to_string());
        // A running program keeps its login.
        let done =
            login.as_ref().filter(|_| record.works()).map(|_| format!("when {} is done", words::speaker(record.agent)));
        let shown = Session {
            model: next.model,
            effort: next.effort,
            account: login.or_else(|| record.account.clone()),
            ..(*record).clone()
        };
        Some((Arc::new(shown), [holds, done]))
    }

    fn mode_for_other(&self, session: &Session, other: &Another) -> Option<Mode> {
        let offered = self.shared.backend.next_modes(&session.id, other.agent);
        mode_then(session, other, self.mode_next(), &offered)
    }

    /// That the chosen agent gets a mode with fewer rights than the session has.
    pub(super) fn fewer(&self) -> Option<String> {
        let (session, other) = (self.session.as_ref()?, self.other().filter(|other| other.mode.is_none())?);
        let (had, now) = (self.mode_next()?, self.mode_for_other(session, &other));
        words::fewer((session.agent, &had), other.agent, now.as_ref())
    }

    /// Who gets the next message. Every part that speaks of it asks here.
    pub fn receiver(&self) -> Option<Receiver> {
        let (session, starting) = (self.session.as_ref()?, self.starting());
        if let Some(another) = self.begun() {
            let own = self.is_own(&another) && starting.is_some();
            let mode = self.mode_next().filter(|_| starting.is_none()).or(another.mode);
            let picked = self.picked().filter(|_| starting.is_none());
            let fresh = !(own && self.whole) && (starting.is_some() || self.usage.is_none());
            return Some(Receiver { fresh, new: !own, ..Receiver::own(&*self.seen()?, picked, mode, true) });
        }
        let picked = self.picked();
        Some(match self.other().filter(|_| self.edited().is_none()) {
            Some(other) => Receiver::another(session, &other, picked, self.mode_for_other(session, &other), self.whole),
            None => Receiver::own(session, picked, self.mode_next(), false),
        })
    }

    /// Why the chosen one cannot go on with the session, and whether that is sure. What is not sure is only said: the person
    /// can have signed in meanwhile, and the next try can work.
    pub(super) fn cannot(&self) -> Option<(Notice, bool)> {
        let (session, other) = (self.session.as_ref()?, self.other()?);
        let (name, here) = (self.name_of(&other), session.computer.is_none());
        if let Some(computer) = words::computer(session).filter(|_| session.state == State::Elsewhere) {
            return Some((words::away(computer), true));
        }
        let models = self.models_of(&other);
        let why = models.and_then(|models| models.as_ref().err());
        // Of the others nobody knows whether they need a login.
        let login = matches!(other.agent, Agent::Claude | Agent::Codex)
            .then(|| self.shared.backend.accounts_for(&session.id, other.agent))
            .and_then(|all| all.into_iter().find(|login| login.id == other.account));
        if login.is_some_and(|login| login.whose == Whose::Nobody) {
            return Some((words::signed_out(&name, here), true));
        }
        match why {
            Some(why) => Some((words::cannot_start(&name, why, here), is_sure(why))),
            None => Some((other.picked.unusable(models?)?, true)),
        }
    }

    /// Asks for the models of the one that is chosen. Each of them starts a program, so not of all.
    pub(super) fn ask_other(&mut self, cx: &mut Context<Self>) {
        (self.lacks, self.whole) = (false, true);
        let Some((other, id)) = self.other().zip(self.id()) else { return };
        let (own, here) =
            (self.is_own(&other), self.session.as_ref().is_some_and(|session| session.computer.is_none()));
        self.looks = true;
        let Another { agent, account, .. } = other;
        let backend = self.shared.backend.clone();
        self.asking_other = cx.spawn(async move |this, cx| {
            let (first, session, to) = (backend.clone(), id.clone(), account.clone());
            // A yes is good for some minutes, and a no is asked again each time.
            let (who, whose) = (backend.clone(), account.clone());
            let login =
                cx.background_spawn(async move { here && who.signed_in(agent, whose.as_deref(), false).is_ok() });
            let ask = async move { first.moving(&session, agent, to.as_deref()).ok() };
            if let Some((whole, lacks)) = cx.background_spawn(ask).await {
                let _ = this.update(cx, |this, cx| {
                    (this.whole, this.lacks) = (whole, own && lacks);
                    cx.notify();
                });
            }
            let of = account.clone();
            let models = cx.background_spawn(async move { backend.next_models(&id, agent, of.as_deref()) }).await;
            let _ = this.update(cx, |this, cx| {
                this.others.retain(|(other, of, _)| (other, of) != (&agent, &account));
                this.others.push((agent, account, models));
                cx.notify();
            });
            login.await;
            let _ = this.update(cx, |this, cx| {
                this.looks = false;
                cx.notify();
            });
        });
    }

    pub(super) fn take_other(&mut self, mut other: Option<Another>, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        {
            let mut drafts = self.shared.drafts();
            let key = |one: &Another| (one.agent.name(), one.account.clone());
            let was = drafts.others.remove(&id);
            if was.as_ref().map(key) != other.as_ref().map(key) {
                if let Some(was) = was {
                    self.were.insert(key(&was), was);
                }
                other = other.map(|next| self.were.remove(&key(&next)).unwrap_or(next));
            }
            if let Some(other) = other {
                drafts.others.insert(id, other);
            }
        }
        self.shared.save_drafts(cx);
        cx.notify();
    }

    /// The next message goes to this account of the same agent. Nothing is sent now.
    pub fn switch_to(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else { return };
        if session.account.as_ref().is_some_and(|own| own.id == account) {
            return self.take_other(None, cx);
        }
        let there = self.shared.other_accounts(&session).iter().any(|other| other.login.id == account);
        if let Some(agent) = session.agent.filter(|_| there) {
            let other = self.shared.drafts().as_account(&session.id, agent, account);
            self.take_other(Some(other), cx);
            self.ask_other(cx);
        }
    }

    /// With the account that it used last.
    pub(super) fn switch_agent(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let account = self.last_account(agent);
        self.switch_login(agent, account, cx);
    }

    /// Of another agent on this computer. Another device has its own.
    fn last_account(&self, agent: Agent) -> Option<String> {
        let here = self.session.as_ref().is_some_and(|session| session.computer.is_none());
        self.shared.last_account(HERE, agent).filter(|_| here).and_then(|login| login.id)
    }

    pub(super) fn switch_login(&mut self, agent: Agent, account: Option<String>, cx: &mut Context<Self>) {
        if self.session.as_ref().is_some_and(|session| session.agent == Some(agent)) {
            return self.switch_to(account, cx);
        }
        self.take_other(Some(Another { agent, picked: Picked::default(), account, mode: None }), cx);
        self.ask_other(cx);
    }

    /// Stops the turn, and then the chosen one goes on with the session by itself, see `switched`. Only on a click: it
    /// stops work.
    pub(super) fn switch_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.goes_on_as = self.other().map(|next| Switch { next: After::Other(Box::new(next)), said: None });
        self.stop(window, cx);
    }

    /// Stops the turn, and then this follow-up goes before all others, see `switched`. Only on a click: it stops work.
    pub(super) fn stop_and_send(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.goes_on_as = Some(Switch { next: After::Send(followup), said: None });
        self.stop(window, cx);
    }

    /// What the stop said about the turn that it named. Nothing goes out before that answer is there, whatever the
    /// record says meanwhile.
    pub(super) fn stopped(&mut self, said: Stopped, window: &mut Window, cx: &mut Context<Self>) {
        let Some(switch) = &mut self.goes_on_as else { return };
        switch.said = Some(said);
        if said == Stopped::Unsure {
            self.after_stop = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(WRITTEN).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    // Nobody said that the turn ended well either, so it counts as cut off.
                    if let Some(switch) = this.goes_on_as.as_mut().filter(|s| s.said == Some(Stopped::Unsure)) {
                        switch.said = Some(Stopped::Cut);
                    }
                    this.switched(window, cx);
                });
            });
        }
        self.switched(window, cx);
    }

    /// Once the stopped turn is over, with the word that a cut-off session goes on with. Nothing goes out where the stop
    /// cut nothing off, because the turn had ended by itself before it got there, or ran on to its end: then the chosen
    /// one only stays chosen for the next message (issue 130). Not when the person has chosen otherwise since. What
    /// waits and what is in the box stay, as with any other start of that one. A follow-up of "Stop and send" goes also
    /// where the turn had ended by itself: the session rests, as the person wanted. A stop that failed never gets here.
    pub(super) fn switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone().filter(|session| words::at_work(session).is_none()) else { return };
        let Some(switch) = self.goes_on_as.clone() else { return };
        let Some(said) = switch.said else { return };
        // Where its agent alone says how the turn ended, the record says it for the few seconds that `stopped` waits.
        if said == Stopped::Unsure && session.paused.is_none() {
            return;
        }
        self.goes_on_as = None;
        match switch.next {
            After::Send(followup) => self.send_first(followup, window, cx),
            After::Other(next)
                if said != Stopped::Over && self.other().as_ref() == Some(&*next) && self.starting().is_none() =>
            {
                self.begin(*next, CONTINUE.into(), Vec::new(), window, cx)
            }
            After::Other(_) => {}
        }
        cx.notify();
    }

    pub(super) fn is_switching(&self) -> bool {
        self.goes_on_as.as_ref().is_some_and(|switch| matches!(switch.next, After::Other(_)))
    }

    /// The follow-up of "Stop and send" whose turn has not stopped yet.
    pub(super) fn sends_first(&self) -> Option<i64> {
        match self.goes_on_as.as_ref()?.next {
            After::Send(followup) => Some(followup),
            After::Other(_) => None,
        }
    }

    /// When that fails and nobody looks at the page, a toast says it.
    pub fn begin(
        &mut self,
        another: Another,
        text: String,
        named: Vec<Mentioned>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else { return };
        let mode = self.mode_for_other(&session, &another);
        let mut another = Another { mode, ..another };
        // A new session of the same agent begins with the same model, as `task::as_before` says, and its page with its name.
        if self.is_own(&another) && !self.whole && another.picked.model.is_none() {
            let models = self.models_of(&another).and_then(|models| models.as_deref().ok());
            another.picked = models.map(|models| works_with(&session, models)).unwrap_or(another.picked);
        }
        let name = self.name_of(&another);
        let going = go_on(&self.shared, session, another, (text, named), cx.weak_entity(), window, cx);
        self.fill(window, cx);
        cx.emit(Did::Left);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let Err(why) = going.await else { return };
            if !this.read_with(cx, |this, _| this.seen).unwrap_or_default() {
                let toast = Toast::new("other", Tone::Bad, format!("{name} did not start"));
                let _ = cx.update(|window, cx| toast.about(why).show(window, cx));
            }
        })
        .detach();
    }
}

/// `page` is the box of that session. The error says why nothing goes on.
pub fn go_on(
    shared: &Shared,
    session: Arc<Session>,
    another: Another,
    (text, mut named): (String, Vec<Mentioned>),
    page: WeakEntity<Composer>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<(), String>> {
    let (shared, key) = (shared.clone(), session.id.clone());
    let sent = shared.drafts().leave_to(&key, another.clone(), text.clone(), named.clone(), now());
    shared.save_drafts(cx);
    // This one can have been continued before.
    let of_chat = |session: &&Arc<Session>| session.is(&key);
    let before: Vec<_> = shared.sessions.borrow().iter().filter(of_chat).map(|s| s.id.clone()).collect();
    let known = shared.sessions.borrow().iter().find(|s| s.is(&key)).cloned();
    let works = words::at_work(known.as_ref().unwrap_or(&session)).is_some();
    window.spawn(cx, async move |cx| {
        let (backend, old) = (shared.backend.clone(), key.clone());
        let started = cx
            .background_spawn(async move {
                let name = mention::mention(&hide(&mention::title(&session.title)));
                if works {
                    return Err(STILL_WORKS.into());
                }
                let Another { agent, account, .. } = &another;
                let (own, account, mut choice) = (session.agent == Some(*agent), account.as_deref(), another.choice());
                if own && backend.moving(&old, *agent, account)?.0 {
                    return backend.go_on_as(&old, account, &name, &text, &choice);
                }
                // A new session would begin with the usual mode of that account or agent. Where no page chose it.
                let has = backend.session_modes(&old).ok().and_then(|modes| modes.now);
                let offered = backend.next_modes(&old, *agent);
                let mode = mode_then(&session, &another, has, &offered).map(|mode| mode.id);
                if own {
                    // It is a new session, which would begin with the usual model of that account.
                    let models = backend.next_models(&old, *agent, account)?;
                    let picked = task::as_before(&session, another.picked.clone(), models)?;
                    choice = picked.choice();
                }
                choice.mode = mode;
                let (task, here) = (task::go_on_with(&name, &text), session.computer.is_none());
                named.retain(|known| known.id != old);
                // First, because the chat is known by the first session that a message names.
                named.insert(0, Mentioned { name, id: old.clone(), about: None });
                let task = whole(&task, &named, |id| {
                    if id == old { backend.hand_over(id, task.len()) } else { backend.mention(id, here) }
                })?;
                backend.go_on_with(&old, *agent, account, &task, &choice)
            })
            .await;
        // The page of the new session is there as soon as its first message was read.
        let next = || {
            let sessions = shared.sessions.borrow();
            let new = sessions.iter().find(|s| s.id != key && s.is(&key) && !before.contains(&s.id));
            new.map(|new| new.id.clone())
        };
        // Another account can go on with the same session.
        let same = started.as_ref() == Ok(&key);
        let runs = started.as_ref().map_or_else(|why| why.contains(RUNNING), |_| true);
        if runs {
            shared.drafts().runs(&key, sent);
            let since = Instant::now();
            while !same && next().is_none() && since.elapsed() < PATIENCE {
                cx.background_executor().timer(LOOK).await;
            }
        }
        let went = match (if same { Some(key.clone()) } else { next() }, started) {
            (Some(new), _) => Ok(new),
            (None, Ok(_)) => Err(NEVER.into()),
            (None, Err(why)) => Err(words::plainly(&why)),
        };
        match &went {
            Ok(new) => shared.drafts().move_to(&key, new),
            Err(why) => shared.drafts().did_not_start(&key, sent, why.clone()),
        }
        let _ = cx.update(|_, cx| shared.save_drafts(cx));
        let _ = page.update_in(cx, |page, window, cx| {
            // Someone who went on to another page stays there.
            if page.id().as_ref() == Some(&key) {
                match &went {
                    Ok(new) if !same => cx.emit(Did::Moved(new.clone())),
                    _ => page.refill(window, cx),
                }
            }
            // Its turn is named a moment after it began.
            page.look_for_turn(cx);
            cx.emit(Did::Sent);
            cx.notify();
        });
        if let Ok(new) = &went {
            bring(&shared, new, &page, cx).await;
        }
        went.map(drop)
    })
}

pub(super) fn rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let Some(session) = this.read(cx).session.clone() else { return Vec::new() };
    let editor = this.read(cx).shared.clone().in_vscode(&session, cx);
    let composer = this.read(cx);
    let (other, others) = (composer.other(), composer.others());
    let row = |now: bool, name: SharedString, icon: Icon, turn: Turn| {
        let this = this.clone();
        let take = move |_: &mut Window, cx: &mut App| {
            if !now {
                this.update(cx, |this, cx| turn(this, cx));
            }
        };
        Item { now, stays: true, ..Item::new(name, icon, take) }
    };
    let whose = |agent: Agent, account: Option<&str>| {
        let mut all = composer.shared.backend.accounts_for(&session.id, agent).into_iter();
        let login = all.find(|login| login.id.as_deref() == account);
        login.map(|login| SharedString::from(words::whose(&login)))
    };
    let own_account = session.account.as_ref().and_then(|login| login.id.clone());
    let several = session.agent.is_some_and(|agent| composer.shared.backend.accounts_for(&session.id, agent).len() > 1);
    let removed = several && session.account.is_none();
    // Who gets the next message, and with which account.
    let (using, used) = match &other {
        Some(other) => (Some(other.agent), other.account.clone()),
        None => (session.agent, own_account.clone()),
    };
    // One row for each agent. Its accounts stand beside it, as the efforts of a model do.
    let agent_row = |agent: Agent, name: SharedString, turn: Turn| {
        let now = using == Some(agent);
        let takes = match () {
            _ if now => used.clone(),
            _ if session.agent == Some(agent) => own_account.clone(),
            _ => composer.last_account(agent),
        };
        let logins = composer.shared.backend.logins(&session.id, agent);
        let logins = if logins.len() > 1 { logins } else { Vec::new() };
        let note = logins.iter().find(|other| other.login.id == takes).map(|other| other.login.name.clone().into());
        let beside = logins.into_iter().map(|Other { login, full }| {
            let (this, id) = (this.clone(), login.id.clone());
            let take = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.switch_login(agent, id.clone(), cx));
            };
            Row::Item(Item {
                name: login.full().into(),
                now: now && login.id == used,
                about: full.map(|until| words::full_until(&until).into()),
                stays: true,
                take: Some(Rc::new(take)),
                ..Item::default()
            })
        });
        Item { note, beside: beside.collect(), ..row(now, name, icons::agent(Some(agent)), turn) }
    };
    let own = words::agent(session.agent).unwrap_or("Its own agent");
    let own = match session.agent {
        Some(agent) => agent_row(agent, own.into(), Box::new(|this, cx| this.take_other(None, cx))),
        None => row(other.is_none(), own.into(), icons::agent(None), Box::new(|this, cx| this.take_other(None, cx))),
    };
    let login = match (&other, editor) {
        (Some(other), _) => whose(other.agent, other.account.as_deref()),
        (None, Ok(true)) => Some(words::IN_VSCODE.into()),
        (None, Err(why)) => Some(why.into()),
        // Of an account that was removed nobody knows whose it was.
        (None, Ok(false)) => session.agent.filter(|_| !removed).and_then(|agent| whose(agent, own_account.as_deref())),
    };
    let agents = others.iter().map(|agent| {
        let agent = *agent;
        let name = words::agent(Some(agent)).unwrap_or_default().into();
        agent_row(
            agent,
            name,
            Box::new(move |this: &mut Composer, cx: &mut Context<Composer>| this.switch_agent(agent, cx)),
        )
    });
    let mut rows: Vec<Row> = std::iter::once(own).chain(agents).map(Row::Item).collect();
    if let Some(other) = composer.starting() {
        // What is chosen now would be for a session that is not there yet.
        return rows_while(&composer.name_of(&other));
    }
    if let [Row::Item(only)] = &*rows
        && only.beside.is_empty()
    {
        rows.clear()
    } else {
        rows.push(Row::Below);
        // Not beside the name of the agent: it comes late, and would push the rows below it.
        rows.extend(login.map(Row::Line));
    }
    let this = this.clone();
    let list = |list: Option<&Reply<Vec<Model>>>, picked: &Picked, pick: model_menu::Pick| match list {
        None => vec![Row::Soon("Looking for models".into())],
        Some(Err(why)) => vec![Row::Line(words::plainly(why).into())],
        Some(Ok(all)) => model_menu::models(all, picked, pick),
    };
    rows.extend(match other {
        Some(other) => {
            let models = composer.models_of(&other);
            let now = match models {
                Some(Ok(models)) if other.picked.model.is_none() && composer.is_own(&other) => {
                    works_with(&session, models)
                }
                _ => other.picked.clone(),
            };
            let own = composer.is_own(&other);
            let pick = move |picked: Picked, cx: &mut App| {
                let other = Another { picked, ..other.clone() };
                this.update(cx, |this, cx| this.take_other(Some(other), cx))
            };
            let pick: model_menu::Pick = Rc::new(pick);
            let usual = matches!(models, Some(Ok(all)) if !all.is_empty() && !own);
            let usual = usual.then(|| model_menu::usual("Default model", &now, pick.clone()));
            usual.into_iter().chain(list(models, &now, pick)).collect()
        }
        None => {
            let models = composer.models.as_ref();
            let now =
                composer.picked().or_else(|| Some(works_with(&session, models?.as_ref().ok()?))).unwrap_or_default();
            let session = session.clone();
            let pick = move |picked: Picked, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.shared.drafts().choose(&session, picked);
                    this.shared.share_picks();
                    this.shared.save_drafts(cx);
                    cx.notify();
                });
            };
            list(models, &now, Rc::new(pick))
        }
    });
    // An agent that chooses its model itself has none to list.
    rows.pop_if(|last| matches!(last, Row::Rule | Row::Below));
    rows
}

/// The menus while another agent starts.
pub fn rows_while(name: &str) -> Vec<Row> {
    vec![Row::Line(format!("{name} starts. You can choose here when it has begun.").into())]
}

pub(super) fn modes(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(id), Some(other)) = (composer.id(), composer.other()) else { return Vec::new() };
    let modes = composer.shared.backend.next_modes(&id, other.agent);
    let now = composer.receiver().and_then(|receiver| receiver.mode).map(|mode| mode.id);
    let note = composer.fewer().unwrap_or_else(|| words::checks(Some(other.agent)));
    // Another account begins as the session is.
    let free = (!composer.is_own(&other)).then(|| format!("{} decides", words::speaker(Some(other.agent))));
    let risk = words::without_checks(Some(other.agent), from_computer(&id).is_none());
    let this = this.clone();
    let pick = move |mode: Option<Mode>, cx: &mut App| {
        let other = Another { mode, ..other.clone() };
        this.update(cx, |this, cx| this.take_other(Some(other), cx))
    };
    model_menu::modes(&modes, now.as_deref(), free, &risk, &note, Rc::new(pick))
}
