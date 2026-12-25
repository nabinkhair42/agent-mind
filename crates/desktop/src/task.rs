//! What a new task needs before it can start.

use crate::app::{Computer, HERE, MAX_BYTES, Reply};
use crate::graph::{Agent, Folder, Session, State};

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

pub fn too_long(task: &str) -> Option<String> {
    (task.len() > MAX_BYTES).then(|| "This is too long. Keep it under 30,000 characters.".into())
}

/// Why a task cannot start now, in words. None also for an empty box, which speaks for itself.
pub fn obstacle(computer: &Computer, folders: &Reply<Vec<Folder>>, chosen: bool, task: &str) -> Option<String> {
    let here = computer.id == HERE;
    Some(match folders {
        Err(why) if here => format!("The projects cannot be read. {why}"),
        Err(why) => why.clone(),
        Ok(folders) if folders.is_empty() && here => "No project yet. Run Claude Code or Codex in a folder once, and it appears here.".into(),
        Ok(folders) if folders.is_empty() => format!("No project on {} yet. Run Claude Code or Codex in a folder there once.", computer.name),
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
