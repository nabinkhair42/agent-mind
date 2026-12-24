//! What a new task needs before it can start.

use crate::app::{Computer, HERE, MAX_BYTES, Reply};
use crate::graph::Folder;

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

/// Why a task cannot start now, in words. None also for an empty box, which speaks for itself.
pub fn obstacle(computer: &Computer, folders: &Reply<Vec<Folder>>, chosen: bool, task: &str) -> Option<String> {
    let here = computer.id == HERE;
    Some(match folders {
        Err(why) if here => format!("The projects cannot be read. {why}"),
        Err(why) => why.clone(),
        Ok(folders) if folders.is_empty() && here => "No project yet. Run Claude Code or Codex in a folder once, and it appears here.".into(),
        Ok(folders) if folders.is_empty() => format!("No project on {} yet. Run Claude Code or Codex in a folder there once.", computer.name),
        _ if task.len() > MAX_BYTES => "This is too long. Keep it under 30,000 characters.".into(),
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
    fn what_is_in_the_way_is_said_and_an_empty_box_is_not() {
        let at = |id: &str| Computer { id: id.into(), name: "Studio".into(), synced_at: String::new(), online: true, problem: None };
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
