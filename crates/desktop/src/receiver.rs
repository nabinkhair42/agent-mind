//! Who gets the next message of a session. Each part of the page that speaks of it reads this one value, so that they
//! all say the same.

use crate::app::{Login, Mode, mode_for};
use crate::drafts::Another;
use crate::graph::{Agent, Session, State};
use crate::task::Picked;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Receiver {
    pub agent: Option<Agent>,
    /// By name. None while nobody has chosen one and no record says it.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<Mode>,
    /// It begins with an empty context window.
    pub fresh: bool,
    /// Another agent than the one of the session, or one that has only just begun: it decides itself what is None here.
    pub new: bool,
}

impl Receiver {
    /// The session itself, with what was chosen for its next message. `began` is for one that has only just begun.
    pub fn own(session: &Session, picked: Option<Picked>, mode: Option<Mode>, began: bool) -> Self {
        let model = picked.as_ref().and_then(|picked| picked.model.as_ref()).map(|model| model.name.clone());
        Self {
            agent: session.agent,
            model: model.or_else(|| session.model.clone()).filter(|name| !name.is_empty()),
            effort: picked.map_or_else(|| session.effort.clone(), |picked| picked.effort),
            mode,
            fresh: began,
            new: began,
        }
    }

    /// Another agent or account that was chosen. `mode` is the one going to the other agent, and `whole` says that the
    /// session itself goes on.
    pub fn another(
        session: &Session,
        other: &Another,
        picked: Option<Picked>,
        mode: Option<Mode>,
        whole: bool,
    ) -> Self {
        let own = session.agent == Some(other.agent);
        // Another account of the same agent begins with what the session has.
        let keeps = own && other.picked.model.is_none();
        let Self { model, effort, .. } = if keeps {
            Self::own(session, picked, None, false)
        } else {
            let model = other.picked.model.as_ref().map(|model| model.name.clone());
            Self { model, effort: other.picked.effort.clone(), ..Self::default() }
        };
        Self { agent: Some(other.agent), model, effort, mode, fresh: !own || !whole, new: !own }
    }
}

/// What goes out: the one chosen for `other`, else the one chosen for the next message of the session, else what that has, as it
/// is called there. Also without checks: the person said yes to it for this work.
pub fn mode_then(session: &Session, other: &Another, next: Option<Mode>, offered: &[Mode]) -> Option<Mode> {
    if other.agent == Agent::Grok && offered.is_empty() {
        return None;
    }
    other.mode.clone().or_else(|| mode_for(session.agent, next.as_ref(), other.agent))
}

/// The session as its page shows it from Enter on, when `another` goes on with it, and until its own record says the same.
/// `login` is the one of that account.
pub fn begun(session: &Session, another: &Another, login: Option<Login>) -> Session {
    let (there, same) = (another.is_of(session), session.agent == Some(another.agent));
    let Picked { model, effort } = another.picked.clone();
    let chosen = model.map(|model| (Some(model.name), effort));
    let had = (session.model.clone(), session.effort.clone());
    let (model, effort) = match chosen {
        Some(chosen) if !there || session.model.is_none() => chosen,
        _ if same => had,
        _ => (None, None),
    };
    let account = if there { session.account.clone().or(login) } else { login };
    Session {
        agent: Some(another.agent),
        account,
        model,
        effort,
        in_vscode: there && session.in_vscode,
        ..session.clone()
    }
}

/// Such a page while the other one starts. It takes what the person writes next, which waits for the turn that begins, and nothing
/// that stands in the way of the one before matters to it.
pub fn starting(page: Session) -> Session {
    let (blocked, coming, attach, paused) = (None, None, None, None);
    let (closed, joins, stops) = (false, false, true);
    Session { state: State::Working, closed, blocked, coming, attach, paused, joins, stops, ..page }
}

/// Whether an agent certainly cannot start for this reason: it is not there, nobody is signed in to it, or its device is
/// offline. Any other, such as no answer in time, can be over at the next try. The sentences are those of
/// agentmind-messaging and agentmind-sync, also from another device.
pub fn is_sure(why: &str) -> bool {
    ["command was not found", "not signed in", "is offline."].iter().any(|known| why.contains(known))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Model, known};

    fn session(agent: Agent) -> Session {
        Session {
            agent: Some(agent),
            account: Some(Login::default()),
            model: Some("GPT 5".into()),
            effort: Some("high".into()),
            ..Session::default()
        }
    }

    fn to(agent: Agent, model: Option<&str>) -> Another {
        let model = model.map(|name| Model { id: name.into(), name: name.into(), ..Model::default() });
        Another { agent, picked: Picked { model, effort: None }, account: None, mode: None }
    }

    #[test]
    fn what_goes_out_is_what_the_page_shows_before_enter_and_after_it() {
        let (codex, free) = (session(Agent::Codex), known(Agent::Codex, "full-access"));
        for other in [to(Agent::Claude, Some("Opus")), to(Agent::Claude, None)] {
            let mode = mode_then(&codex, &other, free.clone(), &[]);
            let before = Receiver::another(&codex, &other, None, mode, true);
            assert!(before.fresh && before.new);
            assert_eq!(before.mode.as_ref().map(|mode| &*mode.id), Some("bypassPermissions"));
            // From Enter on, while it starts, and then in its own session before that has an answer.
            let goes = Another { mode: before.mode.clone(), ..other };
            let new = Session { model: None, effort: None, ..session(Agent::Claude) };
            for page in [begun(&codex, &goes, Some(Login::default())), begun(&new, &goes, None)] {
                assert_eq!(Receiver::own(&page, None, goes.mode.clone(), true), before);
                assert_eq!(page.account, Some(Login::default()));
            }
        }
    }

    #[test]
    fn grok_build_one_carries_no_mode_even_from_a_saved_choice() {
        let claude = session(Agent::Claude);
        let mut grok = to(Agent::Grok, None);
        let plan = known(Agent::Claude, "plan");
        let offered = [known(Agent::Grok, "plan").unwrap()];
        assert_eq!(mode_then(&claude, &grok, plan.clone(), &offered).as_ref(), offered.first());
        assert_eq!(mode_then(&claude, &grok, plan.clone(), &[]), None);
        grok.mode = offered.first().cloned();
        assert_eq!(mode_then(&claude, &grok, plan, &[]), None);
    }

    #[test]
    fn another_account_goes_on_with_what_the_session_has() {
        let codex = session(Agent::Codex);
        let work = Another { account: Some("work".into()), ..to(Agent::Codex, None) };
        let mode = known(Agent::Codex, "read-only");
        let whole = Receiver::another(&codex, &work, None, mode.clone(), true);
        assert_eq!(whole, Receiver::own(&codex, None, mode.clone(), false));
        assert!(Receiver::another(&codex, &work, None, mode, false).fresh, "it gets a summary");
        let login = Login { id: Some("work".into()), ..Login::default() };
        let page = begun(&codex, &work, Some(login.clone()));
        assert_eq!((page.account, page.model), (Some(login), codex.model));
    }

    #[test]
    fn its_own_record_has_the_last_word() {
        let codex = session(Agent::Codex);
        assert_eq!(begun(&codex, &to(Agent::Codex, Some("GPT 4")), None).model, codex.model);
    }

    #[test]
    fn no_answer_in_time_is_no_sure_reason() {
        for sure in [
            "The codex command was not found on this computer.",
            "Codex is not signed in on this computer. Run codex login there.",
            "Ana's Mac is offline. Try again when AgentMind is open there.",
        ] {
            assert!(is_sure(sure), "{sure}");
        }
        assert!(!is_sure("codex did not answer in time. Try again in a moment."));
    }
}
