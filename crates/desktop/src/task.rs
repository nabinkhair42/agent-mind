//! What a new task needs before it can start.

use crate::app::{Computer, HERE, MAX_BYTES, Reply};
use crate::graph::{Agent, Folder, Session, State};
use std::sync::Arc;

/// Where the last task on this computer ran, if that can still be told apart. A single project needs no choice.
/// Otherwise nothing: a task must not start in a project that nobody chose.
pub fn recall<'a>(folders: &'a [Folder], last: Option<&(String, String)>) -> Option<&'a Folder> {
    let same = last.and_then(|(project, path)| {
        let named = || folders.iter().filter(|f| f.project == *project);
        named().find(|f| f.path == *path).or_else(|| only(named()))
    });
    same.or_else(|| only(folders.iter()))
}

fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

/// Whether a new session can go on from this one: where that is certain to work, and on this computer.
pub fn forks(session: &Session) -> bool {
    session.computer.is_none()
        && match session.agent {
            Some(Agent::Claude | Agent::Codex) => true,
            // Its background server makes the copy, and an open session shows that it runs.
            Some(Agent::OpenCode) => session.state != State::Finished,
            _ => false,
        }
}

/// The session that the next task goes on from. None for a plain task.
#[derive(Default)]
pub struct Origin {
    pub now: Option<Arc<Session>>,
    /// Chosen while a task starts, which keeps its own until that has ended.
    pub next: Option<Arc<Session>>,
}

impl Origin {
    /// Says whether the page is about something else now.
    pub fn choose(&mut self, session: Option<Arc<Session>>, starting: bool) -> bool {
        if starting {
            self.next = session;
            return false;
        }
        let was = std::mem::replace(&mut self.now, session);
        was.is_some() || self.now.is_some()
    }

    /// After a start that failed, the same task is still to be sent, unless a fork was chosen meanwhile.
    pub fn ended(&mut self, runs: bool) {
        let next = self.next.take();
        if runs || next.is_some() {
            self.now = next;
        }
    }
}

pub fn too_long(task: &str) -> Option<String> {
    (task.len() > MAX_BYTES).then(|| "This is too long. Keep it under 30,000 characters.".into())
}

/// Why a task cannot start now, in words. None also for an empty box, which speaks for itself.
pub fn obstacle(computer: &Computer, folders: &Reply<Vec<Folder>>, chosen: bool, task: &str) -> Option<String> {
    let here = computer.id == HERE;
    Some(match folders {
        Err(why) if here => format!("The projects cannot be read. {why}"),
        Err(why) => why.clone(),
        Ok(folders) if folders.is_empty() && here => "No project yet. A folder appears here once an agent has worked in it.".into(),
        Ok(folders) if folders.is_empty() => format!("No project on {} yet. A folder appears here once an agent has worked in it there.", computer.name),
        _ if too_long(task).is_some() => return too_long(task),
        _ if !chosen && !task.trim().is_empty() => "Choose a project first.".into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(project: &str, path: &str) -> Folder {
        Folder { project: project.into(), path: path.into() }
    }

    #[test]
    fn the_last_project_comes_back_and_no_other_is_guessed() {
        let all = [folder("shop", "/a/shop"), folder("api", "/a/api"), folder("shop", "/b/shop")];
        let recall = |folders, project: &str, path: &str| recall(folders, Some(&(project.into(), path.into()))).map(|f| f.path.clone());
        assert_eq!(recall(&all, "shop", "/b/shop").as_deref(), Some("/b/shop"));
        assert_eq!(recall(&all, "api", "/moved/api").as_deref(), Some("/a/api"));
        assert_eq!(recall(&all, "shop", "/moved/shop"), None, "two have this name");
        assert_eq!(recall(&all, "gone", "/a/gone"), None);
        assert_eq!(super::recall(&all, None), None);
        assert_eq!(super::recall(&all[..1], None), Some(&all[0]));
    }

    #[test]
    fn only_what_is_certain_to_work_can_be_forked() {
        let with = |agent, state| Session { agent, ..crate::kept::tests::session("a", 1, state) };
        assert!(forks(&with(Some(Agent::Claude), State::Finished)) && forks(&with(Some(Agent::Codex), State::Working)));
        assert!(forks(&with(Some(Agent::OpenCode), State::Ready)) && !forks(&with(Some(Agent::OpenCode), State::Finished)));
        assert!([Some(Agent::Copilot), Some(Agent::Antigravity), Some(Agent::Kiro), None].into_iter().all(|agent| !forks(&with(agent, State::Ready))));
        assert!(!forks(&Session { computer: Some("Studio".into()), ..with(Some(Agent::Claude), State::Ready) }));
    }

    #[test]
    fn a_fork_waits_for_the_task_that_starts_and_new_task_makes_it_plain() {
        let fork = |id| Some(Arc::new(crate::kept::tests::session(id, 1, State::Ready)));
        let id = |origin: &Origin| origin.now.as_ref().map(|s| s.id.clone());
        for runs in [true, false] {
            let mut origin = Origin::default();
            assert!(origin.choose(fork("a"), false));
            assert!(!origin.choose(fork("b"), true) && id(&origin).unwrap() == "a", "the one that starts keeps its own");
            origin.ended(runs);
            assert_eq!(id(&origin).unwrap(), "b");
        }
        let mut origin = Origin::default();
        origin.choose(fork("a"), false);
        origin.ended(false);
        assert_eq!(id(&origin).unwrap(), "a", "still to be sent again");
        assert!(origin.choose(None, false) && origin.now.is_none());
        assert!(!origin.choose(None, false), "a plain task that failed keeps its reason");
        origin.choose(fork("a"), true);
        origin.choose(None, true);
        origin.ended(true);
        assert!(origin.now.is_none());
    }

    #[test]
    fn what_is_in_the_way_is_said_and_an_empty_box_is_not() {
        let at = |id: &str| Computer { id: id.into(), name: "Studio".into(), synced_at: String::new(), online: true };
        let (here, there, some) = (at(HERE), at("x"), Ok(vec![folder("shop", "/a/shop")]));
        assert_eq!(obstacle(&here, &some, true, "Fix it"), None);
        assert_eq!(obstacle(&here, &some, false, " "), None);
        assert_eq!(obstacle(&here, &some, false, "Fix it").unwrap(), "Choose a project first.");
        assert!(obstacle(&here, &some, true, &"x".repeat(MAX_BYTES + 1)).unwrap().contains("too long"));
        assert!(obstacle(&here, &Ok(vec![]), false, "").unwrap().starts_with("No project yet"));
        assert!(obstacle(&there, &Ok(vec![]), false, "").unwrap().contains("on Studio"));
        assert_eq!(obstacle(&there, &Err("Studio is offline.".into()), false, "").unwrap(), "Studio is offline.");
    }
}
