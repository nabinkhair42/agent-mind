use super::{Ingester, Pass, Res};
use crate::alone;
use crate::error::Error;
use crate::models::Choice;
use crate::secrets::clean;
use crate::store::{Store, local_id, moved, put_edge, put_node};
use crate::worktree;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(crate) struct Project {
    /// The same on every computer when there is a git remote, otherwise unique to this one.
    pub id: String,
    pub label: String,
}

pub(super) const ASK_AGAIN: Duration = Duration::from_secs(60);

impl Ingester {
    /// Files are named by their place in their own repository, which can differ from the session's.
    pub(crate) fn edited(&mut self, tx: &Transaction, pass: &mut Pass, file: &str, at: &str) -> Res<()> {
        let cwd = tidy(&pass.src.cwd);
        let path = join(&cwd, file);
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let (project, name) = if let Some(root) = self.root(folder) {
            let name = path[root.len()..].trim_start_matches('/');
            // A removed worktree is found through the repository around it.
            let name = name.strip_prefix(".claude/worktrees/").and_then(|n| n.split_once('/')).map_or(name, |(_, n)| n);
            (self.project(tx, &root)?, name)
        } else if let Some(name) = path.strip_prefix(&cwd).and_then(|n| n.strip_prefix('/')) {
            (self.project(tx, &cwd)?, name)
        } else {
            (Project { id: local_id(tx, "")?, label: String::new() }, path.as_str())
        };
        let name = clean(name); // The id is made from it.
        // Two tasks without a project have nothing to do with each other, also when both write an index.html.
        let own = alone::of(Path::new(&path)).filter(|_| project.label == alone::PROJECT).and_then(Path::file_name);
        let own = own.map_or(String::new(), |own| format!("{}/", own.to_string_lossy()));
        let id = format!("file:{}:{own}{name}", project.id);
        put_node(tx, &id, "file", &name, "", at)?;
        Ok(pass.did(tx, "edited", &id, at)?)
    }

    /// Returns the node of the project. A session waits no longer than `GIT_SOON` for its git: until that tells the
    /// remote, the session stands under the folder's own project, from which `project` moves it.
    pub(crate) fn put_session(&mut self, tx: &Transaction, pass: &mut Pass, used: &Choice, at: &str) -> Res<String> {
        let project = match self.project(tx, &pass.src.cwd) {
            Err(Error::GitSilent) => own(tx, &self.place(tx, &tidy(&pass.src.cwd))?.1)?,
            Err(Error::GitLater) if self.waited() => own(tx, &self.place(tx, &tidy(&pass.src.cwd))?.1)?,
            project => project?,
        };
        let title = if pass.src.title.is_empty() { "Untitled session" } else { &pass.src.title };
        let (id, session) = (format!("project:{}", project.id), pass.session.clone());
        put_node(tx, &id, "project", &project.label, "", at)?;
        put_node(tx, &session, "session", title, &used.body(), at)?;
        pass.link(tx, &session, "in", &id, at)?;
        Ok(id)
    }

    /// None when the session began there.
    pub(super) fn moved_into(&mut self, cwd: &str, now: &str) -> Option<String> {
        let (from, to) = (self.root(&tidy(cwd))?, self.root(&tidy(now))?);
        let main = |root: &str| real(&main_folder(root));
        (from != to && to != main_folder(&to) && main(&from) == main(&to)).then_some(to)
    }

    /// Without a git remote the id belongs to this computer, so unrelated folders with one name stay apart.
    pub(crate) fn project(&mut self, tx: &Transaction, folder: &str) -> Res<Project> {
        let folder = tidy(folder);
        let (root, place) = self.place(tx, &folder)?;
        let known = self.projects.get(&place).cloned();
        let project = match known {
            Some((project, asked)) if root.is_none() || asked.elapsed() < ASK_AGAIN => project,
            known => {
                let remote = match root {
                    Some(root) => match (self.git(&root, &["remote", "get-url", "origin"], fresh()), known) {
                        (Err(_), Some((project, _))) => return Ok(project), // Git is silent, and the session goes on.
                        (answer, _) => answer?.1,
                    },
                    None => None,
                };
                let project = match remote.and_then(|url| normalize_remote(url.trim(), &ssh_hosts())) {
                    Some(name) => {
                        let project = Project { id: clean(&name), label: clean(&name) };
                        self.renamed(tx, &place, &project)?;
                        project
                    }
                    None if alone::of(Path::new(&place)).is_some() => {
                        Project { id: local_id(tx, alone::KEY)?, label: alone::PROJECT.into() }
                    }
                    None => own(tx, &place)?,
                };
                self.projects.insert(place.clone(), (project.clone(), Instant::now()));
                project
            }
        };
        // Before it had a repository or a remote, a folder had an id of its own, and no other folder ever has that one. An older
        // AgentMind also gave one to each way to write the folder of a repository.
        let root = self.root(&folder);
        let main = root.as_deref().map(main_folder);
        for folder in [&folder, &place].into_iter().chain(&root).chain(&main) {
            let mut own =
                tx.prepare_cached("SELECT 'project:' || value FROM meta WHERE key = 'folder:' || ?1 AND ?1 <> ''")?;
            if let Some(old) = own.query_row([folder], |r| r.get::<_, String>(0)).optional()? {
                move_sessions(tx, &old, &project, |_| Ok(true))?;
            }
        }
        Ok(project)
    }

    fn place(&mut self, tx: &Transaction, folder: &str) -> Res<(Option<String>, String)> {
        if let Some(root) = self.root(folder) {
            let main = main_folder(&root);
            let (worktree, main) = (main != root, real(&main));
            if worktree {
                let note = "INSERT INTO meta VALUES ('worktree:' || ?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value";
                tx.prepare_cached(note)?.execute([&root, &main])?;
            }
            return Ok((Some(root), main));
        }
        let main = main_of_removed(tx, folder)?;
        Ok((main.as_ref().and_then(|main| self.root(main)), main.unwrap_or(folder.into())))
    }

    /// Takes the sessions along when the remote of a checkout is another one than before. Another checkout can still
    /// have the old one, so only sessions that worked nowhere else move.
    fn renamed(&mut self, tx: &Transaction, place: &str, project: &Project) -> Res<()> {
        let before: Option<String> =
            tx.query_row("SELECT value FROM meta WHERE key = 'remote:' || ?1", [place], |r| r.get(0)).optional()?;
        if before.as_ref() == Some(&project.id) {
            return Ok(());
        }
        // Its folder was one without a project until now.
        let alone = alone::of(Path::new(place)).map(|_| local_id(tx, alone::KEY)).transpose()?;
        if let Some(before) = before.or(alone) {
            move_sessions(tx, &format!("project:{before}"), project, |session| {
                let mut cwds = tx.prepare_cached("SELECT cwd FROM source WHERE 'session:' || session = ?1")?;
                let cwds = cwds.query_map([session], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
                for cwd in &cwds {
                    if self.place(tx, &tidy(cwd))?.1 != place {
                        return Ok(false);
                    }
                }
                Ok(!cwds.is_empty())
            })?;
        }
        tx.execute("INSERT OR REPLACE INTO meta VALUES ('remote:' || ?1, ?2)", [place, &project.id])?;
        Ok(())
    }

    /// Looks once at every folder that only this computer knew by name, so that quiet sessions move too when it has a
    /// remote by now. Each folder is a step of its own, and what is left is found with the next start.
    pub fn move_quiet(&mut self, store: &mut Store) -> Res<()> {
        let folders = "SELECT substr(key, 8) FROM meta WHERE key GLOB 'folder:?*'
                         AND EXISTS (SELECT 1 FROM edge WHERE dst = 'project:' || value AND rel = 'in')";
        let folders =
            store.conn.prepare(folders)?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        for folder in folders {
            // Where git is silent, the others need not wait for it.
            let _ = self.when_git_answers(|me| {
                let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                me.project(&tx, &folder)?;
                Ok(tx.commit()?)
            });
        }
        Ok(())
    }

    /// The nearest folder with a `.git`, starting at `folder`, which may itself be gone.
    pub(super) fn root(&mut self, folder: &str) -> Option<String> {
        if let Some(root) = self.roots.get(folder).filter(|root| Path::new(root).join(".git").exists()) {
            return Some(root.clone());
        }
        let absolute = Path::new(folder).is_absolute();
        let root = Path::new(folder).ancestors().find(|a| absolute && a.join(".git").exists());
        let root = root.map(|r| r.to_string_lossy().into_owned())?;
        self.roots.insert(folder.to_string(), root.clone()); // Only what was found: an agent can make a repository any time.
        Some(root)
    }
}

fn own(tx: &Transaction, place: &str) -> Res<Project> {
    let name = place.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("unknown");
    Ok(Project { id: local_id(tx, place)?, label: clean(&format!("local/{name}")) })
}

/// For a remote that is asked again after `ASK_AGAIN`, in seconds since 1970.
fn fresh() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (now - ASK_AGAIN).as_secs() as i64
}

/// `project` is the same one as `old` by its present name.
fn move_sessions(tx: &Transaction, old: &str, project: &Project, mut wanted: impl FnMut(&str) -> Res<bool>) -> Res<()> {
    let new = format!("project:{}", project.id);
    if old == new {
        return Ok(());
    }
    let label: Option<String> =
        tx.prepare_cached("SELECT label FROM node WHERE id = ?1")?.query_row([old], |r| r.get(0)).optional()?;
    let mut sessions = tx.prepare_cached("SELECT src, at FROM edge WHERE dst = ?1 AND rel = 'in'")?;
    for (session, at) in sessions
        .query_map([old], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?
    {
        if wanted(&session)? {
            put_node(tx, &new, "project", &project.label, "", &at)?;
            put_edge(tx, &session, "in", &new, &at)?;
            tx.prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = 'in' AND dst = ?2")?
                .execute([&session, old])?;
            tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?
                .execute([old])?;
        }
    }
    Ok(label.map_or(Ok(()), |label| moved(tx, &label, &project.label))?)
}

/// As it was noted while the worktree was there. `folder` is in it.
pub fn main_of_removed(conn: &Connection, folder: &str) -> Res<Option<String>> {
    let folder = tidy(folder);
    let mut known = conn.prepare_cached("SELECT value FROM meta WHERE key = 'worktree:' || ?1")?;
    let mut above =
        Path::new(&folder).ancestors().filter_map(|folder| known.query_row([folder.to_str()?], |r| r.get(0)).ok());
    Ok(above.next())
}

pub(super) fn main_folder(root: &str) -> String {
    worktree::home(Path::new(root)).map_or(root.into(), |main| tidy(&main.to_string_lossy()))
}

/// Git writes the real path of the main checkout into a worktree, and a session can have come through a link, or on Windows
/// by a short name such as `RUNNER~1` or in other capitals.
pub fn real(folder: &str) -> String {
    let Ok(real) = Path::new(folder).canonicalize() else { return folder.into() };
    let real = real.to_string_lossy();
    match (real.strip_prefix(r"\\?\UNC\"), real.strip_prefix(r"\\?\")) {
        (Some(share), _) => tidy(&format!(r"\\{share}")),
        (_, path) => tidy(path.unwrap_or(&real)),
    }
}

/// One spelling for a path: `C:\app\.\src` and `c:/app/src` are the same place.
pub(super) fn tidy(path: &str) -> String {
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    let mut path = path.to_string();
    if drive || path.starts_with("\\\\") {
        path = path.replace('\\', "/");
        path[..1].make_ascii_lowercase();
    }
    let mut parts: Vec<&str> = Vec::new();
    for (i, part) in path.split('/').enumerate() {
        match part {
            ".." => drop(parts.pop()),
            "." => {}
            "" if i > 1 => {}
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// Git Bash, which Claude Code uses on Windows, writes `C:\Users` as `/c/Users`.
pub(super) fn from_git_bash(path: &str) -> Option<String> {
    let (drive, rest) = path.strip_prefix('/')?.split_at_checked(1)?;
    (drive.as_bytes()[0].is_ascii_alphabetic() && rest.starts_with('/')).then(|| format!("{drive}:{rest}"))
}

pub(super) fn join(folder: &str, path: &str) -> String {
    if let Some(path) = from_git_bash(path).filter(|_| cfg!(windows)) {
        return tidy(&path);
    }
    let home = path.strip_prefix("~/").and_then(|rest| Some((std::env::home_dir()?, rest)));
    if let Some((home, rest)) = home {
        return tidy(&format!("{}/{rest}", home.to_string_lossy()));
    }
    let absolute = path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':');
    if absolute { tidy(path) } else { tidy(&format!("{folder}/{path}")) }
}

/// Host aliases from the person's SSH settings, such as `Host work` with `HostName github.com`.
fn ssh_hosts() -> HashMap<String, String> {
    let file = std::env::home_dir().map(|h| h.join(".ssh/config"));
    parse_ssh_hosts(&file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
}

pub(super) fn parse_ssh_hosts(config: &str) -> HashMap<String, String> {
    let (mut hosts, mut names) = (HashMap::new(), Vec::new());
    for line in config.lines() {
        let mut words = line.split(|c: char| c.is_whitespace() || c == '=').filter(|w| !w.is_empty());
        match words.next().unwrap_or_default().to_lowercase().as_str() {
            "host" => names = words.map(str::to_lowercase).collect(),
            "match" => names.clear(),
            "hostname" => {
                let real = words.next().unwrap_or_default().to_lowercase();
                for name in &names {
                    hosts.entry(name.clone()).or_insert_with(|| real.clone());
                }
            }
            _ => {}
        }
    }
    hosts
}

/// `git@github.com:me/app.git` and `https://user:pw@github.com/me/app` both become `github.com/me/app`.
/// None for a folder on this computer, which means nothing to other computers.
pub(super) fn normalize_remote(url: &str, hosts: &HashMap<String, String>) -> Option<String> {
    let (host, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':').filter(|(host, _)| host.len() > 1 && !host.contains(['/', '\\']))?,
    };
    let host = host.rsplit('@').next()?.to_lowercase();
    let host = host.split_once(':').map_or(host.as_str(), |(host, _)| host);
    let mut host = hosts.get(host).map_or(host, String::as_str);
    for known in ["github.com", "gitlab.com", "bitbucket.org"] {
        // GitHub's `ssh.` and the others' `altssh.` are the same service on another port.
        let alias = host.strip_prefix(known).is_some_and(|rest| rest.starts_with(['-', '_']));
        if alias || host.strip_suffix(known).is_some_and(|rest| ["ssh.", "altssh.", "www."].contains(&rest)) {
            host = known;
        }
    }
    let path = path.trim_matches('/').trim_end_matches(".git").to_lowercase();
    Some(format!("{host}/{path}"))
}
