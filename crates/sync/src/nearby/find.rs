//! Announces this computer on the network, and hears of others that look too.

use super::NEARBY;
use crate::hello::{self, Greeter, Log};
use crate::{Error, Res, limits};
use agentmind::store::held;
use data_encoding::BASE32_NOPAD;
use iroh::endpoint::{Builder, PortmapperConfig, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, TransportAddr, Watcher};
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swarm_discovery::{Discoverer, Peer};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::sleep;

/// What this computer is found under. Every program that uses iroh would find the usual name.
const SERVICE: &str = "agentmind";
/// The key of the text in an announcement that holds the name for people.
const NAME: &str = "name";

/// A stranger can make up computers. With more names than this on the network, looking starts again. One message can carry
/// 40 KB of addresses once it is read, and up to 256 can be on their way, so the names take about
/// 50 MB at the very most.
pub(crate) const MAX_SEEN: usize = 500;

/// A second endpoint with a key that is never saved, so that strangers learn nothing about the one that the team knows. It
/// asks no server.
pub(crate) fn way() -> Res<Builder> {
    let builder = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .portmapper_config(PortmapperConfig::Disabled);
    Ok(builder.alpns(vec![NEARBY.to_vec()]).transport_config(limits()?))
}

/// What a finder tells about the computers on this network.
pub(crate) enum Seen {
    There(EndpointAddr, String),
    Gone(EndpointId),
    /// The same two, from the other way to find computers.
    Heard(EndpointAddr, String),
    Silent(EndpointId),
    Blocked(bool),
    /// It starts again, so everybody has to be found once more. `crowded` when it knew too many.
    Nobody {
        crowded: bool,
    },
    Broken(String),
}

pub(crate) struct Finder {
    pub(crate) seen: mpsc::Receiver<Seen>,
    /// The computer that is called now. It hears that, and opens its firewall.
    pub(crate) calling: watch::Sender<Option<EndpointId>>,
    pub(crate) log: Log,
    /// Ends with this.
    pub(crate) _task: JoinSet<()>,
}

/// Announces this computer and finds others in two ways at once, because many networks and firewalls let only one through.
pub(super) fn find(endpoint: Endpoint, name: String, log: Log) -> Finder {
    let ((tell, seen), mut _task) = (mpsc::channel(64), JoinSet::new());
    let (calling, called) = watch::channel(None);
    let (at, says, said, notes) = (endpoint.clone(), name.clone(), tell.clone(), log.clone());
    _task.spawn(async move {
        match hello::socket(&notes).await {
            Ok(socket) => drop(
                Greeter {
                    endpoint: at,
                    name: says,
                    socket,
                    port: hello::PORT,
                    calling: called,
                    tell: said,
                    log: notes,
                }
                .run(hello::networks)
                .await,
            ),
            Err(e) => drop(said.send(Seen::Broken(format!("The system does not let it: {e}."))).await),
        }
    });
    _task.spawn(announce(endpoint, name, tell, log.clone()));
    Finder { seen, calling, log, _task }
}

/// With small messages to everyone on the network (mDNS).
async fn announce(endpoint: Endpoint, name: String, tell: mpsc::Sender<Seen>, log: Log) {
    let mut addrs = endpoint.watch_addr();
    loop {
        let here = addrs.get();
        let (notice, mut noticed) = mpsc::channel(64);
        let (running, mut names) = (Arc::new(Mutex::new(None)), Names::new(notice));
        let stop = Arc::downgrade(&running);
        let hear = move |id: &str, peer: &Peer| {
            // Stopped from in here, because a task that has to wake up first would leave a flood its time.
            if !names.hear(id, peer.addrs(), peer.txt_attribute(NAME).flatten().unwrap_or_default())
                && let Some(running) = stop.upgrade()
            {
                held(&running).take();
            }
        };
        let nets = hello::networks(log.clone()).await.iter().map(|net| net.at.addr()).collect();
        // A key as it is usually written is too long for a name on the network.
        let me = BASE32_NOPAD.encode(endpoint.id().as_bytes()).to_ascii_lowercase();
        let start = || {
            let mut finder = Discoverer::new_interactive(SERVICE.into(), me)
                .with_callback(hear)
                .with_txt_attributes([(NAME.into(), Some(name.clone()))])?;
            // Otherwise the system chooses one network, which can be the one of a virtual machine.
            finder = finder.with_multicast_interfaces_v4(nets);
            for at in here.ip_addrs() {
                finder = finder.with_addrs(at.port(), [at.ip()]);
            }
            Ok::<_, Error>(finder.spawn(&Handle::current())?)
        };
        match start() {
            Ok(guard) => {
                *held(&running) = Some(guard);
                log.say("mDNS: started".into());
            }
            Err(e) => {
                // The other way goes on.
                log.say(format!("mDNS does not work here: {e}"));
                sleep(Duration::from_secs(30)).await;
                continue;
            }
        }
        let ended = loop {
            let seen = tokio::select! {
                seen = noticed.recv() => match seen {
                    Some(seen) => seen,
                    None => break true,
                },
                // Started again, it also joins a network that is new.
                Ok(now) = addrs.updated() => if now == here { continue } else { break false },
            };
            if tell.send(seen).await.is_err() {
                return;
            }
        };
        let crowded = held(&running).take().is_none();
        if tell.send(Seen::Nobody { crowded }).await.is_err() {
            return;
        }
        if ended {
            sleep(Duration::from_secs(1)).await; // What the old one kept is gone by then, also when the flood goes on.
        }
    }
}

/// Every name that the finder keeps, also those that are no key. It has no limit of its own, and forgets them only slowly.
pub(crate) struct Names {
    known: HashSet<String>,
    /// None once there were too many.
    notice: Option<mpsc::Sender<Seen>>,
}

impl Names {
    pub(crate) fn new(notice: mpsc::Sender<Seen>) -> Self {
        Self { known: HashSet::new(), notice: Some(notice) }
    }

    /// Hears that a computer is at these addresses, or gone when there are none. Returns whether the finder may go on.
    pub(crate) fn hear(&mut self, name: &str, at: &[(IpAddr, u16)], shown: &str) -> bool {
        let Some(notice) = &self.notice else { return false };
        let id = name.parse::<EndpointId>().ok();
        let goes_on = if at.is_empty() {
            self.known.remove(name);
            // This is said only once.
            id.is_none_or(|id| notice.try_send(Seen::Gone(id)).is_ok())
        } else {
            if !self.known.contains(name) {
                self.known.insert(name.into());
            }
            if let Some(id) = id {
                let addrs = at.iter().map(|at| TransportAddr::Ip((*at).into()));
                // It is said again within seconds, so it does not matter when there is no room.
                let _ = notice.try_send(Seen::There(EndpointAddr::from_parts(id, addrs), shown.into()));
            }
            self.known.len() <= MAX_SEEN
        };
        if !goes_on {
            self.notice = None;
        }
        goes_on
    }
}
