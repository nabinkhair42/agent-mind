//! The same work with another agent: the next message starts that one on the computer of the session and in its folder, with
//! all it needs to know, and the page goes on with it.

use super::send::bring;
use super::{Composer, Did};
use crate::ui::parts::{Toast, Tone};
use crate::ui::popup::{Item, Row};
use crate::ui::{Shared, icons, model_menu, now};
use agentmind_desktop::app::{Model, RUNNING, Reply, hide};
use agentmind_desktop::drafts::{Another, Mentioned, whole};
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::mention;
use agentmind_desktop::task::{self, Picked, works_with};
use agentmind_desktop::words;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A new session has a page only when it was read, which can take so long. The person can go on writing meanwhile.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(100);

impl Composer {
    /// The agent that the next message goes to, when it is not the one of the session.
    pub(super) fn other(&self) -> Option<(Agent, Picked)> {
        let (agent, picked) = self.shared.drafts().others.get(&self.session.as_ref()?.id).cloned()?;
        Some((agent, picked.among(self.others.iter().find(|(other, _)| *other == agent).map(|(_, models)| models))))
    }

    /// Those that could go on with the work of this session.
    pub(super) fn others(&self) -> Vec<Agent> {
        let mut others = self.session.as_ref().map(|session| self.shared.next_agents(session)).unwrap_or_default();
        // One that was chosen can be taken back, also when its device has gone offline since.
        others.extend(self.other().map(|(agent, _)| agent).filter(|agent| !others.contains(agent)));
        others
    }

    /// Asks for the models of the one that is chosen. Each of them starts a program, so not of all.
    pub(super) fn ask_other(&mut self, cx: &mut Context<Self>) {
        let Some(((agent, _), id)) = self.other().zip(self.id()) else { return };
        let backend = self.shared.backend.clone();
        self.asking_other = cx.spawn(async move |this, cx| {
            let models = cx.background_spawn(async move { backend.next_models(&id, agent) }).await;
            let _ = this.update(cx, |this, cx| {
                this.others.retain(|(other, _)| *other != agent);
                this.others.push((agent, models));
                cx.notify();
            });
        });
    }

    fn take_other(&mut self, other: Option<(Agent, Picked)>, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        {
            let mut drafts = self.shared.drafts();
            match other {
                Some(other) => drafts.others.insert(id, other),
                None => drafts.others.remove(&id),
            };
        }
        cx.notify();
    }

    /// Has somebody else go on with this session, from this text on. When that fails and nobody looks at the page, a toast
    /// says it.
    pub fn begin(
        &mut self,
        another: Another,
        text: String,
        named: Vec<Mentioned>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else { return };
        let name = words::agent(Some(another.agent)).unwrap_or_default();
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

/// Has another agent or account go on with the work of a session. Its text stands in the conversation from now on, and what
/// the person writes meanwhile goes behind it. `page` is the box of that session. The error says why nothing goes on.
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
    let agent = words::agent(Some(another.agent)).unwrap_or_default();
    // This one can have been continued before.
    let of_chat = |session: &&Arc<Session>| session.is(&key);
    let before: Vec<_> = shared.sessions.borrow().iter().filter(of_chat).map(|s| s.id.clone()).collect();
    window.spawn(cx, async move |cx| {
        let (backend, old) = (shared.backend.clone(), key.clone());
        let started = cx
            .background_spawn(async move {
                let name = mention::mention(&hide(&mention::title(&session.title)));
                if let Some(account) = &another.account {
                    return backend.go_on_as(&old, account.as_deref(), &name, &text);
                }
                let (task, here) = (task::go_on_with(&name, &text, None), session.computer.is_none());
                named.retain(|known| known.id != old);
                // First, because the chat is known by the first session that a message names.
                named.insert(0, Mentioned { name, id: old.clone(), about: None });
                let task = whole(&task, &named, |id| {
                    if id == old { backend.hand_over(id, task.len()) } else { backend.mention(id, here) }
                })?;
                backend.go_on_with(&old, another.agent, &task, &another.picked.choice())
            })
            .await;
        // The page of the new session is there as soon as its first message was read.
        let next = || {
            let sessions = shared.sessions.borrow();
            let new = sessions.iter().find(|s| s.id != key && s.is(&key) && !before.contains(&s.id));
            new.map(|new| new.id.clone())
        };
        let runs = started.as_ref().map_or_else(|why| why.contains(RUNNING), |_| true);
        if runs {
            shared.drafts().runs(&key, sent);
            let since = Instant::now();
            while next().is_none() && since.elapsed() < PATIENCE {
                cx.background_executor().timer(LOOK).await;
            }
        }
        let (late, new) = (next().is_none(), next().or_else(|| started.clone().ok()));
        let went = match (&new, started) {
            (Some(new), _) => {
                let mut drafts = shared.drafts();
                drafts.move_to(&key, new);
                if late {
                    drafts.trouble(
                        &key,
                        format!("{agent} started. Its session comes here as soon as it says something."),
                    );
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
                    Some(new) if !late => cx.emit(Did::Moved(new.clone())),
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

/// The agents, and below them the models of the one that is chosen, as in the menu of a new task.
pub(super) fn rows(this: &Entity<Composer>, cx: &mut App) -> Vec<Row> {
    let composer = this.read(cx);
    let Some(session) = composer.session.clone() else { return Vec::new() };
    let (other, others) = (composer.other(), composer.others());
    let chosen = other.as_ref().map(|(agent, _)| *agent);
    let agents = std::iter::once(None).chain(others.iter().copied().map(Some)).map(|agent| {
        let (of, this) = (agent.or(session.agent), this.clone());
        let take = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if agent != this.other().map(|(agent, _)| agent) {
                    this.take_other(agent.map(|agent| (agent, Picked::default())), cx);
                    this.ask_other(cx);
                }
            });
        };
        Item {
            now: agent == chosen,
            stays: true,
            ..Item::new(words::agent(of).unwrap_or("Its own agent"), icons::agent(of), take)
        }
    });
    let mut rows: Vec<Row> =
        if others.is_empty() { Vec::new() } else { agents.map(Row::Item).chain([Row::Rule]).collect() };
    let this = this.clone();
    let list = |list: Option<&Reply<Vec<Model>>>, of: Option<Agent>, picked: &Picked, pick: model_menu::Pick| match list
    {
        None => vec![Row::Soon("Looking for models".into())],
        Some(Err(why)) => vec![Row::Line(words::plainly(why).into())],
        Some(Ok(all)) if all.is_empty() => {
            vec![Row::Line(format!("{} decides which model it uses", words::speaker(of)).into())]
        }
        Some(Ok(all)) => model_menu::models(all, picked, pick),
    };
    rows.extend(match other {
        Some((agent, picked)) => {
            let models = composer.others.iter().find(|(other, _)| *other == agent).map(|(_, models)| models);
            let pick = move |picked: Picked, cx: &mut App| {
                this.update(cx, |this, cx| this.take_other(Some((agent, picked)), cx))
            };
            list(models, Some(agent), &picked, Rc::new(pick))
        }
        None => {
            let models = composer.models.as_ref();
            let now =
                composer.picked().or_else(|| Some(works_with(&session, models?.as_ref().ok()?))).unwrap_or_default();
            let (of, session) = (session.agent, session.clone());
            let pick = move |picked: Picked, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.shared.drafts().choose(&session, picked);
                    this.shared.share_picks();
                    this.shared.save_drafts(cx);
                    cx.notify();
                });
            };
            list(models, of, &now, Rc::new(pick))
        }
    });
    rows
}
