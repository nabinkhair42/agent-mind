use super::devices::outdated;
use super::work::{folder, shown_path};
use super::{App, HERE, Reply, text};
use crate::graph::{self, Folder};
use agentmind::alone::PROJECT;
use agentmind::secrets::clean as hide;
use agentmind::worktree;
use agentmind_changes as changes;
use agentmind_sync::{self as sync, Opened};
use std::path::Path;
use std::time::SystemTime;

impl App {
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

    /// For the list after `@`: paths relative to the folder, with `/`. `folder` is a path that `folders` gave for that
    /// computer. Not more than 50,000.
    pub fn files(&self, computer: &str, folder: &str) -> Reply<Vec<String>> {
        if computer == HERE {
            return changes::files(Path::new(folder)).map(showable).map_err(text);
        }
        self.newer(computer)?;
        self.team.ask(computer, async |team| team.files(computer, folder).await).map(showable)
    }

    /// Like `files`. A teammate's computer gives those that git does not ignore and that hold no keys.
    pub fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.opens_files(&computer)?;
                self.team
                    .ask(&computer, async |team| team.session_files(&computer, &there).await)
                    .map(showable)
                    .map_err(|why| self.only_mine(&computer, why))
            }
            None => self.files(HERE, &folder(&self.graph()?.main, session)?.to_string_lossy()),
        }
    }

    /// What `files` leaves out in a folder here, to show it to this person alone. A folder ends with a slash, and only of
    /// those in `open` it says what lies directly in them.
    pub fn ignored(&self, folder: &Path, open: &[String]) -> Reply<Vec<String>> {
        changes::ignored(folder, open).map(showable).map_err(text)
    }

    /// The same for a session elsewhere. Nothing for one of a teammate, and from an older AgentMind.
    pub fn session_ignored(&self, session: &str, open: &[String]) -> Reply<Vec<String>> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        if !self.team.one(&computer).is_some_and(|near| near.live.lists_ignored) {
            return Ok(Vec::new());
        }
        self.team.ask(&computer, async |team| team.ignored(&computer, &there, open).await).map(showable)
    }

    /// The path below the folder of the session that `path` means in the file `from`.
    pub fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.opens_files(&computer)?;
        self.team
            .ask(&computer, async |team| team.find_file(&computer, &there, from, path).await)
            .map_err(|why| self.only_mine(&computer, why))
    }

    fn opens_files(&self, computer: &str) -> Reply<()> {
        self.takes_files(computer).map_err(|why| self.team.one(computer).map_or(why, |near| outdated(&near.peer.name)))
    }

    /// `known` is the stamp of what is here already.
    pub fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.opens_files(&computer)?;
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
        let last = path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(&path);
        let name = name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| last.into());
        Folder { project: shown_path(name.trim()).chars().take(100).collect(), path }
    };
    live.folders.into_iter().zip(names).map(folder).collect()
}

/// They may come from another computer.
pub(super) fn showable(mut files: Vec<String>) -> Vec<String> {
    files.retain(|path| changes::is_inside(path) && changes::visible(path) == *path);
    // All at once, because the filter is slow for each of 50,000.
    if hide(&files.join("\n")) != files.join("\n") {
        files.retain(|path| hide(path) == *path);
    }
    files
}
