//! Folders and files, on this computer and on the person's other ones.

use super::work::folder;
use super::work::shown_path;
use super::{App, HERE, Reply, text};
use crate::graph::{self, Folder};
use agentmind::alone::PROJECT;
use agentmind::secrets::clean as hide;
use agentmind::worktree;
use agentmind_changes as changes;
use agentmind_sync::Opened;
use agentmind_sync::{self as sync};
use std::path::Path;
use std::time::SystemTime;

impl App {
    /// Where a new task can run on a computer.
    pub fn folders(&self, computer: &str) -> Reply<Vec<Folder>> {
        if computer == HERE {
            let mut folders = graph::folders(&self.graph()?.list().conn).map_err(text)?;
            for folder in &mut folders {
                // Agents worked only in worktrees of it, which are there for one piece of work.
                if let Some(main) = worktree::of(Path::new(&folder.path)).and_then(|tree| tree.main) {
                    folder.path = main.to_string_lossy().into_owned();
                }
            }
            return Ok(projects(folders));
        }
        let live = self.team.ask(computer, async |team| team.live(computer).await)?;
        Ok(projects(their_folders(live)))
    }

    /// The files in a project's folder on a computer, for the list after `@`: paths relative to it, with `/`. `folder` is
    /// a path that `folders` gave for that computer. Not more than 50,000.
    pub fn files(&self, computer: &str, folder: &str) -> Reply<Vec<String>> {
        if computer == HERE {
            return changes::files(Path::new(folder)).map(showable).map_err(text);
        }
        self.newer(computer)?;
        self.team.ask(computer, async |team| team.files(computer, folder).await).map(showable)
    }

    /// The files below the folder of a session, which can be on another computer. A teammate's gives those that git does not
    /// ignore and that hold no keys. Like `files`.
    pub fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.takes_files(&computer)?;
                self.team
                    .ask(&computer, async |team| team.session_files(&computer, &there).await)
                    .map(showable)
                    .map_err(|why| self.only_mine(&computer, why))
            }
            None => self.files(HERE, &folder(&self.graph()?.main, session)?.to_string_lossy()),
        }
    }

    /// What a text in the file `from` of a session on another computer names, as the path of a file below its folder.
    pub fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team
            .ask(&computer, async |team| team.find_file(&computer, &there, from, path).await)
            .map_err(|why| self.only_mine(&computer, why))
    }

    /// A file below the folder of a session on another computer. `known` is the stamp of what is here already.
    pub fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team
            .ask(&computer, async |team| team.open_file(&computer, &there, path, known).await)
            .map_err(|why| self.only_mine(&computer, why))
    }
}

/// The folder of a task without a project is only for that one.
fn projects(mut folders: Vec<Folder>) -> Vec<Folder> {
    folders.retain(|folder| folder.project != PROJECT);
    folders
}

pub(crate) fn there(folder: &str) -> Reply<&Path> {
    Some(Path::new(folder))
        .filter(|folder| folder.is_dir())
        .ok_or("That folder is no longer there. Choose another one.".into())
}

/// The names of the projects come from the other computer, so they are only shown, and never long.
pub(super) fn their_folders(live: sync::Live) -> Vec<Folder> {
    let known = live.projects.len() == live.folders.len();
    let names = live.projects.into_iter().filter(|_| known).map(Some).chain(std::iter::repeat(None));
    let folder = |(path, name): (String, Option<String>)| {
        let name: String = name.map(|name| shown_path(name.trim())).unwrap_or_default().chars().take(100).collect();
        let last = path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(&path);
        Folder { project: if name.is_empty() { last.to_string() } else { name }, path }
    };
    live.folders.into_iter().zip(names).map(folder).collect()
}

/// Names of files that stay in their folder and can be shown as they are. They may come from another computer.
pub(super) fn showable(mut files: Vec<String>) -> Vec<String> {
    files.retain(|path| changes::is_inside(path) && changes::visible(path) == *path);
    // All at once, because the filter is slow for each of 50,000.
    if hide(&files.join("\n")) != files.join("\n") {
        files.retain(|path| hide(path) == *path);
    }
    files
}
