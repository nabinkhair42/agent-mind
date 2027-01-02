//! A name or an archive that the person set here is also set at the provider of the session, one after the other in the
//! background (ADR 0021, note of 3 January 2027). If the provider refuses, the name or the archive stays here, and one
//! line in the log says so.

use agentmind::store::{Marked, Store};
use agentmind_messaging::{self as messaging, Homes, Kind, Set};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

type Job = (messaging::Agent, Homes, String, Set);

/// `marked` is what the person did to `session` on this device, by their own click or key and nothing else.
pub(crate) fn tell(store: &Store, homes: &Homes, session: &str, marked: &Marked) {
    let what = match marked {
        Marked::Name(Some(name)) => Set::Name(name.clone()),
        Marked::Archived(at) => Set::Archive(at.is_some()),
        _ => return,
    };
    let kind = if matches!(what, Set::Name(_)) { Kind::Rename } else { Kind::Archive };
    let Some(agent) = messaging::agent_of(store, session).filter(|agent| messaging::only_here(*agent, kind).is_none())
    else {
        return;
    };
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
