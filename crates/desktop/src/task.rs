//! What a new task needs before it can start.

use crate::app::{Computer, HERE, MAX_BYTES, Model, Reply};
use crate::graph::Folder;
use serde::{Deserialize, Serialize};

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
        Ok(folders) if folders.is_empty() && here => "No project yet. A folder appears here once an agent has worked in it.".into(),
        Ok(folders) if folders.is_empty() => format!("No project on {} yet. A folder appears here once an agent has worked in it there.", computer.name),
        _ if task.len() > MAX_BYTES => "This is too long. Keep it under 30,000 characters.".into(),
        _ if !chosen && !task.trim().is_empty() => "Choose a project first.".into(),
        _ => return None,
    })
}

/// The model and the effort that the person chose for an agent. None leaves it to the agent.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub model: Option<Model>,
    pub effort: Option<String>,
}

impl Picked {
    /// What is left of it with the models that there are now. Until they are read, it stands as it is.
    pub fn among(&self, list: Option<&Reply<Vec<Model>>>) -> Self {
        let models = match list {
            None => return self.clone(),
            Some(list) => list.as_deref().unwrap_or_default(),
        };
        let model = self.model.as_ref().and_then(|was| models.iter().find(|now| now.id == was.id)).cloned();
        let effort = self.effort.clone().filter(|effort| efforts(model.as_ref(), models).contains(effort));
        Self { model, effort }
    }
}

/// The efforts to choose from. While the agent decides on the model, only what every model has.
pub fn efforts(model: Option<&Model>, models: &[Model]) -> Vec<String> {
    let Some(first) = model.or(models.first()) else { return Vec::new() };
    let mut efforts = first.efforts.clone();
    if model.is_none() {
        efforts.retain(|effort| models.iter().all(|model| model.efforts.contains(effort)));
    }
    efforts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_that_is_gone_falls_back_to_the_agent() {
        let model = |id: &str, efforts: &[&str]| Model { id: id.into(), name: id.to_uppercase(), efforts: efforts.iter().map(|e| e.to_string()).collect(), effort: None };
        let models = [model("big", &["low", "high", "max"]), model("small", &["low", "high"])];
        let pick = |id: &str, effort: &str| Picked { model: Some(model(id, &[])), effort: Some(effort.into()) };
        let left = |picked: &Picked, list: Option<Reply<Vec<Model>>>| {
            let left = picked.among(list.as_ref());
            (left.model.map(|m| m.id), left.effort)
        };
        let all = || Some(Ok(models.to_vec()));
        assert_eq!(left(&pick("big", "max"), all()), (Some("big".into()), Some("max".into())));
        assert_eq!(left(&pick("small", "max"), all()), (Some("small".into()), None));
        // An effort without a model must fit whatever model the agent takes.
        assert_eq!([left(&pick("gone", "high"), all()), left(&pick("gone", "max"), all())], [(None, Some("high".into())), (None, None)]);
        assert_eq!(left(&pick("big", "max"), None), (Some("big".into()), Some("max".into())), "not read yet");
        assert_eq!([left(&pick("big", "max"), Some(Err("Offline".into()))), left(&pick("big", "max"), Some(Ok(vec![])))], [(None, None), (None, None)]);
    }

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
