use super::Shell;
use crate::theme;
use crate::ui::Shared;
use crate::ui::aside;
use crate::ui::composer::other::go_on;
use crate::ui::folder;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::session_menu::{self, Asked, What, all_of};
use crate::ui::settings::Page;
use crate::ui::sidebar::Go;
use crate::ui::{OpenSession, now};
use agentmind_desktop::app::{App as Backend, Login, Reply, hide, shown_path};
use agentmind_desktop::export;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::kept::project_pin;
use agentmind_desktop::task::Source;
use agentmind_desktop::words;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const WORKTREE: &str = "worktree";

impl Shell {
    /// With the words of a wish, or the ones that the person left there.
    pub(super) fn begin_in(
        &mut self,
        project: &str,
        wish: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Where its latest session is, but on this device if there is one.
        let mut of = self.sessions.iter().filter(|s| s.own_project() == project).map(|s| s.computer.clone());
        let first = of.next().flatten();
        let on = first.filter(|_| of.all(|computer| computer.is_some()));
        self.task.update(cx, |task, cx| task.begin_in(project.into(), on, wish, window, cx));
        self.go(Go::Task, window, cx);
    }

    pub(super) fn asked(&mut self, Asked { id, what, at }: &Asked, window: &mut Window, cx: &mut Context<Self>) {
        if *what == What::ArchiveDone {
            let lead = self.sessions.iter().find(|s| s.id == *id).map(|s| s.title.clone()).unwrap_or_default();
            let done = session_menu::done_of(id, &self.shared);
            return self.archive_these(done, format!("Done below {}", hide(&lead)), window, cx);
        }
        if let Some(project) = id.strip_prefix(&project_pin("")) {
            if *what == What::NewTask {
                return self.begin_in(project, None, window, cx);
            }
            match what {
                What::ArchiveAll => return self.archive_all(project, window, cx),
                What::DeleteAll => return self.delete_all(project, window, cx),
                What::ExpandAll => self.shared.kept().folded.clear(),
                What::CollapseAll => {
                    self.shared.kept().folded.extend(self.listed.iter().map(|s| s.project.clone()));
                }
                _ => self.shared.kept().pin(id),
            }
            return self.sort(true, window, cx);
        }
        let Some(Ok(overview)) = &self.overview else { return };
        let Some(session) = overview.sessions.iter().chain(&overview.apart).find(|s| s.is(id)).cloned() else { return };
        // The page can show an earlier session of the chat.
        let id = &session.id;
        match what {
            What::Rename => return self.rename(session, window, cx),
            What::Export => {
                let named = self.sessions.iter().find(|s| s.id == *id).cloned().unwrap_or(session);
                return export(self.shared.backend.clone(), named, window, cx);
            }
            What::Move => return self.move_to(session, at.as_deref(), true, window, cx),
            What::BringBack => return self.bring_back(session, window, cx),
            What::Remove => return self.remove_worktree(session, window, cx),
            What::Restore => {
                let (backend, id) = (self.shared.backend.clone(), id.clone());
                let work = move || backend.restore_worktree(&id).map(|_| String::new());
                let says = ["Restoring the worktree", "Worktree restored", "The worktree was not restored"];
                return report(work, says, self.changed.clone(), window, cx);
            }
            What::Delete => return self.delete(session, window, cx),
            What::Lead => return self.lead(session, window, cx),
            What::AskStarts => {
                let id = session.id.clone();
                let work = move |backend: &Backend| backend.ask_before_starts(&id);
                return self.set_lead(work, "It asks you before it starts a session", window, cx);
            }
            What::Happened => {
                self.open_settings(Page::Diagnostics, window, cx);
                let settings = self.settings.iter();
                return settings.for_each(|settings| settings.update(cx, |settings, cx| settings.happened(id, cx)));
            }
            What::SendAgain => {
                let backend = self.shared.backend.clone();
                let ids: Vec<String> = std::iter::once(id).chain(&session.earlier).cloned().collect();
                let sending = cx.background_spawn(async move { backend.send_last_again(&ids) });
                let changed = self.changed.clone();
                return window
                    .spawn(cx, async move |cx| {
                        let sent = sending.await;
                        let _ = changed.try_send(());
                        let _ = cx.update(|window, cx| {
                            if let Err(why) = sent {
                                Toast::new("again", Tone::Bad, "It was not sent again")
                                    .about(words::plainly(&why))
                                    .show(window, cx);
                            }
                        });
                    })
                    .detach();
            }
            What::Come => return self.come(session, window, cx),
            What::LetGo => return self.let_go(session, window, cx),
            What::Fork => {
                let Some(named) = self.sessions.iter().find(|s| s.id == *id).cloned() else { return };
                let from = Some(Source { session: named, at: at.clone() });
                self.task.update(cx, |task, cx| task.go_on_from(from, window, cx));
                return self.new_task(window, cx);
            }
            What::OtherAccount => return self.other_account(session, at.clone(), window, cx),
            What::SwitchAccount => {
                self.open(OpenSession { id: id.clone(), hit: None }, window, cx);
                let page = self.session.as_ref().map(|page| page.read(cx).composer().clone());
                page.into_iter().for_each(|page| page.update(cx, |page, cx| page.switch_to(at.clone(), cx)));
                return;
            }
            What::Mark => self.shared.kept().mark(&session),
            What::Pin => self.shared.kept().pin(id),
            What::NewTask
            | What::ExpandAll
            | What::CollapseAll
            | What::ArchiveAll
            | What::DeleteAll
            | What::ArchiveDone => {
                return;
            }
            What::Archive => self.shared.change_marks(|kept| kept.archive(&session, now())),
        }
        self.sort(true, window, cx);
        let gone = self.shared.kept().archived.contains_key(id);
        if *what == What::Archive {
            self.archived(id, gone, window, cx);
        }
        if gone {
            self.close_all(&[session], window, cx);
        }
        cx.notify();
    }

    fn close_all(&mut self, sessions: &[Arc<Session>], window: &mut Window, cx: &mut Context<Self>) {
        let ids = with_earlier(sessions);
        self.drop_tabs(&ids, cx);
        if self.session.as_ref().is_some_and(|open| ids.contains(&open.read(cx).session().id)) {
            if self.writing { self.leave(window, cx) } else { self.show_board(self.project.clone(), window, cx) }
        }
    }

    fn come(&self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id, changed) = (self.shared.backend.clone(), session.id.clone(), self.changed.clone());
        let asking = cx.background_spawn(async move { backend.continue_here(&id, None) });
        let told = async move |cx: &mut AsyncWindowContext| {
            let toast = match asking.await {
                Ok(()) => Toast::new("come", Tone::Good, words::close_there(&session)),
                Err(why) => Toast::new("come", Tone::Bad, "It cannot go on here").about(words::plainly(&why)),
            };
            let _ = changed.try_send(());
            let _ = cx.update(|window, cx| toast.show(window, cx));
        };
        window.spawn(cx, told).detach();
    }

    /// Ends nothing that still works without a yes.
    fn let_go(&self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let (shared, changed) = (self.shared.clone(), self.changed.clone());
        if !session.works() && session.agents_working == 0 && session.behind.is_empty() {
            let letting = let_go_now(&shared, session, false, changed, window, cx);
            let told = async move |cx: &mut AsyncWindowContext| {
                let Err(why) = letting.await else { return };
                let toast = Toast::new("let-go", Tone::Bad, "It was not let go").about(words::plainly(&why));
                let _ = cx.update(|window, cx| toast.show(window, cx));
            };
            return window.spawn(cx, told).detach();
        }
        let about = words::letting_go(&session);
        parts::asking("Let go of this session?", about, "Let go of session").open(window, cx, move |window, cx| {
            let_go_now(&shared, session.clone(), true, changed.clone(), window, cx)
        });
    }

    /// Another account gets the conversation, so the person says yes first.
    fn other_account(
        &mut self,
        session: Arc<Session>,
        account: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its own one again: that gets a quote of it, and has the conversation already.
        if let Some(own) = session.account.clone().filter(|own| own.id == account) {
            return self.go_on_as(&session, own, window, cx);
        }
        let Some(login) =
            self.shared.other_accounts(&session).into_iter().map(|other| other.login).find(|login| login.id == account)
        else {
            return;
        };
        let (backend, to, id) = (self.shared.backend.clone(), login.id.clone(), session.id.clone());
        let agent = session.agent;
        let asked = cx.background_spawn(async move {
            let (whole, lacks) = backend.moving(&id, agent?, to.as_deref()).ok()?;
            Some((whole, agent.filter(|_| lacks)))
        });
        cx.spawn_in(window, async move |this, cx| {
            // Its device says why not once it is asked to do it.
            let (whole, lacks) = asked.await.unwrap_or((true, None));
            let _ = cx.update(|window, cx| {
                let mut about = words::other_account(&login.full(), whole);
                if let Some(agent) = lacks {
                    about = format!("{about} {}", words::no_instructions(agent));
                }
                let asks = words::go_on_as(&login) + "?";
                parts::asking(asks, about, "Continue").open(window, cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.go_on_as(&session, login.clone(), window, cx));
                    Task::ready(Ok(()))
                });
            });
        })
        .detach();
    }

    fn go_on_as(&mut self, session: &Arc<Session>, login: Login, window: &mut Window, cx: &mut Context<Self>) {
        // One that starts already shows it on the page.
        let Some(agent) = session.agent.filter(|_| self.shared.drafts().starting(&session.id).is_none()) else {
            return;
        };
        let another = self.shared.drafts().as_account(&session.id, agent, login.id);
        let page = self.tab_of(&session.id, cx).map(|tab| tab.read(cx).composer().clone());
        let words = "Continue".to_string();
        if let Some(page) = page.as_ref().filter(|page| page.read(cx).seen) {
            return page.update(cx, |page, cx| page.begin(another, words, Vec::new(), window, cx));
        }
        let key = SharedString::from(format!("account {}", session.id));
        Toast::new(key.clone(), Tone::Busy, format!("Starting with {}", login.name)).show(window, cx);
        let page = page.map_or_else(WeakEntity::new_invalid, |page| page.downgrade());
        let going = go_on(&self.shared, session.clone(), another, (words, Vec::new()), page, window, cx);
        self.show_turns(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let went = going.await;
            let _ = this.update_in(cx, |this, window, cx| this.show_turns(window, cx));
            let toast = match went {
                Ok(()) => Toast::new(key, Tone::Good, format!("{} goes on with it", login.name)),
                Err(why) => Toast::new(key, Tone::Bad, format!("{} did not start", login.name)).about(why),
            };
            let _ = cx.update(|window, cx| toast.show(window, cx));
        })
        .detach();
    }

    /// No agent gets here: only a click gives the role, and only after this question.
    fn lead(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        if session.lead.is_some() {
            let work = move |backend: &Backend| backend.end_lead(&session.id);
            return self.set_lead(work, "It is no control room any more", window, cx);
        }
        let (all, frees) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        let (chosen, changed) = ((all.clone(), frees.clone()), self.changed.clone());
        let choices = move |_: &App| {
            let choose = |id: &'static str, words: &'static str, on: &Rc<Cell<bool>>| {
                let (now, on) = (on.get(), on.clone());
                let switch = Switch::new(id).accessibility_label(words).checked(now).on_click(move |now, window, _| {
                    on.set(*now);
                    window.refresh();
                });
                h_flex().w_full().gap(theme::NEAR).child(div().flex_1().min_w_0().child(words)).child(switch)
            };
            v_flex()
                .w_full()
                .gap(theme::NEAR)
                .text_size(theme::BODY)
                .child(choose("leads-all", "In all projects, not only in its own", &all))
                .child(choose("leads-free", "It may turn on modes without checks", &frees))
                .into_any_element()
        };
        let backend = self.shared.backend.clone();
        parts::asking("Make this the control room?", words::ABOUT_LEADS, "Make control room").body(choices).open(
            window,
            cx,
            move |window, cx| {
                let (backend, id, all, frees) = (backend.clone(), session.id.clone(), chosen.0.get(), chosen.1.get());
                let work = move || backend.make_lead(&id, all, frees).map(|()| String::new());
                agreed(work, "It is the control room now", changed.clone(), window, cx)
            },
        );
    }

    fn set_lead(
        &self,
        work: impl FnOnce(&Backend) -> Reply<()> + Send + 'static,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.shared.backend.clone();
        let says = ["One moment", done, "That did not work"];
        report(move || work(&backend).map(|()| String::new()), says, self.changed.clone(), window, cx);
    }

    fn archived(&self, id: &str, gone: bool, window: &mut Window, cx: &mut Context<Self>) {
        let key = SharedString::from(format!("archived {id}"));
        if !gone {
            return Toast::close(&key, window, cx);
        }
        let title = self.sessions.iter().find(|s| s.id == id).map_or(String::new(), |s| s.title.clone());
        let (this, asked) = (cx.weak_entity(), Asked { id: id.into(), what: What::Archive, at: None });
        let undo = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                // It comes back by itself when its agent works again.
                let still = this.shared.kept().archived.contains_key(&asked.id);
                if still {
                    this.asked(&asked, window, cx);
                }
            });
        };
        Toast::new(key, Tone::Good, "Archived").about(title).act("Undo", undo).show(window, cx);
    }

    /// `session` is as its agent has it. Undo moves it back and says nothing.
    fn move_to(
        &mut self,
        session: Arc<Session>,
        to: Option<&str>,
        tell: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(to) = to else { return };
        let was = self.shared.kept().projects.get(&session.id).cloned().unwrap_or_else(|| session.project.clone());
        if was == to {
            return;
        }
        self.shared.change_marks(|kept| kept.move_to(&session, to));
        self.sort(true, window, cx);
        if !tell {
            return;
        }
        let title = self.sessions.iter().find(|s| s.id == session.id).map_or(String::new(), |s| s.title.clone());
        let (this, key) = (cx.weak_entity(), format!("moved {}", session.id));
        let undo = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.move_to(session.clone(), Some(&was), false, window, cx));
        };
        let says = format!("Moved to {}", words::project(to));
        Toast::new(key, Tone::Good, says).about(title).act("Undo", undo).show(window, cx);
        cx.notify();
    }

    /// `session` has the title that its agent gave it.
    fn rename(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.sessions.iter().find(|s| s.id == session.id).map_or(String::new(), |s| s.title.clone());
        let this = cx.weak_entity();
        let about = "On every connected device. Without a name, it has the title from its agent.";
        let names = (now, session.title.clone().into());
        parts::ask_for_name("Rename session", about, names, window, cx, move |name, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.shared.change_marks(|kept| kept.rename(&session, &name));
                this.sort(true, window, cx);
                cx.notify();
            });
        });
    }

    fn delete(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let wishes = self.shared.wishes.read(cx).of(&session).len();
        let about = words::deleting(&session, self.shared.backend.computers().len() > 1, wishes);
        let this = cx.weak_entity();
        parts::asking_to_lose("Delete this session?", about, "Delete session").open(window, cx, move |window, cx| {
            this.update(cx, |this, cx| this.delete_now(std::slice::from_ref(&session), window, cx))
                .unwrap_or_else(|_| Task::ready(Ok(())))
        });
    }

    fn delete_all(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = all_of(What::DeleteAll, project, &self.shared);
        let left = self.listed.iter().filter(|s| s.project == project).count().saturating_sub(sessions.len());
        let list = self.shared.wishes.read(cx);
        let wishes = sessions.iter().map(|session| list.of(session).len()).sum();
        let moved = sessions.iter().filter(|s| s.moved_from.is_some()).count();
        let mut there: Vec<_> = sessions.iter().filter_map(|s| words::computer(s)).collect();
        there.sort_unstable();
        there.dedup();
        let about =
            words::deleting_all(project, left, moved, &there, self.shared.backend.computers().len() > 1, wishes);
        let verb = format!("Delete {}", words::count(sessions.len(), "session"));
        let this = cx.weak_entity();
        parts::asking_to_lose(format!("{verb}?"), about, verb).open(window, cx, move |window, cx| {
            this.update(cx, |this, cx| this.delete_now(&sessions, window, cx)).unwrap_or_else(|_| Task::ready(Ok(())))
        });
    }

    fn archive_all(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sessions = all_of(What::ArchiveAll, project, &self.shared);
        self.archive_these(sessions, words::project(project).to_string(), window, cx);
    }

    fn archive_these(
        &mut self,
        sessions: Vec<Arc<Session>>,
        about: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<String> = sessions.iter().map(|s| s.id.clone()).collect();
        let pinned = self.shared.kept().pinned.clone();
        self.shared.change_marks(|kept| sessions.iter().for_each(|session| kept.archive(session, now())));
        self.sort(true, window, cx);
        self.close_all(&sessions, window, cx);
        let title = format!("{} archived", words::count(ids.len(), "session"));
        let this = cx.weak_entity();
        let undo = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.shared.change_marks(|kept| {
                    kept.archived.retain(|id, _| !ids.contains(id));
                    kept.pinned.extend(pinned.iter().filter(|pin| ids.contains(pin)).cloned());
                });
                this.sort(true, window, cx);
            });
        };
        Toast::new("archived all", Tone::Good, title).about(about).act("Undo", undo).show(window, cx);
        cx.notify();
    }

    /// The rows are gone from the page then, which says enough.
    fn delete_now(
        &mut self,
        sessions: &[Arc<Session>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Reply<()>> {
        let ids = with_earlier(sessions);
        let (backend, all) = (self.shared.backend.clone(), ids.clone());
        let deleting = cx.background_spawn(async move { backend.delete(&all) });
        cx.spawn_in(window, async move |this, cx| {
            deleting.await?;
            let _ = this.update_in(cx, |this, window, cx| this.gone(&ids, window, cx));
            Ok(())
        })
    }

    /// After Delete, and after Remove in Settings > Import.
    pub(super) fn gone(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        ids.iter().for_each(|id| self.shared.end_terminals(id, cx));
        self.shared.kept().forget(ids);
        self.shared.drafts().drop_all(ids);
        aside::forget(ids, cx);
        self.shared.save_kept(cx);
        self.shared.save_drafts(cx);
        self.drop_tabs(ids, cx);
        if self.session.as_ref().is_some_and(|open| ids.contains(&open.read(cx).session().id)) {
            match self.writing || self.settings.is_some() {
                true => self.session = None,
                false => self.show_board(self.project.clone(), window, cx),
            }
        }
        self.refresh();
    }

    fn bring_back(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = session.worktree.as_ref().and_then(|tree| tree.main.as_ref()) else { return };
        let (backend, name) = (self.shared.backend.clone(), shown_path(&main.to_string_lossy()));
        let changed = self.changed.clone();
        let about = format!(
            "All work of this worktree goes into {name}, where you can look at it and commit it. If you changed the same places there, nothing happens."
        );
        parts::asking("Bring this work back?", about, "Bring work back").open(window, cx, move |window, cx| {
            let (backend, id, name) = (backend.clone(), session.id.clone(), name.clone());
            let work = move || {
                backend.bring_back(&id).map(|files| format!("{} changed in {name}.", words::count(files, "file")))
            };
            agreed(work, "Work brought back", changed.clone(), window, cx)
        });
    }

    /// First looks at what would be lost, and removes only that.
    fn remove_worktree(&mut self, session: Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), session.id.clone());
        let looking = cx.background_spawn(async move { backend.left(&id) });
        cx.spawn_in(window, async move |this, cx| {
            let left = looking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let left = match left {
                    Ok(left) => left,
                    Err(why) => {
                        return Toast::new(WORKTREE, Tone::Bad, "The worktree was not removed")
                            .about(why)
                            .show(window, cx);
                    }
                };
                let (shared, changed) = (this.shared.clone(), this.changed.clone());
                let about = words::removing(&left);
                parts::asking_to_lose("Remove this worktree?", about, "Remove worktree").open(
                    window,
                    cx,
                    move |window, cx| {
                        let (backend, id, left) = (shared.backend.clone(), session.id.clone(), left.clone());
                        // Windows removes no folder that a program is in.
                        shared.end_terminals(&id, cx);
                        let work =
                            move || backend.remove_worktree(&id, &left).map(|_| "Its session is still here.".into());
                        agreed(work, "Worktree removed", changed.clone(), window, cx)
                    },
                );
            });
        })
        .detach();
    }
}

/// `session` has the title that it has here.
fn export(backend: Arc<Backend>, session: Arc<Session>, window: &mut Window, cx: &mut App) {
    let failed = |why: String| Toast::new("export", Tone::Bad, "The conversation was not exported").about(why);
    let told = async move |cx: &mut AsyncWindowContext| {
        let start = cx.background_spawn(async { folder::downloads() }).await;
        let name = format!("{}.md", folder::plain_name(&session.title, "Session"));
        let Ok(chosen) = cx.update(|_, cx| cx.prompt_for_new_path(&start, Some(&name))) else { return };
        let path = match chosen.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(_)) => {
                let _ = cx.update(|window, cx| failed("The file dialog did not open.".into()).show(window, cx));
                return;
            }
            _ => return,
        };
        let _ = cx.update(|window, cx| {
            Toast::new("export", Tone::Busy, "Exporting the conversation").show(window, cx);
        });
        let file = path.clone();
        let written = cx.background_spawn(async move {
            std::fs::write(file, export::read(&backend, &session)?).map_err(|e| e.to_string())
        });
        let toast = match written.await {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                // Windows finds nothing by a path with `/` in it.
                let path: PathBuf = path.components().collect();
                Toast::new("export", Tone::Good, "Conversation exported")
                    .about(name)
                    .act("Show", move |_, cx| cx.reveal_path(&path))
            }
            Err(why) => failed(words::plainly(&why)),
        };
        let _ = cx.update(|window, cx| toast.show(window, cx));
    };
    window.spawn(cx, told).detach();
}

fn let_go_now(
    shared: &Shared,
    session: Arc<Session>,
    sure: bool,
    changed: async_channel::Sender<()>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Reply<()>> {
    let (backend, id) = (shared.backend.clone(), session.id.clone());
    let letting = cx.background_spawn(async move { backend.let_go(&id, sure) });
    let backend = shared.backend.clone();
    let told = async move |cx: &mut AsyncWindowContext| {
        let done = letting.await;
        let _ = changed.try_send(());
        done?;
        let _ = cx.update(|window, cx| {
            let toast = Toast::new("let-go", Tone::Good, "Free to open elsewhere");
            // Only that app has a documented way to open one session.
            let app = session.agent == Some(Agent::Claude) && session.computer.is_none();
            let open = move |window: &mut Window, cx: &mut App| open_in_claude(&backend, &session.id, window, cx);
            if app { toast.act("Open in Claude", open) } else { toast }.show(window, cx);
        });
        Ok(())
    };
    window.spawn(cx, told)
}

fn open_in_claude(backend: &Arc<Backend>, id: &str, window: &mut Window, cx: &mut App) {
    let (backend, id) = (backend.clone(), id.to_string());
    let opening = cx.background_spawn(async move { backend.open_in_app(&id) });
    let told = async move |cx: &mut AsyncWindowContext| {
        let Err(why) = opening.await else { return };
        let toast = Toast::new("let-go", Tone::Bad, "Claude did not open it").about(words::plainly(&why));
        let _ = cx.update(|window, cx| toast.show(window, cx));
    };
    window.spawn(cx, told).detach();
}

/// After a yes. The question shows that it runs and why it failed, so only a good end has a toast.
fn agreed(
    work: impl FnOnce() -> Reply<String> + Send + 'static,
    good: &'static str,
    changed: async_channel::Sender<()>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Reply<()>> {
    let working = cx.background_spawn(async move { work() });
    let told = async move |cx: &mut AsyncWindowContext| {
        let done = working.await;
        let _ = changed.try_send(());
        let toast = Toast::new(WORKTREE, Tone::Good, good).about(done?);
        let _ = cx.update(|window, cx| toast.show(window, cx));
        Ok(())
    };
    window.spawn(cx, told)
}

/// One toast says that it runs, and then how it ended. A word in `changed` has the sessions read again.
fn report(
    work: impl FnOnce() -> Reply<String> + Send + 'static,
    [runs, good, bad]: [&'static str; 3],
    changed: async_channel::Sender<()>,
    window: &mut Window,
    cx: &mut App,
) {
    Toast::new(WORKTREE, Tone::Busy, runs).show(window, cx);
    let working = cx.background_spawn(async move { work() });
    let told = async move |cx: &mut AsyncWindowContext| {
        let toast = match working.await {
            Ok(words) => Toast::new(WORKTREE, Tone::Good, good).about(words),
            Err(why) => Toast::new(WORKTREE, Tone::Bad, bad).about(why),
        };
        let _ = changed.try_send(());
        let _ = cx.update(|window, cx| toast.show(window, cx));
    };
    window.spawn(cx, told).detach();
}

/// A page can show an earlier session of a chat.
fn with_earlier(sessions: &[Arc<Session>]) -> Vec<String> {
    sessions.iter().flat_map(|s| std::iter::once(&s.id).chain(&s.earlier)).cloned().collect()
}
