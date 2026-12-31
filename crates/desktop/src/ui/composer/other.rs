//! The next message goes to another agent on the computer of the session, or to another account of the same one, and the
//! page goes on with that.

use super::send::bring;
use super::{Composer, Did};
use crate::ui::parts::{Toast, Tone};
use crate::ui::popup::{Item, Row};
use crate::ui::{Shared, icons, model_menu, now};
use agentmind_desktop::app::{
    HERE, Login, Mode, Model, Other, RUNNING, Reply, STILL_WORKS, Whose, from_computer, hide, mode_for, unchecked,
};
use agentmind_desktop::drafts::{Another, LONGER, Mentioned, whole};
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::mention;
use agentmind_desktop::task::{self, Picked, works_with};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A new session has a page only when it was read, which can take so long. The person can go on writing meanwhile.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(100);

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
        let next = self.other().map(|other| (other.agent, other.account)).or_else(own);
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

    /// What the box shows and what goes out: the one chosen for `other`, else the one chosen for the next text here,
    /// else what the session has, as it is called there. Also without checks: the person said yes to it for this work.
    pub(super) fn mode_of(&self, other: &Another) -> Option<Mode> {
        other.mode.clone().or_else(|| {
            let (session, modes) = (self.session.as_ref()?, self.modes.as_ref());
            let waits = self.shared.drafts().mode(&session.id);
            mode_for(session.agent, waits.or_else(|| modes?.now.clone()).as_ref(), other.agent)
        })
    }

    /// Asks for the models of the one that is chosen. Each of them starts a program, so not of all.
    pub(super) fn ask_other(&mut self, cx: &mut Context<Self>) {
        (self.lacks, self.whole) = (false, true);
        let Some((other, id)) = self.other().zip(self.id()) else { return };
        let own = self.is_own(&other);
        let Another { agent, account, .. } = other;
        let backend = self.shared.backend.clone();
        self.asking_other = cx.spawn(async move |this, cx| {
            let (first, session, to) = (backend.clone(), id.clone(), account.clone());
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
        });
    }

    pub(super) fn take_other(&mut self, other: Option<Another>, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        {
            let mut drafts = self.shared.drafts();
            match other {
                Some(other) => drafts.others.insert(id, other),
                None => drafts.others.remove(&id),
            };
        }
        self.shared.save_drafts(cx);
        cx.notify();
    }

    /// The next message goes to this account of the same agent. Nothing is sent now.
    pub fn switch_to(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else { return };
        let there = self.shared.other_accounts(&session).iter().any(|other| other.login.id == account);
        if let Some(agent) = session.agent.filter(|_| there) {
            let other = self.shared.drafts().as_account(&session.id, agent, account);
            self.take_other(Some(other), cx);
            self.ask_other(cx);
        }
    }

    pub(super) fn switch_agent(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let here = self.session.as_ref().is_some_and(|session| session.computer.is_none());
        let account = self.shared.last_account(HERE, agent).filter(|_| here).and_then(|login| login.id);
        self.take_other(Some(Another { agent, picked: Picked::default(), account, mode: None }), cx);
        self.ask_other(cx);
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
        let another = Another { mode: self.mode_of(&another), ..another };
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
                let mode =
                    choice.mode.clone().or_else(|| mode_for(session.agent, has.as_ref(), *agent).map(|mode| mode.id));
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
        let (late, new) = (!same && next().is_none(), next().or_else(|| started.clone().ok()));
        let went = match (&new, started) {
            (Some(new), _) => {
                let mut drafts = shared.drafts();
                drafts.move_to(&key, new);
                if late {
                    drafts.trouble(&key, format!("{LONGER}. Its session comes here as soon as it says something."));
                }
                Ok(())
            }
            (None, why) => Err(words::plainly(&why.err().unwrap_or_default())),
        };
        if let Err(why) = &went {
            shared.drafts().did_not_start(&key, sent, why.clone());
        }
        let _ = cx.update(|_, cx| shared.save_drafts(cx));
        let _ = page.update_in(cx, |page, window, cx| {
            // Someone who went on to another page stays there.
            if page.id().as_ref() == Some(&key) {
                match &new {
                    Some(new) if !late && !same => cx.emit(Did::Moved(new.clone())),
                    _ => page.refill(window, cx),
                }
            }
            cx.emit(Did::Sent);
            cx.notify();
        });
        if let Some(new) = &new {
            bring(&shared, new, &page, cx).await;
        }
        went
    })
}

pub(super) fn rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let Some(session) = composer.session.clone() else { return Vec::new() };
    let (other, others) = (composer.other(), composer.others());
    let accounts = composer.shared.other_accounts(&session);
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
    let own_account = session.account.as_ref().and_then(|login| login.id.as_deref());
    let several = session.agent.is_some_and(|agent| composer.shared.backend.accounts_for(&session.id, agent).len() > 1);
    let removed = several && session.account.is_none();
    let own = words::agent(session.agent).unwrap_or("Its own agent");
    let own = Item {
        // Of an account that was removed nobody knows whose it was.
        about: session.agent.filter(|_| !removed).and_then(|agent| whose(agent, own_account)),
        ..row(other.is_none(), own.into(), icons::agent(session.agent), Box::new(|this, cx| this.take_other(None, cx)))
    };
    let accounts = accounts.into_iter().map(|Other { login, full }| {
        let now = other.as_ref().is_some_and(|other| composer.is_own(other) && other.account == login.id);
        let (name, id) = (login.full().into(), login.id);
        let turn = move |this: &mut Composer, cx: &mut Context<Composer>| this.switch_to(id.clone(), cx);
        Item {
            about: full.map(|until| words::full_until(&until).into()),
            ..row(now, name, IconName::User.into(), Box::new(turn))
        }
    });
    let agents = others.iter().map(|agent| {
        let (agent, chosen) = (*agent, other.as_ref().filter(|other| other.agent == *agent));
        let name = words::agent(Some(agent)).unwrap_or_default().into();
        let turn = move |this: &mut Composer, cx: &mut Context<Composer>| this.switch_agent(agent, cx);
        let about = chosen.and_then(|other| whose(agent, other.account.as_deref()));
        Item { about, ..row(chosen.is_some(), name, icons::agent(Some(agent)), Box::new(turn)) }
    });
    let mut rows: Vec<Row> = std::iter::once(own).chain(accounts).chain(agents).map(Row::Item).collect();
    if rows.len() == 1 {
        rows.clear()
    } else {
        rows.push(Row::Rule)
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
            let pick = move |picked: Picked, cx: &mut App| {
                let other = Another { picked, ..other.clone() };
                this.update(cx, |this, cx| this.take_other(Some(other), cx))
            };
            list(models, &now, Rc::new(pick))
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
    rows.pop_if(|last| matches!(last, Row::Rule));
    rows
}

pub(super) fn modes(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let (Some(id), Some(other)) = (composer.id(), composer.other()) else { return Vec::new() };
    let modes = composer.shared.backend.next_modes(&id, other.agent);
    let now = composer.mode_of(&other).map(|mode| mode.id);
    let had = composer.modes.as_ref().and_then(|modes| modes.now.as_ref()).is_some_and(Mode::is_unchecked);
    let lost = had && other.mode.is_none() && !now.as_deref().is_some_and(unchecked);
    let note =
        if lost { format!("{} has no mode without checks", words::speaker(Some(other.agent))) } else { String::new() };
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
