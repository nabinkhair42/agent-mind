//! New Copilot sessions in VS Code, and the models that one can begin with.

use super::{Host, IDS, ask, fits, held, message, setting, took, used_by};
use crate::agents::{RUNNING, SLOW};
use crate::local::{LIMIT, Until, coded, uuid};
use crate::{Res, Sent};
use agentmind::ingest::Agent;
use agentmind::models::{Choice, Model};
use agentmind::modes;
use agentmind::secrets::clean;
use agentmind::store::clip;
use serde_json::json;
use std::path::Path;
use std::time::Instant;

pub const OFF: &str = "VS Code is not running, and Copilot starts tasks only there. Open VS Code, then try again.";
const SIGNED_OUT: &str = "Copilot offers no model in VS Code. Sign in to it there first.";

/// An editor that can start a session, and its models. One without a model is a server of its own that nobody signed in to.
fn open(user_data: &Path) -> Res<(Host, Vec<Model>)> {
    let models = |host: Res<Host>| host.ok().and_then(|mut host| host.models().ok().map(|models| (host, models)));
    let mut runs = false;
    let mut hosts = ask(user_data, Instant::now() + LIMIT, models).inspect(|_| runs = true);
    let found = hosts.find(|(_, models)| !models.is_empty());
    drop(hosts);
    found.ok_or_else(|| if runs { SIGNED_OUT } else { OFF }.into())
}

pub fn models_here(user_data: &Path) -> Res<Vec<Model>> {
    Ok(open(user_data)?.1)
}

/// Starts a session in a folder with its first words, and returns Copilot's id for it. The editor lists it like one that was
/// started there. Its id is known once the model has answered for the first time, so this can take half a minute.
pub fn start(user_data: &Path, folder: &Path, text: &str, pictures: &[Sent], choice: &Choice) -> Res<String> {
    modes::check(Agent::Copilot, choice.mode.as_deref())?;
    let folder = file_uri(folder.to_str().ok_or("VS Code cannot read the name of this folder.")?);
    let (mut host, models) = open(user_data)?;
    fits(&models, choice)?;
    // Else the editor makes a worktree of its own for each session.
    let mut config = json!({ "isolation": "folder" });
    let chosen = choice.mode.as_ref().map_or(json!({}), |mode| setting(mode, &config));
    for (name, value) in chosen.as_object().into_iter().flatten() {
        config[name] = value.clone();
    }
    let session = format!("ahp-session:/{}", uuid()?);
    host.call(
        "createSession",
        json!({ "channel": session, "provider": "copilotcli", "workingDirectories": [folder], "config": config }),
    )?;
    let state = host.call("subscribe", json!({ "channel": session }))?["snapshot"]["state"].take();
    // An editor drops a session that has no words and nobody who looks at it, so nothing stays behind after an error.
    let set = &state["config"]["values"];
    if set["isolation"] == "worktree" || !took(set, &chosen) {
        return Err("VS Code did not take the folder or the mode, so the task did not start.".into());
    }
    let chat = state["defaultChat"]
        .as_str()
        .or(state["chats"][0]["resource"].as_str())
        .ok_or("VS Code did not open a chat for the task.")?
        .to_string();
    // Without this an action to the chat could be dropped without a word.
    host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } }))?;
    first(&mut host, &chat, text, pictures, choice)
}

/// Gives a new chat its first words, and waits until it says which session of Copilot it is.
pub(super) fn first(host: &mut Host, chat: &str, text: &str, pictures: &[Sent], choice: &Choice) -> Res<String> {
    let action = json!({ "type": "chat/pendingMessageSet", "kind": "queued", "id": format!("agentmind-{}", uuid()?), "message": message(text, pictures, choice) });
    let sent = host.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 2, "action": action }));
    let unknown = || {
        format!("{RUNNING} VS Code did not say yet which session it is. It comes to the board with its first answer.")
    };
    host.result("dispatchAction", sent.map_err(|_| unknown())?)?;
    host.stream.get_mut().until(Instant::now() + SLOW);
    let copilot = match named(host, chat) {
        Ok(Some(id)) => id,
        Ok(None) => return Err(unknown().into()),
        Err(why) => return Err(why),
    };
    held(&IDS).insert([host.name.clone(), chat.into()], copilot.clone());
    Ok(copilot)
}

/// Waits until the chat says which session of Copilot it is. An error means that its turn ended with one before.
fn named(host: &mut Host, chat: &str) -> Res<Option<String>> {
    while let Ok(message) = host.read() {
        let action = &message["params"]["action"];
        if message["params"]["channel"] != chat {
            continue;
        }
        let id = used_by(&action["usage"]);
        match action["type"].as_str().unwrap_or_default() {
            _ if id.is_some() => return Ok(id),
            "chat/error" => {
                return Err(format!(
                    "Copilot stopped with an error: {}",
                    clip(&clean(action["part"]["error"]["message"].as_str().unwrap_or("no reason given")), 300)
                )
                .into());
            }
            "chat/turnComplete" | "chat/turnCancelled" => break,
            _ => {}
        }
    }
    Ok(None)
}

/// A folder as VS Code names it.
fn file_uri(path: &str) -> String {
    let path = if cfg!(windows) { path.trim_start_matches(r"\\?\").replace('\\', "/") } else { path.into() };
    let path = coded(&path, "/-._~");
    // `//server/share` names its host already, and `c:/work` has no slash of its own.
    format!(
        "file:{}{path}",
        if path.starts_with("//") {
            ""
        } else if path.starts_with('/') {
            "//"
        } else {
            "///"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_comes_back_out_of_its_uri() {
        for folder in ["/Users/me/my shop", "/a/ü #1%"] {
            assert_eq!(super::super::file_path(&file_uri(folder)), folder);
        }
        assert_eq!(file_uri("c:/work"), "file:///c%3A/work");
    }
}
