use super::devices::{cannot, outdated};
use super::work::{folder, shown_path};
use super::{App, HERE, Reply, text};
use crate::files::change::{self, Counted, Edit, Saved, Stamp};
use crate::graph::{self, Folder};
use agentmind::alone::PROJECT;
use agentmind::secrets::clean as hide;
use agentmind::worktree;
use agentmind_changes as changes;
use agentmind_sync::{self as sync, Opened};
use std::path::{Path, PathBuf};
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

    /// Like `files`, for a session on any device.
    pub fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.opens_files(&computer)?;
                self.team.ask(&computer, async |team| team.session_files(&computer, &there).await).map(showable)
            }
            None => self.files(HERE, &folder(&self.graph()?.main, session)?.to_string_lossy()),
        }
    }

    /// What `files` leaves out in a folder here, to show it to this person alone. A folder ends with a slash, and only of
    /// those in `open` it says what lies directly in them.
    pub fn ignored(&self, folder: &Path, open: &[String]) -> Reply<Vec<String>> {
        changes::ignored(folder, open).map(showable).map_err(text)
    }

    /// The same for a session elsewhere. Nothing from an older AgentMind.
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
        self.team.ask(&computer, async |team| team.find_file(&computer, &there, from, path).await)
    }

    fn opens_files(&self, computer: &str) -> Reply<()> {
        self.takes_files(computer).map_err(|why| self.team.one(computer).map_or(why, |near| outdated(&near.peer.name)))
    }

    /// `known` is the stamp of what is here already.
    pub fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.opens_files(&computer)?;
        self.team.ask(&computer, async |team| team.open_file(&computer, &there, path, known).await)
    }

    /// Never over anything. The folders on the way are made. Only after a click or a key of the person (ADR 0053), like
    /// those below it.
    pub fn make_file(&self, session: &str, path: &str) -> Reply<()> {
        match self.writing(session)? {
            Ok(folder) => change::make_file(&folder, path),
            Err(at) => self.team.ask(&at.0, async |team| team.make_file(&at.0, &at.1, path).await),
        }
    }

    pub fn make_folder(&self, session: &str, path: &str) -> Reply<()> {
        match self.writing(session)? {
            Ok(folder) => change::make_folder(&folder, path),
            Err(at) => self.team.ask(&at.0, async |team| team.make_folder(&at.0, &at.1, path).await),
        }
    }

    /// Rename and move, files and folders. Never over anything, except a change of upper and lower case alone.
    pub fn move_file(&self, session: &str, from: &str, to: &str) -> Reply<()> {
        match self.writing(session)? {
            Ok(folder) => change::move_file(&folder, from, to),
            Err(at) => self.team.ask(&at.0, async |team| team.move_file(&at.0, &at.1, from, to).await),
        }
    }

    /// Into the folder `into`, empty for that of the session, under the first name that is free: `name copy.ext`, then
    /// `name copy 2.ext`. Whole or not at all, and a folder with what is in it. Gives the path of the copy.
    pub fn copy_file(&self, session: &str, from: &str, into: &str) -> Reply<String> {
        self.copies_files(session)?;
        match self.writing(session)? {
            Ok(folder) => change::copy_file(&folder, from, into),
            Err(at) => self.team.ask(&at.0, async |team| team.copy_file(&at.0, &at.1, from, into).await),
        }
    }

    /// Into the trash of the system of the device that has the file, never deleted for good. Gives what that system calls
    /// the place it went to, for the note that says where it is.
    pub fn trash_file(&self, session: &str, path: &str) -> Reply<String> {
        match self.writing(session)? {
            Ok(folder) => change::trash(&folder, path).map(String::from),
            Err(at) => self.team.ask(&at.0, async |team| team.trash_file(&at.0, &at.1, path).await),
        }
    }

    /// Everything below that folder, what git ignores as well, for the question before it goes to the trash.
    /// `Counted::more` says that the counting stopped at `MOST_COUNTED`, so that `node_modules` costs nothing.
    pub fn count_files(&self, session: &str, path: &str) -> Reply<Counted> {
        match self.writing(session)? {
            Ok(folder) => change::count(&folder, path),
            Err(at) => self.team.ask(&at.0, async |team| team.count_files(&at.0, &at.1, path).await),
        }
    }

    /// The true text, without the filter for secrets, for the editor of this window alone: never store it, log it or send
    /// it anywhere else. On another device a file that can hold keys, or in which the filter covers something, is refused.
    pub fn edit_file(&self, session: &str, path: &str) -> Reply<Edit> {
        match self.writing(session)? {
            Ok(folder) => change::edit(&folder, path),
            Err(at) => self.team.ask(&at.0, async |team| team.edit_file(&at.0, &at.1, path).await),
        }
    }

    /// Whole or not at all. `stamp` is the one that `edit_file` gave: `Saved::Changed` says that the file is no longer
    /// that one and that nothing was written, and a second call with the stamp of now is the person's "Save mine".
    pub fn save_file(&self, session: &str, path: &str, text: &str, stamp: Stamp) -> Reply<Saved> {
        match self.writing(session)? {
            Ok(folder) => change::save(&folder, path, text, stamp),
            Err(at) => self.team.ask(&at.0, async |team| team.save_file(&at.0, &at.1, path, text, stamp).await),
        }
    }

    /// The folder of a session here, or the device that has it and the id of the session there, which does the writing
    /// itself after its own `check` (ADR 0045).
    fn writing(&self, session: &str) -> Reply<Result<PathBuf, (String, String)>> {
        let Some((computer, there)) = self.elsewhere(session)? else {
            return Ok(Ok(folder(&self.graph()?.main, session)?));
        };
        self.device_writes(&computer)?;
        Ok(Err((computer, there)))
    }

    /// Whether a file of that session can be written at all, so that a menu can dim its rows beforehand. It asks no other
    /// device: nothing for a session here, and one cached query over the table of devices for one elsewhere.
    pub fn writes_files(&self, session: &str) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, _)) => self.device_writes(&computer),
            None => Ok(()),
        }
    }

    /// The same for copying, which came later.
    pub fn copies_files(&self, session: &str) -> Reply<()> {
        match self.elsewhere(session)?.and_then(|(computer, _)| self.team.one(&computer)) {
            Some(near) if near.link.online() && !near.live.copies_files => Err(cannot(&near.peer.name)),
            _ => Ok(()),
        }
    }

    fn device_writes(&self, computer: &str) -> Reply<()> {
        match self.team.one(computer) {
            Some(near) if near.link.online() && !near.live.changes_files => Err(cannot(&near.peer.name)),
            _ => Ok(()),
        }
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
