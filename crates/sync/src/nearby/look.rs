//! The ten minutes in which a person looks for computers: the list, the presses, and the one attempt that can run.

use super::find::{Finder, Seen, find, way};
use super::talk::{Line, Talk, greet};
use super::{BUSY, Found, Looking, MAX_ROWS, Over, Press, Shown, Step, TIMES, Times, Why, shown_name};
use crate::contact::possible;
use crate::hello::Log;
use crate::{MAX_ADDRESSES, Res, Team};
use agentmind::store::held;
use iroh::{Endpoint, EndpointAddr, EndpointId};
use std::collections::HashSet;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

/// Connections that have not said their name yet.
pub(crate) const MAX_CALLS: usize = 8;

struct Row {
    id: EndpointId,
    name: String,
    addr: Option<EndpointAddr>,
    /// Where the other way to find computers saw it.
    heard: Option<EndpointAddr>,
}

struct Attempt {
    with: EndpointId,
    codes: mpsc::UnboundedSender<String>,
    work: Pin<Box<dyn Future<Output = Step> + Send>>,
}

impl Team {
    /// Shows this computer to everyone on the same network, and finds those that look too.
    pub async fn look_nearby(self: &Arc<Self>) -> Res<Looking> {
        let endpoint = way()?.bind().await?;
        let name = shown_name(&self.name().await?);
        let path = self.data.join("finding.log");
        let log = tokio::task::spawn_blocking(move || Log::new(&path)).await?;
        let finder = find(endpoint.clone(), name, log);
        Ok(self.look(endpoint, finder, TIMES))
    }

    pub(crate) fn look(self: &Arc<Self>, endpoint: Endpoint, finder: Finder, times: Times) -> Looking {
        let (presses, pressed) = mpsc::unbounded_channel();
        let shown = Arc::new(Shown::default());
        let look = Look {
            team: self.clone(),
            endpoint,
            shown: shown.clone(),
            times,
            rows: Vec::new(),
            joined: Vec::new(),
            crossed: None,
            declined: false,
            crowded: false,
            blocked: false,
            log: finder.log.clone(),
            team_names: Vec::new(),
        };
        tokio::spawn(look.run(finder, pressed));
        Looking { team: self.clone(), shown, presses }
    }
}

struct Look {
    team: Arc<Team>,
    endpoint: Endpoint,
    shown: Arc<Shown>,
    times: Times,
    rows: Vec<Row>,
    /// Those that this looking already connected. They are not offered again.
    joined: Vec<EndpointId>,
    /// The computer that this one calls, which called at the same moment.
    crossed: Option<(Line, usize)>,
    /// The person cancelled a call. A stranger could go on calling, so nobody else can call until the next looking.
    declined: bool,
    crowded: bool,
    blocked: bool,
    log: Log,
    team_names: Vec<String>,
}

impl Look {
    async fn run(mut self, finder: Finder, mut pressed: mpsc::UnboundedReceiver<Press>) {
        let (mut finder, mut attempt, mut over) = (Some(finder), None::<Attempt>, None);
        let mut greeting = JoinSet::new();
        let (mut left, mut closed, end) = (false, false, Instant::now() + self.times.visible);
        let mut changes = self.team.changes();
        self.read_names().await;
        while !left || attempt.is_some() {
            tokio::select! {
                press = pressed.recv(), if !left => match press {
                    Some(Press::Connect(id)) if attempt.is_none() => attempt = self.start(&id),
                    Some(Press::Connect(_)) => {}
                    Some(Press::Code(code)) => drop(attempt.as_ref().map(|attempt| attempt.codes.send(code))),
                    _ if self.shown.connecting() => {}
                    Some(Press::Cancel) => {
                        self.declined |= matches!(held(&self.shown.now).step, Step::Showing { .. });
                        attempt = None;
                        self.ended(Step::Looking);
                    }
                    None => attempt = None,
                },
                Some(seen) = async { finder.as_mut()?.seen.recv().await }, if finder.is_some() => match seen {
                    Seen::There(addr, name) => {
                        if addr.id != self.endpoint.id() {
                            self.log.say("mDNS: heard a computer".into());
                        }
                        self.found(addr, &name, false);
                    }
                    Seen::Heard(addr, name) => self.found(addr, &name, true),
                    Seen::Silent(id) => self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| row.heard = None),
                    Seen::Blocked(blocked) => self.blocked = blocked,
                    Seen::Gone(id) => self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| row.addr = None),
                    Seen::Nobody { crowded } => {
                        self.crowded |= crowded;
                        self.rows.iter_mut().for_each(|row| row.addr = None);
                    }
                    Seen::Broken(why) => over = Some(Over::Broken(why)),
                },
                Some(incoming) = self.endpoint.accept(), if over.is_none() => {
                    if greeting.len() < MAX_CALLS { drop(greeting.spawn(greet(incoming))) } else { incoming.refuse() }
                }
                Some(called) = greeting.join_next(), if !greeting.is_empty() => {
                    if let Ok(Some((line, size))) = called && let Some((line, size)) = self.called(line, size, &attempt) {
                        // If both pressed Connect, this one's own call ends.
                        attempt = Some(self.answer(line, size));
                    }
                }
                step = async { attempt.as_mut().expect("asked only with one").work.as_mut().await }, if attempt.is_some() => {
                    let with = attempt.take().map(|attempt| attempt.with);
                    // When both pressed Connect, perhaps only the call of the other one gets through.
                    let called = self.crossed.take().filter(|(line, _)| step == Step::Failed(Why::NoAnswer) && line.conn.close_reason().is_none());
                    if let Some(id) = with.filter(|_| matches!(step, Step::Connected { .. })) {
                        self.joined.push(id);
                        self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| (row.addr, row.heard) = (None, None));
                    }
                    match called {
                        Some((line, size)) => attempt = Some(self.answer(line, size)),
                        None => self.ended(step),
                    }
                }
                _ = sleep_until(end), if over.is_none() => over = Some(Over::Time),
                Ok(()) = changes.changed() => self.read_names().await,
            }
            left = left || pressed.is_closed() && pressed.is_empty();
            if left && !self.shown.connecting() {
                attempt = None;
            }
            if attempt.is_none() && self.shown.used_up() {
                over = over.or(Some(Over::Attempts));
            }
            if over.is_some() || left {
                finder = None;
                greeting.abort_all();
                self.rows.clear();
                if attempt.is_none() && !closed {
                    closed = true;
                    let endpoint = self.endpoint.clone();
                    tokio::spawn(async move { endpoint.close().await });
                }
            }
            let with = attempt.as_ref().map(|attempt| attempt.with);
            if let Some(finder) = &finder {
                let calling = with.filter(|_| matches!(held(&self.shown.now).step, Step::Calling(_)));
                finder.calling.send_if_modified(|now| std::mem::replace(now, calling) != calling);
            }
            self.rows.retain(|row| row.addr.is_some() || row.heard.is_some() || with == Some(row.id));
            self.show(&over);
        }
    }

    fn show(&self, over: &Option<Over>) {
        let mut now = held(&self.shown.now);
        let found = |row: &Row| Found {
            id: row.id.to_string(),
            name: row.name.clone(),
            same_name: self.team_names.contains(&row.name),
        };
        now.found = self.rows.iter().take(MAX_ROWS).map(found).collect();
        now.full = self.crowded || self.rows.len() > MAX_ROWS;
        now.blocked = self.blocked;
        now.over.clone_from(over);
    }

    async fn read_names(&mut self) {
        let names = self
            .team
            .db(|s| s.peers()?.into_iter().map(|p| Ok(shown_name(&s.given_name(&p.id)?.unwrap_or(p.name)))).collect());
        match names.await {
            Ok(names) => self.team_names = names,
            // Those from before still warn of a computer that has the name of another one.
            Err(e) => self.log.say(format!("Could not read the names in the team: {e}")),
        }
    }

    fn found(&mut self, addr: EndpointAddr, name: &str, heard: bool) {
        if addr.id == self.endpoint.id() || self.joined.contains(&addr.id) {
            return;
        }
        // Anybody can announce an address, so not every one is called. No relay is needed here.
        let addr = possible(addr, &HashSet::new(), MAX_ADDRESSES);
        // The name stays, or a row could turn into somebody else.
        let ix = self.rows.iter().position(|row| row.id == addr.id).unwrap_or_else(|| {
            self.rows.push(Row { id: addr.id, name: shown_name(name), addr: None, heard: None });
            self.rows.len() - 1
        });
        let row = &mut self.rows[ix];
        *if heard { &mut row.heard } else { &mut row.addr } = Some(addr);
    }

    /// A computer calls. Returns it if it gets a code now. When this one calls that one too, the call of the smaller key
    /// counts, so that both choose the same.
    fn called(&mut self, line: Line, size: usize, attempt: &Option<Attempt>) -> Option<(Line, usize)> {
        if attempt.is_none() && !self.declined {
            return Some((line, size));
        }
        let id = line.conn.remote_id();
        let crossing = attempt.as_ref().is_some_and(|attempt| attempt.with == id)
            && matches!(held(&self.shown.now).step, Step::Calling(_));
        if crossing && id < self.endpoint.id() {
            return Some((line, size));
        }
        if crossing && self.crossed.is_none() {
            self.crossed = Some((line, size));
        } else {
            line.conn.close(BUSY, b"");
        }
        None
    }

    fn start(&self, id: &str) -> Option<Attempt> {
        let id = id.parse().ok()?;
        let row = self.rows.iter().find(|row| row.id == id).filter(|row| row.addr.is_some() || row.heard.is_some())?;
        let addr = EndpointAddr::from_parts(
            id,
            [&row.heard, &row.addr].into_iter().flatten().flat_map(|addr| addr.addrs.clone()),
        );
        self.shown.step(Step::Calling(id.to_string()));
        Some(self.attempt(id, |talk| Box::pin(talk.call(addr))))
    }

    fn answer(&mut self, line: Line, there: usize) -> Attempt {
        self.crossed = None;
        self.shown.step(Step::Looking);
        self.attempt(line.conn.remote_id(), |talk| Box::pin(talk.answer(line, there)))
    }

    fn attempt(
        &self,
        with: EndpointId,
        work: impl FnOnce(Talk) -> Pin<Box<dyn Future<Output = Step> + Send>>,
    ) -> Attempt {
        let (codes, typed) = mpsc::unbounded_channel();
        let talk = Talk {
            team: self.team.clone(),
            endpoint: self.endpoint.clone(),
            shown: self.shown.clone(),
            times: self.times,
            typed,
        };
        Attempt { with, codes, work: work(talk) }
    }

    fn ended(&mut self, step: Step) {
        self.crossed = None;
        match &step {
            Step::Connected { .. } => self.log.say("Connecting: done".into()),
            // Its text can have names.
            Step::Failed(Why::NotJoined(_)) => {
                self.log.say("Connecting: the code was right, but it did not join".into())
            }
            Step::Failed(why) => self.log.say(format!("Connecting: {why:?}")),
            _ => {}
        }
        self.shown.step(step);
    }
}
