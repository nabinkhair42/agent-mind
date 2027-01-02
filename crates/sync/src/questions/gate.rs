//! The one gate for a device that gets only some projects (ADR 0055): whatever a question names here must belong to
//! them. What does not is answered as what does not exist, so nobody learns that it is there.

use super::{Ask, Deed, Handler, Live};
use agentmind::store::{Store, held};
use agentmind::suggested::Told;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// The same words as for a session, message or folder that is not here.
pub(crate) const NOT_HERE: &str = "that is not on this computer";
pub(crate) const NO_FOLDER: &str = "that project folder is not available there";

/// What a question names on this computer.
pub(crate) enum Named {
    /// With or without `session:`.
    Session(String),
    /// A session or sub-agent, or a message of one, by its node id.
    Node(String),
    Folder(String),
    Approval(i64),
}

/// Every kind is listed, so that a new one does not compile until somebody decided what it names.
pub(crate) fn named(ask: &Ask) -> Vec<Named> {
    use Named::{Folder, Node, Session};
    let session = |id: &String| vec![Session(id.clone())];
    match ask {
        // What belongs to the computer and to no project. `Live` is cut down in `limit`.
        Ask::Live { .. } | Ask::Models { .. } | Ask::TaskModes { .. } | Ask::Give { .. } => Vec::new(),
        // Follow-ups that this device sent itself.
        Ask::Move { .. } | Ask::Now { .. } => Vec::new(),
        Ask::ChangedFiles { session: id, .. }
        | Ask::Diff { session: id, .. }
        | Ask::FollowUp { session: id, .. }
        | Ask::GoOn { session: id, .. }
        | Ask::Begin { session: id, .. }
        | Ask::Moving { session: id, .. }
        | Ask::Happened { session: id }
        | Ask::SessionModels { session: id }
        | Ask::SessionModes { session: id }
        | Ask::Context { session: id }
        | Ask::Background { session: id, .. }
        | Ask::EndBackground { session: id, .. }
        | Ask::Branches { session: id }
        | Ask::Around { session: id }
        | Ask::SessionFiles { session: id }
        | Ask::Ignored { session: id, .. }
        | Ask::FindFile { session: id, .. }
        | Ask::OpenFile { session: id, .. }
        | Ask::MakeFile { session: id, .. }
        | Ask::MoveFile { session: id, .. }
        | Ask::CopyFile { session: id, .. }
        | Ask::TrashFile { session: id, .. }
        | Ask::CountFiles { session: id, .. }
        | Ask::EditFile { session: id, .. }
        | Ask::SaveFile { session: id, .. }
        | Ask::Question { session: id, .. }
        | Ask::Choose { session: id, .. }
        // `by` is a session of the device that asks.
        | Ask::Lead { session: id, .. }
        | Ask::Suggestions { session: id, .. }
        | Ask::Suggested { session: id, .. }
        | Ask::Stop { session: id, .. }
        | Ask::Permit { session: id, .. }
        | Ask::Answer { session: id, .. }
        | Ask::Come { session: id, .. }
        | Ask::LetGo { session: id, .. } => session(id),
        Ask::Wish { wish } => session(&wish.session),
        Ask::Mark { mark } => session(&mark.session),
        Ask::Shell(wanted) => session(&wanted.session),
        Ask::NewTask { folder, .. } | Ask::Files { folder } => vec![Folder(folder.clone())],
        Ask::Commands { agent, at } | Ask::SkillFiles { agent, at } | Ask::Skill { agent, at, .. } => match agent {
            Some(_) => vec![Folder(at.clone())],
            None => session(at),
        },
        Ask::Follow { id } | Ask::Output { id, .. } | Ask::StepPictures { id, .. } => vec![Node(id.clone())],
        Ask::Steps { message } | Ask::Pictures { message } => vec![Node(message.clone())],
        Ask::Work { id, from } => vec![Node(id.clone()), Node(from.clone())],
        Ask::Do { deed } => match deed {
            Deed::Delete { sessions } => sessions.iter().map(|id| Session(id.clone())).collect(),
            Deed::Lead { session: id, .. }
            | Deed::AsksFirst { session: id }
            | Deed::GoOn { session: id }
            | Deed::Come { session: id, .. } => session(id),
            Deed::Click { id, .. } => vec![Named::Approval(*id)],
        },
    }
}

fn full(session: &str) -> String {
    if session.starts_with("session:") { session.into() } else { format!("session:{session}") }
}

/// Ok when everything that the question names belongs to `projects`, or else the answer for what is not here.
pub(crate) fn pass(
    store: &Mutex<Store>,
    handler: &dyn Handler,
    (device, projects): (&str, &BTreeSet<String>),
    named: &[Named],
) -> Result<(), String> {
    for one in named {
        let belongs = match one {
            Named::Session(id) => held(store).holds_for(device, projects, &full(id)),
            Named::Node(id) => held(store).holds_for(device, projects, id),
            Named::Folder(folder) => held(store).holds_folder(projects, folder),
            // Not while the graph is held: `live` holds it too.
            Named::Approval(id) => {
                let wants = handler.live().approvals.into_iter().find(|one| one.id == *id);
                wants.is_some_and(|wants| {
                    wants.leads.is_none() && held(store).holds_for(device, projects, &full(&wants.session))
                })
            }
        };
        if !belongs {
            return Err(if matches!(one, Named::Folder(_)) { NO_FOLDER } else { NOT_HERE }.into());
        }
    }
    Ok(())
}

/// What runs here, as far as it belongs to `projects`, saying nothing of the rest. `device` is the one that asks.
pub(crate) fn limit(store: &Store, projects: &BTreeSet<String>, device: &str, mut live: Live) -> Live {
    let holds = |id: &String| store.holds_for(device, projects, &full(id));
    live.sessions.retain(|one| holds(&one.session));
    let folders = std::mem::take(&mut live.folders);
    let names = std::mem::take(&mut live.projects);
    let named = names.len() == folders.len();
    for (n, folder) in folders.into_iter().enumerate() {
        if store.holds_folder(projects, &folder) {
            live.folders.push(folder);
            if named {
                live.projects.push(names[n].clone());
            }
        }
    }
    for ids in [&mut live.refuses, &mut live.again, &mut live.unknown, &mut live.starts_alone, &mut live.copies] {
        ids.retain(holds);
    }
    live.stuck.values_mut().for_each(|ids| ids.retain(holds));
    live.stuck.retain(|_, ids| !ids.is_empty());
    live.worktrees.retain(|id, _| holds(id));
    live.whose.retain(|id, _| holds(id));
    live.began.retain(|id, by| holds(id) && (by.on.as_deref() == Some(device) || by.on.is_none() && holds(&by.by)));
    if let Some(coming) = &mut live.coming {
        coming.retain(|id, _| holds(id));
    }
    if let Some(choices) = &mut live.choices {
        choices.all.retain(|(id, _)| holds(id));
    }
    if let Some(leads) = &mut live.leads {
        leads.retain(|lead| holds(&lead.session) && lead.project.as_ref().is_none_or(|p| projects.contains(p)));
    }
    if let Some((_, marks)) = &mut live.marks {
        marks.retain(|mark| holds(&mark.session));
    }
    // The one that a control room wants to lead is named only by its title.
    live.approvals.retain(|wants| wants.leads.is_none() && holds(&wants.session));
    live.nothing_yet = projects.is_empty();
    live
}

/// The sessions that suggested tasks link, as far as they belong.
pub(crate) fn limit_links(store: &Store, projects: &BTreeSet<String>, mut told: Told) -> Told {
    told.links.retain(|(_, session)| store.holds(projects, &full(session)));
    told
}
