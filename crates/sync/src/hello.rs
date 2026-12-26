//! Finds computers with small messages of our own, for networks and firewalls that mDNS does not get through. They go to
//! everyone at once, to each address near this one, and again to each computer that was heard. A firewall lets in the
//! answers to what its own computer sent, so it is enough when one of the two is open. They say what mDNS says as well.

use crate::contact::possible;
use crate::nearby::{MAX_CALLS, MAX_SEEN, Seen};
use agentmind::store::held;
use iroh::{Endpoint, EndpointAddr, EndpointId, TransportAddr};
use netdev::ipnet::Ipv4Net;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};

/// Where every AgentMind that looks can be reached. No other program is known to use it.
pub(crate) const PORT: u16 = 28463;
const MARK: &[u8] = b"agentmind/hello/1 ";
const LONGEST: usize = 1024;
/// So many addresses are asked with each beat. The system forgets some when it still looks for too many of them.
const AT_ONCE: usize = 16;
const BEAT: Duration = Duration::from_millis(200);
/// How many beats until all are asked again, those that were heard, and the one that is called.
const SWEEP: usize = 75;
const AGAIN: usize = 10;
const CALL: usize = 5;
const SILENT: Duration = Duration::from_secs(15);
const MAX_NETWORKS: usize = 8;
/// No program answers to this. A connection with it only makes the own firewall let the other computer in.
pub(crate) const OPEN: &[u8] = b"agentmind/open/1";

#[derive(Serialize, Deserialize)]
struct Hello {
    id: EndpointId,
    /// Where this looking takes connections.
    port: u16,
    name: String,
    /// It wants to hear the same from the other one.
    asks: bool,
    /// The computer that it calls now.
    calls: Option<EndpointId>,
}

fn read(message: &[u8]) -> Option<Hello> {
    serde_json::from_slice(message.strip_prefix(MARK)?).ok()
}

/// What the last looking tried and heard, for a person to send when it finds nothing. It has no names of computers, no keys
/// and no whole addresses. Each line stands in it once, so nobody on the network can make it grow.
#[derive(Clone, Default)]
pub(crate) struct Log(Option<Arc<Mutex<Written>>>, Option<Instant>);

/// The file, and the lines that stand in it.
type Written = (File, HashSet<String>);

impl Log {
    /// The one before is replaced. Without a file, looking still works.
    pub(crate) fn new(path: &Path) -> Self {
        let log = Self(
            File::create(path).ok().map(|file| Arc::new(Mutex::new((file, HashSet::new())))),
            Some(Instant::now()),
        );
        log.say(format!("AgentMind {} on {} looks for computers", env!("CARGO_PKG_VERSION"), std::env::consts::OS));
        log
    }

    pub(crate) fn say(&self, line: String) {
        let (Some(log), Some(begun)) = (&self.0, self.1) else { return };
        let (file, said) = &mut *held(log);
        if said.len() < 300 && !said.contains(&line) {
            let _ = writeln!(file, "{:6.1} s  {line}", begun.elapsed().as_secs_f32());
            said.insert(line);
        }
    }
}

/// A network that this computer is in.
#[derive(Clone)]
pub(crate) struct Net {
    /// What the system calls the way to it, such as "Wi-Fi" or "en0".
    on: String,
    pub(crate) at: Ipv4Net,
}

/// The IPv4 networks that this computer is in, without tunnels. Asks the system, which can take a moment.
// shortcut: IPv4 only, as mDNS here. Send to ff02::1 as well when a network without IPv4 needs it.
pub(crate) async fn networks(log: Log) -> Vec<Net> {
    let ask = move || {
        let mut nets = Vec::new();
        for one in netdev::get_interfaces().into_iter().filter(|one| one.is_up() && !one.is_loopback()) {
            let on = one.friendly_name.clone().unwrap_or_else(|| one.name.clone());
            for at in one.ipv4.iter().copied() {
                let used = !one.is_point_to_point() && at.prefix_len() < 31 && nets.len() < MAX_NETWORKS;
                let place = if at.addr().is_private() || at.addr().is_link_local() {
                    at.trunc().to_string()
                } else {
                    "public addresses".into()
                };
                log.say(format!("{on}: {place}{}", if used { "" } else { ", not used" }));
                if used {
                    nets.push(Net { on: on.clone(), at });
                }
            }
        }
        if nets.is_empty() {
            log.say("No network to look in".into());
        }
        nets
    };
    spawn_blocking(ask).await.unwrap_or_default()
}

/// The addresses to ask one by one: the 256 around this computer, or its whole network when that is smaller. Only at home
/// or at work: a network with public addresses belongs to strangers.
fn around(nets: &[Net]) -> VecDeque<Ipv4Addr> {
    let own = nets.iter().map(|net| net.at).filter(|net| net.addr().is_private() || net.addr().is_link_local());
    let near = own.filter_map(|net| Some(Ipv4Net::new(net.addr(), net.prefix_len().max(24)).ok()?.hosts()));
    let mut near: Vec<_> = near.collect();
    // In turns, so that no network waits for another.
    (0..256).flat_map(|_| near.iter_mut().filter_map(Iterator::next).collect::<Vec<_>>()).collect()
}

/// The usual port. Without it, because AgentMind runs twice here, this one still hears the answers to what it asks.
pub(crate) async fn socket(log: &Log) -> std::io::Result<UdpSocket> {
    let bind = async |port| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).await;
    let mut bound = bind(PORT).await;
    for _ in 0..10 {
        if bound.is_ok() {
            break;
        }
        // The looking before this one is perhaps just ending.
        sleep(Duration::from_millis(100)).await;
        bound = bind(PORT).await;
    }
    let socket = if bound.is_ok() { bound } else { bind(0).await }?;
    log.say(format!(
        "Messages of our own: {}",
        if socket.local_addr()?.port() == PORT { "port 28463" } else { "another port, because 28463 is taken" }
    ));
    socket.set_broadcast(true)?;
    Ok(socket)
}

pub(crate) struct Greeter {
    pub(crate) endpoint: Endpoint,
    pub(crate) name: String,
    pub(crate) socket: UdpSocket,
    /// Where the others listen.
    pub(crate) port: u16,
    pub(crate) calling: watch::Receiver<Option<EndpointId>>,
    pub(crate) tell: mpsc::Sender<Seen>,
    pub(crate) log: Log,
}

impl Greeter {
    /// Until nobody wants to know any more.
    pub(crate) async fn run<N: Future<Output = Vec<Net>>>(self, networks: impl Fn(Log) -> N) -> Option<()> {
        let (me, port) = (self.endpoint.id(), self.endpoint.bound_sockets().iter().find(|at| at.is_ipv4())?.port());
        let (mut nets, mut to_ask) = (Vec::<Net>::new(), VecDeque::new());
        let mut heard: HashMap<EndpointId, (SocketAddr, Instant)> = HashMap::new();
        let (mut opening, mut opened) = (JoinSet::new(), HashSet::new());
        let (mut next, mut buffer) = (0, [0; LONGEST]);
        let mut clock = interval(BEAT);
        clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut blocked = system_blocks().await;
        if blocked {
            self.log.say("Windows Firewall lets nothing in for AgentMind. It can still find others".into());
        }
        self.tell.send(Seen::Blocked(blocked)).await.ok()?;
        loop {
            let calling = *self.calling.borrow();
            let hello = |to: Option<EndpointId>, asks| {
                let hello =
                    Hello { id: me, port, name: self.name.clone(), asks, calls: to.filter(|to| calling == Some(*to)) };
                [MARK, &serde_json::to_vec(&hello).unwrap_or_default()].concat()
            };
            tokio::select! {
                _ = clock.tick() => {
                    let beat = next;
                    next += 1;
                    if beat % SWEEP == 0 {
                        nets = networks(self.log.clone()).await;
                        if to_ask.is_empty() {
                            to_ask = around(&nets);
                        }
                    }
                    if beat % AGAIN == 0 {
                        let all = nets.iter().map(|net| {
                            let sent = self.socket.try_send_to(&hello(None, true), (net.at.broadcast(), self.port).into());
                            self.log.say(format!("{}: a message to everyone: {}", net.on, sent.as_ref().map_or_else(|e| e.to_string(), |_| "sent".into())));
                            sent.is_err_and(|e| e.kind() == ErrorKind::HostUnreachable)
                        });
                        let denied = all.collect::<Vec<_>>();
                        // A message to everyone looks for nobody, so only the missing permission can make it fail this way.
                        let now = denied.iter().all(|denied| *denied) && !denied.is_empty();
                        if cfg!(target_os = "macos") && now != blocked {
                            blocked = now;
                            self.tell.send(Seen::Blocked(blocked)).await.ok()?;
                        }
                        let silent: Vec<_> = heard.extract_if(|_, (_, at)| at.elapsed() > SILENT).collect();
                        for (id, _) in silent {
                            self.tell.send(Seen::Silent(id)).await.ok()?;
                        }
                    }
                    for (id, (at, _)) in &heard {
                        if beat % if calling == Some(*id) { CALL } else { AGAIN } == 0 {
                            let _ = self.socket.try_send_to(&hello(Some(*id), true), *at);
                        }
                    }
                    for ip in to_ask.drain(..AT_ONCE.min(to_ask.len())) {
                        let sent = self.socket.try_send_to(&hello(None, true), (ip, self.port).into());
                        let on = nets.iter().find(|net| net.at.contains(&ip)).map_or("", |net| &net.on);
                        self.log.say(format!("{on}: messages to single addresses: {}", sent.map_or_else(|e| e.to_string(), |_| "sent".into())));
                    }
                }
                got = self.socket.recv_from(&mut buffer) => {
                    let Ok((length, from)) = got else {
                        // Windows says here that somebody did not take an earlier message.
                        sleep(Duration::from_millis(1)).await;
                        continue;
                    };
                    let SocketAddr::V4(at) = from else { continue };
                    let Some(there) = read(&buffer[..length]).filter(|there| there.id != me) else { continue };
                    let known = heard.contains_key(&there.id);
                    let Some(net) = nets.iter().find(|net| net.at.contains(at.ip())) else {
                        self.log.say("A computer in no network of this one was heard and left out".into());
                        continue;
                    };
                    if !known && heard.len() >= MAX_SEEN {
                        continue;
                    }
                    self.log.say(format!("{}: heard a computer that {}", net.on, if there.asks { "asks" } else { "answers" }));
                    let addr = EndpointAddr::from_parts(there.id, [TransportAddr::Ip((*at.ip(), there.port).into())]);
                    let addr = possible(addr, &HashSet::new(), 1);
                    if addr.addrs.is_empty() {
                        continue;
                    }
                    heard.insert(there.id, (from, Instant::now()));
                    if there.asks {
                        let _ = self.socket.try_send_to(&hello(Some(there.id), false), from);
                    }
                    if there.calls == Some(me) && opening.len() < MAX_CALLS && opened.insert(there.id) {
                        self.log.say(format!("{}: called, and lets the caller through the firewall", net.on));
                        opening.spawn(open(self.endpoint.clone(), addr.clone()));
                    }
                    self.tell.send(Seen::Heard(addr, there.name)).await.ok()?;
                }
                Some(done) = opening.join_next(), if !opening.is_empty() => {
                    opened.remove(&done.ok()?);
                }
                () = self.tell.closed() => return None,
            }
        }
    }
}

/// Lets a computer that calls this one through the firewall of this one.
pub(crate) async fn open(endpoint: Endpoint, addr: EndpointAddr) -> EndpointId {
    let id = addr.id;
    let _ = timeout(Duration::from_secs(3), endpoint.connect(addr, OPEN)).await;
    id
}

/// Whether the system is known to keep messages from this program, before any was sent.
async fn system_blocks() -> bool {
    #[cfg(windows)]
    return spawn_blocking(|| firewall_blocks().unwrap_or(false)).await.unwrap_or(false);
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
fn firewall_blocks() -> Option<bool> {
    let policy = windows_registry::LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy")
        .ok()?;
    let on = |profile| policy.open(profile).and_then(|profile| profile.get_u32("EnableFirewall")).unwrap_or(1) != 0;
    if !on("StandardProfile") && !on("PublicProfile") {
        return Some(false);
    }
    let rules: Vec<String> =
        policy.open("FirewallRules").ok()?.values().ok()?.filter_map(|(_, rule)| rule.try_into().ok()).collect();
    Some(!lets_in(&rules, std::env::current_exe().ok()?.to_str()?))
}

/// Whether the rules of Windows Firewall let messages in for a program: one allows it, and none forbids it.
// shortcut: it does not look at the kind of network, compare `Profile` when a rule for the wrong one misleads somebody.
#[cfg(any(windows, test))]
fn lets_in(rules: &[String], program: &str) -> bool {
    let action = |rule: &String| {
        let parts: HashMap<String, String> = rule
            .split('|')
            .filter_map(|part| part.split_once('='))
            .map(|(name, is)| (name.to_lowercase(), is.to_lowercase()))
            .collect();
        let is = |name: &str, wanted: &str| parts.get(name).is_some_and(|is| *is == wanted.to_lowercase());
        let ours = is("app", program)
            && is("dir", "in")
            && is("active", "true")
            && (is("protocol", "17") || !parts.contains_key("protocol"));
        ours.then(|| is("action", "allow"))
    };
    let actions: Vec<bool> = rules.iter().filter_map(action).collect();
    !actions.is_empty() && actions.into_iter().all(|allows| allows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nearby::way;

    fn net(text: &str) -> Net {
        Net { on: "Made up".into(), at: text.parse().unwrap() }
    }

    #[tokio::test]
    async fn the_log_has_each_line_once_and_an_end() {
        let path = std::env::temp_dir().join(format!("agentmind-finding-{}.log", std::process::id()));
        let log = Log::new(&path);
        for i in 0..1000 {
            log.say("the same".into());
            log.say(format!("line {i}"));
        }
        let all = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((all.lines().count(), all.matches("the same").count()), (300, 1));
        Log::default().say("no file".into());
    }

    #[test]
    fn only_addresses_near_this_computer_are_asked() {
        let all = |nets: &[&str]| around(&nets.iter().map(|text| net(text)).collect::<Vec<_>>());
        let home = all(&["192.168.1.7/24"]);
        assert_eq!(
            (home.len(), home[0].to_string(), home[253].to_string()),
            (254, "192.168.1.1".into(), "192.168.1.254".into())
        );
        let large = all(&["10.4.7.9/8"]);
        assert!(large.len() == 254 && large.iter().all(|ip| ip.octets()[..3] == [10, 4, 7]));
        assert_eq!(all(&["192.168.1.9/29"]).len(), 6);
        assert!(all(&["8.8.8.8/24", "100.64.0.3/10"]).is_empty());
        // Two networks take turns.
        assert_eq!(all(&["192.168.1.7/24", "10.0.0.2/30"])[1].to_string(), "10.0.0.1");
    }

    #[test]
    fn a_rule_of_the_firewall_counts_for_its_program_only() {
        let program = r"C:\Made Up\AgentMind.exe";
        let rule = |action: &str, protocol: &str, app: &str| {
            format!(r"v2.32|Action={action}|Active=TRUE|Dir=In|Protocol={protocol}|Profile=Public|App={app}|Name=x|")
        };
        let lets_in = |rules: &[String]| super::lets_in(rules, program);
        assert!(!lets_in(&[]) && !lets_in(&[rule("Allow", "17", r"C:\other.exe"), rule("Allow", "6", program)]));
        assert!(lets_in(&[rule("Allow", "17", r"c:\made up\agentmind.EXE"), rule("Block", "17", r"C:\other.exe")]));
        assert!(!lets_in(&[rule("Allow", "17", program), rule("Block", "17", program)]));
        assert!(!lets_in(&[rule("Allow", "17", program).replace("TRUE", "FALSE")]));
    }

    #[test]
    fn only_a_hello_is_read() {
        assert!(
            read(b"").is_none()
                && read(MARK).is_none()
                && read(b"agentmind/hello/1 {}").is_none()
                && read(b"agentmind/hello/2 {}").is_none()
        );
    }

    /// One asks the other, and the answer is enough for both. The name and the key of nobody else are told.
    #[tokio::test]
    async fn one_question_makes_both_known_and_a_call_opens_the_way() {
        let here = async |_| vec![net("127.0.0.1/32")];
        let start = async |port: Option<u16>| {
            let endpoint = way().unwrap().clear_ip_transports().bind_addr("127.0.0.1:0").unwrap().bind().await.unwrap();
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let at = socket.local_addr().unwrap().port();
            let ((tell, seen), (call, calling)) = (mpsc::channel(64), watch::channel(None));
            // Without a port it asks nobody, as behind a firewall that keeps everything in.
            let greeter = Greeter {
                endpoint: endpoint.clone(),
                name: "Made up".into(),
                socket,
                port: port.unwrap_or(9),
                calling,
                tell,
                log: Log::default(),
            };
            tokio::spawn(async move { greeter.run(here).await });
            (endpoint, at, seen, call)
        };
        let (ana, at, mut by_ana, _quiet) = start(None).await;
        let (ben, _, mut by_ben, call) = start(Some(at)).await;
        let sees = async |seen: &mut mpsc::Receiver<Seen>, other: &Endpoint| {
            let heard = async {
                loop {
                    if let Seen::Heard(addr, name) = seen.recv().await.unwrap() {
                        assert_eq!((addr.id, name.as_str()), (other.id(), "Made up"));
                        assert_eq!(addr.ip_addrs().copied().collect::<Vec<_>>(), other.bound_sockets());
                        return;
                    }
                }
            };
            timeout(Duration::from_secs(20), heard).await.unwrap();
        };
        sees(&mut by_ana, &ben).await;
        sees(&mut by_ben, &ana).await;
        call.send_replace(Some(ana.id()));
        let keep = tokio::spawn(async move { while by_ana.recv().await.is_some() {} });
        let other = tokio::spawn(async move { while by_ben.recv().await.is_some() {} });
        let opened = timeout(Duration::from_secs(20), ben.accept()).await.unwrap().unwrap();
        assert!(opened.await.is_err(), "nothing answers to it");
        keep.abort();
        other.abort();
    }
}
