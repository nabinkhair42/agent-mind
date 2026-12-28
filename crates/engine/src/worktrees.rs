//! Tasks in a worktree of their own. All of it is asked for by the person at this computer: the team has no way to it, and
//! `docs/adr/0008-worktrees.md` says what else it never does.

use crate::app::{App, Reply, folder, shown_path, text, there};
use crate::graph::{self, Agent, Removed, Worktree};
use agentmind::ingest::main_of_removed;
use agentmind::models::Choice;
use agentmind::secrets::clean;
use agentmind::store::Store;
use agentmind::worktree;
pub use agentmind_changes::worktrees::Left;
use agentmind_changes::worktrees::{self as git, OURS};
use agentmind_messaging::RUNNING;
use std::path::{Path, PathBuf};

/// Windows takes about 260 characters in a path, and the project's own files need most of them.
const NAME: usize = 40;

impl App {
    fn own_worktrees(&self) -> PathBuf {
        self.folders.data.join("worktrees")
    }

    /// Whether AgentMind made it: only then it lies in AgentMind's own folder.
    pub(crate) fn made(&self, root: &Path) -> bool {
        let real = |path: &Path| path.canonicalize().ok();
        real(root)
            .zip(real(&self.own_worktrees()))
            .is_some_and(|(root, own)| root.parent().and_then(Path::parent) == Some(&own))
    }

    /// The branches a task in a new worktree can begin on, as full names, the one that is checked out in `folder` first.
    /// Fails for a folder without git or without commits.
    pub fn starts(&self, folder: &str) -> Reply<Vec<String>> {
        git::starts(Path::new(folder)).map_err(text)
    }

    /// Starts a task on this computer in a new worktree, with a new branch that begins at `start`, one of `starts`. What is
    /// not committed on the branch that is checked out comes along.
    pub fn start_in_worktree(
        &self,
        agent: Agent,
        account: Option<&str>,
        project: &str,
        start: &str,
        task: &str,
        choice: &Choice,
    ) -> Reply<String> {
        there(project)?;
        let account = self.account(agent, account)?;
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let id: String = store.conn.query_row("SELECT lower(hex(randomblob(4)))", [], |r| r.get(0)).map_err(text)?;
        let repository = Path::new(project)
            .ancestors()
            .find(|folder| folder.join(".git").exists())
            .ok_or("This project has no git repository.")?;
        let main = worktree::of(repository).and_then(|tree| tree.main).unwrap_or_else(|| repository.into());
        let root = self.own_worktrees().join(&id).join(folder_name(&main));
        let place = git::make(Path::new(project), start, &root, &branch_name(task, &id)).map_err(text)?;
        let started = self
            .agents
            .start_in(&self.folders, agent, account.as_ref(), &place, task, choice)
            .map_err(|e| clean(&text(e)));
        if started.as_ref().is_err_and(|why| !why.contains(RUNNING)) {
            // When somebody has worked there after all, it stays.
            let _ = git::undo(&main, &root);
            let _ = root.parent().map(std::fs::remove_dir);
        }
        started
    }

    fn worktree(&self, session: &str) -> Reply<(Worktree, PathBuf)> {
        let tree = worktree::of(&folder(&self.graph()?.main, session)?)
            .ok_or("This session is not in a worktree any more.")?;
        let main = tree.main.clone().ok_or("This repository has no main checkout on this computer.")?;
        Ok((tree, main))
    }

    /// What the person should know before `remove_worktree`.
    pub fn left(&self, session: &str) -> Reply<Left> {
        let left = git::left(&self.worktree(session)?.0.root).map_err(text)?;
        Ok(Left { branch: left.branch.as_deref().map(shown_path), ..left })
    }

    /// Removes the worktree of a session that AgentMind made, after the person saw what `left` says and wants it so.
    pub fn remove_worktree(&self, session: &str, seen: &Left) -> Reply<()> {
        let (tree, main) = self.worktree(session)?;
        if !self.made(&tree.root) {
            return Err("AgentMind did not make this worktree, so it does not remove it.".into());
        }
        let sources = graph::sources(&self.graph()?.list().conn).map_err(text)?;
        let (silent, live) = (self.agents.keeper.silent(), self.agents.keeper.live());
        for (id, (agent, _)) in sources.iter().filter(|(_, (_, folder))| folder.starts_with(&tree.root)) {
            if live.contains_key(id) {
                return Err("An agent still has this worktree open. Close its session first.".into());
            }
            // Its agent was not asked yet, or had it open when it last answered.
            if silent.get(agent.name()).is_some_and(|last| last.as_ref().is_none_or(|last| last.contains_key(id))) {
                return Err(
                    "Its agent does not say yet whether it still has this worktree open. Try again in a moment.".into(),
                );
            }
        }
        let now = git::left(&tree.root).map_err(text)?;
        let seen =
            Left { branch: now.branch.filter(|name| seen.branch.as_ref() == Some(&shown_path(name))), ..seen.clone() };
        let branch = git::remove(&main, &tree.root, &seen).map_err(text)?;
        let _ = tree.root.parent().map(std::fs::remove_dir); // It held only this one.
        if let Err(e) = self.graph()?.store().set_meta(&note(&tree.root), branch.as_deref().unwrap_or_default()) {
            eprintln!("agentmind: the branch of a removed worktree was not noted: {e}");
        }
        Ok(())
    }

    /// Brings a worktree back that `remove_worktree` removed, with the branch that it had, when that is still there.
    pub fn restore_worktree(&self, session: &str) -> Reply<()> {
        const UNKNOWN: &str = "AgentMind removed no worktree of this session.";
        let folder = folder(&self.graph()?.main, session)?;
        let graph = self.graph()?;
        let (root, branch) = removed(&graph.store())
            .map_err(text)?
            .into_iter()
            .find(|(root, _)| folder.starts_with(root))
            .ok_or(UNKNOWN)?;
        let main = main_of_removed(&graph.store().conn, &root.to_string_lossy()).map_err(text)?.ok_or(UNKNOWN)?;
        git::restore(Path::new(&main), &root, &branch).map_err(text)
    }

    /// Brings all work of a session's worktree into the main checkout, not committed there, or changes nothing.
    /// Returns how many files it changed.
    pub fn bring_back(&self, session: &str) -> Reply<usize> {
        let (tree, main) = self.worktree(session)?;
        git::bring_back(&tree.root, &main).map_err(text)
    }
}

/// Where the graph has the branch of a worktree that was removed.
fn note(root: &Path) -> String {
    format!("{NOTE}{}", root.to_string_lossy())
}

const NOTE: &str = "removed:";

/// The worktrees that AgentMind removed, each with its branch, which is empty when that went too.
pub(crate) fn removed(store: &Store) -> rusqlite::Result<Vec<(PathBuf, String)>> {
    store
        .conn
        .prepare_cached("SELECT substr(key, length(?1) + 1), value FROM meta WHERE key GLOB ?1 || '?*'")?
        .query_map([NOTE], |r| Ok((r.get::<_, String>(0)?.into(), r.get(1)?)))?
        .collect()
}

/// What is left when a folder was in one of these and that did not come back.
pub(crate) fn left_of(removed: &[(PathBuf, String)], folder: &Path) -> Option<Removed> {
    let (_, branch) = removed.iter().find(|(root, _)| folder.starts_with(root) && !root.exists())?;
    Some(if branch.is_empty() { Removed::Nothing } else { Removed::Branch })
}

/// The folder has the name of the project, which exists on this system, so only its length can be a problem.
fn folder_name(main: &Path) -> String {
    let name: String = main.file_name().unwrap_or_default().to_string_lossy().chars().take(NAME).collect();
    let name = name.trim_end_matches(['.', ' ']); // Windows would leave them out.
    if name.is_empty() { "project".into() } else { name.into() }
}

/// Says what the task is, with nothing that git or a file system reads in its own way.
fn branch_name(task: &str, id: &str) -> String {
    // A tagged session stands in the text as a quote.
    let first = task.lines().find(|line| !line.trim().is_empty() && !line.starts_with('>')).unwrap_or_default();
    let clean = clean(first).to_lowercase();
    let words = clean.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let mut name = String::new();
    for word in words.take_while(|word| word.len() < NAME) {
        if name.len() + word.len() > NAME {
            break;
        }
        name = name + word + "-";
    }
    format!("{OURS}{name}{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_stays_until_its_agent_has_said_that_it_is_closed() {
        let dir = std::env::temp_dir().join(format!("agentmind-still-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folders = crate::Folders { data: dir.join("data"), ..Default::default() };
        let (tree, main) = (folders.data.join("worktrees/3f2a/shop"), dir.join("shop"));
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::create_dir_all(main.join(".git/worktrees/shop")).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/shop").display())).unwrap();
        std::fs::write(main.join(".git/worktrees/shop/HEAD"), "ref: refs/heads/fix\n").unwrap();
        // Never started, so it asks no agent and reaches nobody.
        let app = App::open_on(folders, std::sync::Arc::new(|_| unreachable!("no team"))).unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/none/a.jsonl', 0, 'a', ?1, '', 0)";
        app.graph().unwrap().store().conn.execute(sql, [tree.to_str().unwrap()]).unwrap();
        let seen = Left { files: 0, commits: 0, branch: None };
        let why = || app.remove_worktree("session:a", &seen).unwrap_err();
        assert!(why().contains("does not say yet"), "{}", why());
        app.agents.set_open("session:a", Default::default());
        assert!(why().contains("still has this worktree open"), "{}", why());
        app.agents.set_open("session:b", Default::default());
        assert!(why().starts_with("Git "), "only git has something against it: {}", why());
        assert!(tree.exists());
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_are_safe_on_every_system() {
        assert_eq!(
            branch_name("> session: x\n\nFix the *Login* page: ../../etc", "3f2a"),
            "agentmind/fix-the-login-page-etc-3f2a"
        );
        assert_eq!(branch_name("修复登录", "3f2a"), "agentmind/3f2a");
        assert_eq!(branch_name(&"word ".repeat(40), "3f2a").len(), OURS.len() + 40 + 4);
        assert_eq!(branch_name(&"x".repeat(400), "3f2a"), "agentmind/3f2a");
        assert!(!branch_name("Use password=zebrafish1 there", "3f2a").contains("zebrafish"));
        assert_eq!(folder_name(Path::new("/work/my shöp")), "my shöp");
        assert_eq!(folder_name(Path::new(&format!("/work/{}. x", "a".repeat(39)))), "a".repeat(39));
    }
}
