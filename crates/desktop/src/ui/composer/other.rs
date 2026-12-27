//! The same work with another agent: the next message starts that one on the computer of the session and in its folder, with
//! all it needs to know, and the page goes on with it.

use super::{Composer, Did};
use crate::ui::popup::{Item, Row};
use crate::ui::{icons, model_menu};
use agentmind_desktop::app::{Model, RUNNING, Reply, hide};
use agentmind_desktop::drafts::{Mentioned, whole};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::mention;
use agentmind_desktop::task::{self, Picked, works_with};
use agentmind_desktop::words;
use gpui_kit::*;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A new session has a page only when it was read, which can take so long.
const PATIENCE: Duration = Duration::from_secs(20);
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

    /// Starts the other agent with this text. The text comes back when it does not start.
    pub(super) fn send_to_other(
        &mut self,
        (agent, picked): (Agent, Picked),
        text: String,
        mut named: Vec<Mentioned>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else { return };
        let (id, name) = (session.id.clone(), mention::mention(&hide(&mention::title(&session.title))));
        let task = task::go_on_with(&name, &text, None);
        named.retain(|known| known.id != id);
        // First, because the chat is known by the first session that a message names.
        named.insert(0, Mentioned { name, id: id.clone(), about: None });
        self.starting = Some((id.clone(), agent));
        {
            let mut drafts = self.shared.drafts();
            drafts.forgive(&id);
            drafts.write(&id, String::new());
        }
        self.fill(window, cx);
        cx.notify();
        let shared = self.shared.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (backend, old, here) = (shared.backend.clone(), id.clone(), session.computer.is_none());
            let started = cx
                .background_spawn(async move {
                    let task = whole(&task, &named, |id| {
                        if id == old { backend.hand_over(id, task.len()) } else { backend.mention(id, here) }
                    })?;
                    backend.go_on_with(&old, agent, &task, &picked.choice())
                })
                .await;
            let since = Instant::now();
            let known = |id: &String| shared.sessions.borrow().iter().any(|session| session.id == *id);
            while started.as_ref().is_ok_and(|new| !known(new)) && since.elapsed() < PATIENCE {
                cx.background_executor().timer(LOOK).await;
            }
            {
                let mut drafts = shared.drafts();
                match &started {
                    Ok(_) => drop(drafts.others.remove(&id)),
                    // It runs, so the text must not go out again.
                    Err(why) if why.contains(RUNNING) => drafts.trouble(&id, words::plainly(why)),
                    Err(why) => {
                        drafts.give_back(&id, &text);
                        drafts.trouble(
                            &id,
                            format!(
                                "{} did not start. {}",
                                words::agent(Some(agent)).unwrap_or_default(),
                                words::plainly(why)
                            ),
                        );
                    }
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.starting.take_if(|(starting, _)| *starting == id);
                shared.save_drafts(cx);
                // Someone who went on to another page stays there.
                if this.id().as_ref() == Some(&id) {
                    match started {
                        Ok(new) if known(&new) => cx.emit(Did::Moved(new)),
                        _ => this.refill(window, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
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
                    this.shared.save_drafts(cx);
                    cx.notify();
                });
            };
            list(models, of, &now, Rc::new(pick))
        }
    });
    rows
}
