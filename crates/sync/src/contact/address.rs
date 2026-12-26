//! Where another computer was reached last, and which of its addresses are tried first.

use crate::MAX_ADDRESSES;
use agentmind::store::Store;
use iroh::{Endpoint, EndpointAddr, RelayUrl, TransportAddr};
use std::collections::HashSet;

/// Where this computer can be reached now.
pub(crate) fn address(endpoint: &Endpoint) -> EndpointAddr {
    let addr = endpoint.addr();
    EndpointAddr::from_parts(addr.id, best_first(addr).take(MAX_ADDRESSES))
}

/// The relay, then the address that the internet sees, then those in the networks of the computer itself.
fn best_first(addr: EndpointAddr) -> impl Iterator<Item = TransportAddr> {
    let mut all: Vec<_> = addr.addrs.into_iter().collect();
    all.sort_by_key(|addr| match addr {
        TransportAddr::Ip(std::net::SocketAddr::V4(at))
            if at.ip().is_private() || at.ip().is_loopback() || at.ip().is_link_local() =>
        {
            2
        }
        TransportAddr::Ip(std::net::SocketAddr::V4(_)) => 1,
        TransportAddr::Ip(_) => 3,
        _ => 0,
    });
    all.into_iter()
}

/// What may be called of an address that comes from another computer, whether it is its own or somebody else's.
pub(crate) fn possible(addr: EndpointAddr, relays: &HashSet<RelayUrl>, most: usize) -> EndpointAddr {
    let id = addr.id;
    let allowed = |addr: &TransportAddr| match addr {
        TransportAddr::Relay(url) => relays.contains(url),
        TransportAddr::Ip(at) => {
            let ip = at.ip();
            let one = !ip.is_multicast() && !ip.is_unspecified() && ip != std::net::Ipv4Addr::BROADCAST;
            one && at.port() >= 1024 // Below are the well-known services, which could be made to answer.
        }
        _ => false,
    };
    EndpointAddr::from_parts(id, best_first(addr).filter(allowed).take(most))
}

/// Where a computer said it was, and where another one saw it.
pub(crate) const ADDRESS: &str = "address";
pub(crate) const HINT: &str = "hint";

pub(crate) fn address_at(store: &Store, kind: &str, id: &str, relays: &HashSet<RelayUrl>) -> Option<EndpointAddr> {
    let saved = store.meta(&format!("{kind}:{id}")).ok()??;
    // Checked again, because an older AgentMind kept whatever it was told.
    Some(possible(serde_json::from_str(&saved).ok()?, relays, MAX_ADDRESSES))
}

/// Only helps to find the computer again, so a failure here stops nothing.
pub(crate) fn keep_address(store: &Store, id: &str, addr: &EndpointAddr) {
    if let Ok(addr) = serde_json::to_string(addr)
        && let Err(e) = store.set_meta(&format!("{ADDRESS}:{id}"), &addr)
    {
        eprintln!("agentmind: the address of a teammate was not saved: {e}");
    }
}
