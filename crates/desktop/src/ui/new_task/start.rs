//! Starts the task, and waits until its session is known.

use super::{DRAFT, Ended, NewTask, PATIENCE, Stage};
use crate::ui::now;
use agentmind_desktop::app::{App as Backend, HERE, RUNNING, Reply};
use agentmind_desktop::drafts::whole;
use agentmind_desktop::task::{self, ALONE, NO_PROJECT};
use agentmind_desktop::words;
use gpui_kit::*;

impl NewTask {
    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(agent) = self.with(cx) else { return };
        let text = self.chooser.read(cx).whole(cx);
        type Begin = Box<dyn FnOnce(&Backend, &str) -> Reply<String> + Send>;
        let (project, begin): (String, Begin) = match &self.from.now {
            Some(task::Source { session, at }) => {
                let (id, at) = (session.id.clone(), at.clone());
                (session.project.clone(), Box::new(move |backend, task| backend.fork(agent, &id, at.as_deref(), task)))
            }
            None => {
                let (Some(computer), Some(folder)) = (self.at(cx), self.folder(cx)) else { return };
                let computer = computer.id.clone();
                let folder = folder.clone();
                let (choice, account) = (self.agent.read(cx).choice(), self.agent.read(cx).account());
                let start = self.starts_at(cx).cloned();
                (
                    folder.project,
                    Box::new(move |backend, task| match start {
                        Some(start) => {
                            backend.start_in_worktree(agent, account.as_deref(), &folder.path, &start, task, &choice)
                        }
                        None if folder.path == ALONE => backend.start_alone(agent, account.as_deref(), task, &choice),
                        None => backend.start_task(&computer, agent, account.as_deref(), &folder.path, task, &choice),
                    }),
                )
            }
        };
        (self.stage, self.told) = (Stage::Starting, None);
        cx.notify();
        let shared = self.shared.clone();
        let named = self.chooser.read(cx).named(cx);
        let here = !self.chooser.read(cx).away();
        let handed = shared.drafts().handed.as_ref().map(|handed| handed.id.clone());
        // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
        shared.drafts().write(DRAFT, String::new());
        shared.save_drafts(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (backend, task, names) = (shared.backend.clone(), text.clone(), named.clone());
            let started = cx
                .background_spawn(async move {
                    begin(
                        &backend,
                        &whole(&task, &names, |id| {
                            if handed.as_deref() == Some(id) {
                                backend.hand_over(id, task.len())
                            } else {
                                backend.mention(id, here)
                            }
                        })?,
                    )
                })
                .await;
            let runs = started.as_ref().map_or_else(|e| e.contains(RUNNING), |_| true);
            if runs {
                let mut drafts = shared.drafts();
                drafts.handed = None;
                // Its page shows it from the first moment.
                started.iter().for_each(|id| drafts.began(id, text.clone(), named.clone(), now()));
            } else {
                shared.drafts().write(DRAFT, text);
                let _ = cx.update(|_, cx| shared.save_drafts(cx));
            }
            let stage = started.as_ref().map_or(Stage::Writing, |id| Stage::Started(id.clone()));
            let ended = this.update_in(cx, |this, window, cx| {
                if runs {
                    this.agent.update(cx, |menu, cx| menu.started(cx));
                }
                match started {
                    Ok(_) => this.stage = stage,
                    Err(e) if runs => this.finish(Some(Ok(e)), window, cx),
                    Err(e) => {
                        (this.stage, this.told) = (stage, Some(Err(e)));
                        this.from.ended(false);
                        // The text that did not go out stays as it is.
                        (this.over, this.within) = (None, None);
                    }
                }
                cx.emit(Ended);
                cx.notify();
                this.session().map(String::from)
            });
            let Ok(Some(id)) = ended else { return };
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.session() == Some(&id) {
                    let name = words::agent(Some(agent)).unwrap_or_default();
                    let place = match words::project(&project) {
                        _ if project == NO_PROJECT => String::new(),
                        project => format!(" in {project}"),
                    };
                    let told =
                        format!("{name} started{place}. The session comes to the board as soon as it says something.");
                    this.finish(Some(Ok(told)), window, cx);
                    cx.emit(Ended);
                }
            });
        })
        .detach();
    }

    pub fn starts(&self) -> bool {
        self.stage != Stage::Writing
    }

    /// The session of the task that just started.
    pub fn session(&self) -> Option<&str> {
        if let Stage::Started(id) = &self.stage { Some(id) } else { None }
    }

    pub fn told(&self) -> Option<&Reply<String>> {
        self.told.as_ref()
    }

    /// The task runs and no longer belongs to this page.
    pub fn finish(&mut self, told: Option<Reply<String>>, window: &mut Window, cx: &mut Context<Self>) {
        (self.stage, self.told) = (Stage::Writing, told);
        self.from.ended(true);
        self.chooser.update(cx, |chooser, cx| chooser.show("", cx));
        self.text.update(cx, |text, cx| text.set_value("", window, cx));
        if let Some((session, agent)) = self.over.take() {
            self.hand_over(session, agent, window, cx);
        }
        if let Some((project, on)) = self.within.take() {
            self.begin_in(project, on, window, cx);
        }
        cx.notify();
    }

    /// What the person should know now, below the box.
    pub(super) fn known(&self, cx: &App) -> Option<String> {
        let agent = words::agent(self.with(cx)).unwrap_or_default();
        let next = self.next().unwrap_or_default();
        match &self.stage {
            Stage::Writing => self.chooser.read(cx).note().map(String::from).or_else(|| self.obstacle(cx)),
            Stage::Starting => {
                let there = self
                    .at(cx)
                    .filter(|c| c.id != HERE && !self.forks())
                    .map(|c| format!(" on {}", c.name))
                    .unwrap_or_default();
                Some(format!("Starting {agent}{there}. This can take half a minute.{next}"))
            }
            Stage::Started(_) => Some(format!(
                "{agent} started. Its session {}.{next}",
                if next.is_empty() { "opens in a moment" } else { "comes to the board" }
            )),
        }
    }
}
