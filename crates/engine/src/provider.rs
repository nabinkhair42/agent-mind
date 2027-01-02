//! A name or an archive that the person set here is also set at the provider of the session, one after the other in the
//! background (ADR 0046, note of 3 January 2027). If the provider refuses, the name or the archive stays here, and one
//! line in the log says so.

use agentmind::store::{Marked, Store};
use agentmind_messaging::{self as messaging, Homes, Set};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

type Job = (messaging::Agent, Homes, String, Set);

/// `marked` is what the person did to `session` on this device, by their own click or key and nothing else.
pub(crate) fn tell(store: &Store, homes: &Homes, session: &str, marked: &Marked, works: impl FnOnce() -> bool) {
    let what = match marked {
        Marked::Name(Some(name)) => Set::Name(name.clone()),
        Marked::Archived(at) => Set::Archive(at.is_some()),
        _ => return,
    };
    let Some(agent) =
        messaging::agent_of(store, session).filter(|agent| messaging::only_here(*agent, what.change()).is_none())
    else {
        return;
    };
    // Codex ends a thread that works before it archives it, and it archives the agents that the thread started. Nobody who
    // archives here expects that, so that archive stays here.
    if agent == messaging::Agent::Codex && matches!(what, Set::Archive(true)) && works() {
        eprintln!(
            "agentmind: {session} works or has agents that work, so its archive stays in AgentMind and Codex keeps it open"
        );
        return;
    }
    static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (send, jobs) = channel::<Job>();
        std::thread::spawn(move || {
            for (agent, homes, session, what) in jobs {
                if let Err(why) = messaging::set_at_provider(agent, &homes, &session, &what) {
                    eprintln!("{}", messaging::provider_line(&session, &what, &why));
                }
            }
        });
        Mutex::new(send)
    });
    let _ = worker.lock().unwrap_or_else(|e| e.into_inner()).send((agent, homes.clone(), session.into(), what));
}

/// It works, or an agent that it started does.
pub(crate) fn works(store: &Store, agents: &crate::agents::Agents, session: &str) -> bool {
    let live = agents.keeper.live();
    let open = live.get(session);
    open.is_some_and(|open| open.works())
        || crate::graph::sub_agents(&store.conn, session, open)
            .is_ok_and(|all| all.iter().any(|agent| agent.state == crate::graph::SubAgentState::Working))
}
