//! Where the task works: the folders and branches of the chosen computer.

use super::{Branches, DRAFT, NewTask, OPEN, SAME, WORKTREE};
use crate::ui::picker::Choice;
use agentmind_desktop::app::{HERE, Reply};
use agentmind_desktop::graph::{Folder, Session};
use agentmind_desktop::task::{self, ALONE, NO_PROJECT};
use agentmind_desktop::words;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

impl NewTask {
    pub(super) fn read_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(computer) = self.computer.read(cx).chosen(cx).cloned() else { return };
        self.agent.update(cx, |agent, cx| agent.aim(computer.clone(), cx));
        let backend = self.shared.backend.clone();
        // This drops an earlier reading, which may be of another computer.
        self.reading = cx.spawn_in(window, async move |this, cx| {
            let asked = computer.clone();
            let folders = cx.background_spawn(async move { backend.folders(&asked) }).await;
            let _ = this.update(cx, |this, cx| {
                let folders = if computer == HERE {
                    folders.map(|all| task::or_none(task::with_opened(all, &this.opened)))
                } else {
                    folders
                };
                if this.folders.as_ref() == Some(&folders) {
                    return this.read_branches(cx);
                }
                this.offer(&computer, folders, cx);
                cx.notify();
            });
        });
    }

    /// Fills the menu of projects. The choice stays, or it is the last one.
    pub(super) fn offer(&mut self, computer: &str, folders: Reply<Vec<Folder>>, cx: &mut Context<Self>) {
        let found = folders.as_deref().unwrap_or_default();
        // The folder of a task without a project, which another agent goes on in, has only its own name.
        let name = |f: &Folder| match Path::new(&f.path).file_name() {
            Some(own) if f.project == NO_PROJECT => own.to_string_lossy().into_owned(),
            _ => words::project(&f.project).to_string(),
        };
        let rows = found.iter().filter(|f| f.path != ALONE).map(|f| {
            let alone = found.iter().filter(|other| name(other) == name(f)).count() == 1;
            Choice {
                id: f.path.clone(),
                name: name(f).into(),
                note: (!alone).then(|| f.path.clone().into()),
                icon: Icon::new(IconName::Folder),
                disabled: false,
            }
        });
        let row = |id: &str, name: &'static str, icon| Choice {
            id: id.into(),
            name: name.into(),
            note: None,
            icon,
            disabled: false,
        };
        let first = [
            row(OPEN, "Open folder…", Icon::new(IconName::FolderOpen)),
            row(ALONE, words::project(NO_PROJECT), Icon::new(assets::IconName::FolderX)),
        ];
        let first = first.into_iter().filter(|_| computer == HERE && folders.is_ok());
        let rows = first.chain(rows).collect::<Vec<_>>();
        let kept = self.folder(cx).map(|f| (f.project.clone(), f.path.clone()));
        let last = kept.or_else(|| self.shared.last.borrow().folders.get(computer).cloned());
        let chosen = task::recall(found, last.as_ref()).map(|f| f.path.clone());
        self.project.update(cx, |menu, cx| menu.offer(rows, chosen, cx));
        self.folders = Some(folders);
        self.read_branches(cx);
    }

    /// Lets the person choose any folder of this computer, with the dialog of the system.
    pub(super) fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The row is no project, so the one before stays chosen meanwhile.
        if let Some(folders) = self.folders.clone() {
            self.offer(HERE, folders, cx);
        }
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        self.opening = cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = asked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(paths) => {
                        let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                            return this.focus(window, cx);
                        };
                        this.take_folder(&path, cx);
                        this.chose(window, cx);
                    }
                    Err(why) => this.told = Some(Err(format!("The dialog for a folder did not open. {why:#}"))),
                }
                cx.notify();
            });
        });
    }

    fn take_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        // Another computer can have been chosen while the dialog was open.
        let here = self.computer.read(cx).chosen(cx).is_some_and(|id| id == HERE);
        let Some(Ok(folders)) = self.folders.clone().filter(|_| here) else { return };
        let project = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        self.opened.push(Folder { project, path: path.to_string_lossy().into_owned() });
        let folders = task::with_opened(folders, &self.opened);
        let Some(folder) = folders.iter().find(|f| Path::new(&f.path) == path).cloned() else { return };
        self.shared.last.borrow_mut().folders.insert(HERE.into(), (folder.project, folder.path));
        // Not the one that was chosen before.
        self.project.update(cx, |menu, cx| menu.offer(Vec::new(), None, cx));
        self.offer(HERE, Ok(folders), cx);
    }

    /// Asks git which branches the chosen project has, when it is on this computer.
    pub(super) fn read_branches(&mut self, cx: &mut Context<Self>) {
        let folder = self
            .folder(cx)
            .filter(|f| f.path != ALONE && self.computer.read(cx).chosen(cx).is_some_and(|id| id == HERE))
            .map(|f| f.path.clone());
        let Some(folder) = folder else {
            (self.branches, self.looking) = (None, Task::ready(()));
            return;
        };
        let same = self.branches.as_ref().filter(|read| read.folder == folder);
        if same.is_some_and(|same| same.read.elapsed() < SAME) {
            return;
        }
        if same.is_none() {
            self.branches = None;
        }
        let backend = self.shared.backend.clone();
        self.looking = cx.spawn(async move |this, cx| {
            let asked = folder.clone();
            let found = cx.background_spawn(async move { backend.starts(&asked) }).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let again = this.branches.as_ref().is_some_and(|read| read.folder == folder);
                let kept = this.start.read(cx).chosen(cx).filter(|name| again && found.contains(name)).cloned();
                let row = |(ix, name): (usize, &String)| Choice {
                    id: name.clone(),
                    name: words::branch(name).into(),
                    note: (ix == 0).then(|| "checked out".into()),
                    icon: Icon::new(assets::IconName::GitBranch),
                    disabled: false,
                };
                let (rows, chosen) =
                    (found.iter().enumerate().map(row).collect(), kept.or_else(|| found.first().cloned()));
                this.start.update(cx, |menu, cx| menu.offer(rows, chosen, cx));
                this.branches = Some(Branches { folder, read: Instant::now(), names: found });
                cx.notify();
            });
        });
    }

    /// The session that this task becomes, as far as the right panel needs it. Without a folder when no project is chosen
    /// or when it is on another computer. None while the projects are read.
    pub fn becomes(&self, cx: &App) -> Option<Arc<Session>> {
        let blank = Session { id: DRAFT.into(), agent: self.with(cx), ..Session::default() };
        if let Some(task::Source { session, .. }) = &self.from.now {
            let (folder, account) = (session.folder.clone(), session.account.clone());
            return Some(Arc::new(Session { folder, account, ..blank }));
        }
        let computer = self.at(cx)?;
        if computer.id != HERE {
            return Some(Arc::new(Session { computer: Some(computer.name.clone()), ..blank }));
        }
        self.folders.as_ref()?.as_ref().ok()?;
        // The folder of a task without a project is made only when it starts.
        let folder = self.folder(cx).filter(|folder| folder.path != ALONE).map(|folder| PathBuf::from(&folder.path));
        Some(Arc::new(Session { folder, account: self.agent.read(cx).login(), ..blank }))
    }

    /// Whether it works in a new worktree, and not in the project's folder.
    pub fn apart(&self, cx: &App) -> bool {
        !self.forks() && self.starts_at(cx).is_some()
    }

    /// The branch that the task's own worktree begins on. None when it runs in the project's folder.
    pub(super) fn starts_at<'a>(&self, cx: &'a App) -> Option<&'a String> {
        let apart = self.place.read(cx).chosen(cx).is_some_and(|place| place == WORKTREE) && self.has_branches();
        self.start.read(cx).chosen(cx).filter(|_| apart)
    }

    pub(super) fn has_branches(&self) -> bool {
        self.branches.as_ref().is_some_and(|branches| !branches.names.is_empty())
    }

    pub(super) fn folder(&self, cx: &App) -> Option<&Folder> {
        let chosen = self.project.read(cx).chosen(cx)?;
        self.folders.as_ref()?.as_ref().ok()?.iter().find(|f| f.path == *chosen)
    }
}
