use super::{DRAFT, Ended, NewTask, PATIENCE, Stage};
use crate::ui::{now, parts};
use agentmind_desktop::app::{App as Backend, HERE, RUNNING, Reply, Wish};
use agentmind_desktop::drafts::whole;
use agentmind_desktop::task::{self, ALONE, NO_PROJECT};
use agentmind_desktop::{wishes, words};
use gpui_kit::*;
use std::path::PathBuf;

fn runs(started: &Reply<String>) -> bool {
    started.as_ref().map_or_else(|e| e.contains(RUNNING), |_| true)
}

impl NewTask {
    /// Only a click of the person opens it, and the keyboard begins on Cancel.
    pub(super) fn ask_to_trust(&self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (this, backend) = (cx.weak_entity(), self.shared.backend.clone());
        let about = words::trusting(&folder);
        parts::asking("Trust this folder?", about, "Trust and start").open(window, cx, move |window, cx| {
            let (backend, folder, this) = (backend.clone(), folder.clone(), this.clone());
            let trusted = cx.background_spawn(async move { backend.trust_folder(&folder) });
            window.spawn(cx, async move |cx| {
                trusted.await?;
                let _ = this.update_in(cx, |this, window, cx| this.start(window, cx));
                Ok(())
            })
        });
    }

    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(agent) = self.with(cx) else { return };
        self.chooser.update(cx, |chooser, cx| chooser.settle(cx));
        let text = self.chooser.read(cx).whole(cx);
        if wishes::asked(&text).is_some() {
            self.told = Some(Err("A wish belongs to a session. Start the task first, then write /wish there.".into()));
            return cx.notify();
        }
        type Begin = Box<dyn FnOnce(&Backend, &str) -> Reply<String> + Send>;
        let (project, begin): (String, Begin) = match &self.from.now {
            Some(task::Source { session, at }) => {
                let (id, at) = (session.id.clone(), at.clone());
                (
                    session.own_project().into(),
                    Box::new(move |backend, task| backend.fork(agent, &id, at.as_deref(), task)),
                )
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
        let from = self.from.now.as_ref();
        let here = !self.chooser.read(cx).away() && from.is_none_or(|from| from.session.computer.is_none());
        let wish = self.wish.as_mut().map(|wished| {
            (wished.was, wished.saving) = (text.clone(), Task::ready(()));
            wished.wish.clone()
        });
        let wished = wish.is_some();
        if !wished {
            // Not in the drafts while it starts, or a window that is closed and opened again would offer it a second time.
            shared.drafts().write(DRAFT, String::new());
            shared.save_drafts(cx);
        }
        shared.wishes.update(cx, |list, cx| {
            list.starts = wish.as_ref().map(|wish| wish.id.clone());
            cx.notify();
        });
        cx.spawn_in(window, async move |this, cx| {
            let (backend, task, names) = (shared.backend.clone(), text.clone(), named.clone());
            let (started, list) = cx
                .background_spawn(async move {
                    let text = match whole(&task, &names, |id| backend.mention(id, here)) {
                        Ok(text) => text,
                        Err(why) => return (Err(why), None),
                    };
                    // New words are safe also when the start fails, and the wish goes only once its session runs.
                    let keep = |wish: &Wish| {
                        backend.hold_wish(&wish.id, true);
                        backend.keep_wish(&wish.id, &wish.session, &wish.project, &text).ok()
                    };
                    let kept = wish.as_ref().and_then(keep);
                    let started = begin(&backend, &text);
                    let gone =
                        wish.as_ref().filter(|_| runs(&started)).and_then(|wish| backend.drop_wish(&wish.id).ok());
                    wish.iter().for_each(|wish| backend.hold_wish(&wish.id, false));
                    (started, gone.or(kept))
                })
                .await;
            let runs = runs(&started);
            shared.wishes.update(cx, |all, cx| {
                all.starts = None;
                list.into_iter().for_each(|list| all.take(list, cx));
                cx.notify();
            });
            if runs {
                let mut drafts = shared.drafts();
                // Its page shows it from the first moment.
                started.iter().for_each(|id| drafts.began(id, text.clone(), named.clone(), now()));
            } else if !wished {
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
                        this.within = None;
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
        self.wish = None;
        self.fill(window, cx);
        if let Some((project, on, wish)) = self.within.take() {
            self.begin_in(project, on, wish, window, cx);
        }
        cx.notify();
    }

    pub(super) fn known(&self, cx: &App) -> Option<String> {
        let agent = words::agent(self.with(cx)).unwrap_or_default();
        let next = self.next().unwrap_or_default();
        match &self.stage {
            Stage::Writing => self.chooser.read(cx).note().map(String::from).or_else(|| self.obstacle(cx)),
            Stage::Starting => {
                let there = match &self.from.now {
                    Some(from) => from.session.computer.clone(),
                    None => self.at(cx).filter(|c| c.id != HERE).map(|c| c.name.clone()),
                };
                let there = there.map(|name| format!(" on {name}")).unwrap_or_default();
                Some(format!("Starting {agent}{there}. This can take half a minute.{next}"))
            }
            Stage::Started(_) => Some(format!(
                "{agent} started. Its session {}.{next}",
                if next.is_empty() { "opens in a moment" } else { "comes to the board" }
            )),
        }
    }
}
