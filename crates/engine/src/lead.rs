//! What the control room of the person wants of a session of this device (ADR 0038). The commands of an agent and the
//! other devices end here, and here the role is looked at.

use crate::agents::{Agents, Folders};
use crate::app::{Reply, text};
use crate::live::follow_here;
use crate::team::{session_models, session_modes, stop};
use agentmind::live::now;
use agentmind::models::Choice;
use agentmind::store::{Act, Store, held};
use agentmind_messaging as messaging;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Until the session has said which turn runs.
const NAMES: Duration = Duration::from_secs(5);

/// `by` is the control room as the graph here knows it, and `session` the agent's own id. Can take half a minute. Returns a
/// sentence for the agent that wants it.
pub(crate) fn act(
    folders: &Folders,
    store: &Arc<Mutex<Store>>,
    agents: &Arc<Agents>,
    by: &str,
    session: &str,
    act: &Act,
) -> Reply<String> {
    let node = format!("session:{session}");
    let lead = held(store).lead_of(by, &node).map_err(text)?.ok_or(messaging::NO_ROLE)?;
    let same = |wanted: &str, id: &str, name: &str| id == wanted || name.eq_ignore_ascii_case(wanted.trim());
    let with_work = |what: &str| {
        format!(
            "It takes another {what} only with a message. Set {what} in tell_session or use `agentmind tell --{what} <{what}> <session> \"<work>\"`."
        )
    };
    let done = match act {
        Act::Mode(wanted) => {
            let modes = session_modes(folders, session)?;
            let Some(mode) = modes.all.iter().find(|mode| same(wanted, &mode.id, &mode.name)) else {
                let names: Vec<_> = modes.all.iter().map(|mode| mode.name.as_str()).collect();
                let mut why = "It cannot take this mode.".to_string();
                if !modes.note.is_empty() {
                    why.push_str(&format!(" {}", modes.note));
                }
                if !names.is_empty() {
                    why.push_str(&format!(" It can take {}.", names.join(", ")));
                }
                return Err(why);
            };
            if mode.is_unchecked() && !lead.frees && !modes.now.as_ref().is_some_and(|now| now.id == mode.id) {
                return Err(messaging::NOT_FREED.into());
            }
            let at = now();
            if !messaging::turn_to(session, &mode.id, None).map_err(text)? {
                return Err(with_work("mode"));
            }
            messaging::note_mode(&held(store), session, by, &mode.id, at).map_err(text)?;
            format!("Its mode is {} now.", mode.name)
        }
        Act::Model(wanted, Some(effort)) if wanted.is_empty() => {
            let choice = Choice { effort: Some(effort.clone()), ..Choice::default() };
            let own = Store::open(&folders.graph()).map_err(text)?;
            if !messaging::turn_model(&own, &folders.homes(), session, &choice).map_err(text)? {
                return Err(with_work("effort"));
            }
            "The new effort applies from its next step.".into()
        }
        Act::Model(wanted, effort) => {
            let models = session_models(folders, session)?;
            let Some(model) = models.iter().find(|model| same(wanted, &model.id, &model.name)) else {
                let names: Vec<_> = models.iter().take(20).map(|model| model.name.as_str()).collect();
                return Err(format!("It has no such model. It can take: {}.", names.join(", ")));
            };
            let choice = Choice { model: Some(model.id.clone()), effort: effort.clone(), mode: None };
            choice.check()?;
            let own = Store::open(&folders.graph()).map_err(text)?;
            if !messaging::turn_model(&own, &folders.homes(), session, &choice).map_err(text)? {
                return Err(with_work("model"));
            }
            format!("It goes on with {} from its next step.", model.name)
        }
        Act::Stop => {
            if !agents.keeper.open(&node).is_some_and(|open| open.works()) {
                return Err("It does not work, so there is nothing to stop.".into());
            }
            let (page, begun) = (follow_here(agents.clone(), folders.clone(), store.clone(), &node), Instant::now());
            let turn = loop {
                if let Some(turn) = page.borrow().turn.clone() {
                    break turn;
                }
                if begun.elapsed() > NAMES {
                    return Err("AgentMind cannot stop it from here. Its person can, where it runs.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            messaging::note_stop(&held(store), session).map_err(text)?;
            agents.keeper.stop(&node, || stop(folders, session, &turn))?;
            "It was stopped. What you tell it now begins at once.".into()
        }
        // Never asked for from another device, see `Act`.
        Act::Archive => return Err("The archive goes to this device as a mark. Nothing was put away.".into()),
    };
    agents.wake();
    Ok(done)
}
