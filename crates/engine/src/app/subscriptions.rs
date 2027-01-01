use super::accounts::Whose;
use super::{App, HERE, Login, Reply, hide, text};
use crate::graph::Agent;
use agentmind::live;
use agentmind::store::held;
use agentmind::usage::{self, Limit};
use agentmind::usage_by_time;
use agentmind_messaging::accounts;
use rusqlite::{Connection, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Debug)]
pub struct Allowance {
    pub agent: Agent,
    /// Whose it is, when the agent has several accounts on this computer.
    pub account: Option<Login>,
    /// In seconds since 1970.
    pub at: i64,
    /// The shortest one first.
    pub windows: Vec<Span>,
}

impl Allowance {
    /// As `usage_by_time::Part` names the same one.
    pub fn provider(&self) -> String {
        let agent = self.agent.name();
        self.account.as_ref().map_or(agent.into(), |account| format!("{agent}/{}", account.name))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Span {
    /// How long it is. 0 for a limit of money.
    pub minutes: i64,
    /// In percent. None when it began anew since then.
    pub used: Option<i64>,
    /// When it begins anew, or did: in seconds since 1970, and the local time as `2026-01-31 14:05`.
    pub until: Option<(i64, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Other {
    pub login: Login,
    /// It has nothing left until then: the local time, as in `Span`.
    pub full: Option<String>,
}

/// How long an answer is good for. Asking often can end a login.
pub(super) const GOOD: Duration = Duration::from_secs(5 * 60);
pub(super) static ASKED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

impl App {
    /// The other accounts that can go on with a session, on its device: first the one with the most left, and last those with
    /// nothing. `own` is as in `Login::id`. Only looks at what is in memory, so the window's thread can call it.
    pub fn others(&self, session: &str, agent: Agent, own: Option<&str>) -> Vec<Other> {
        let mut all = self.logins(session, agent);
        all.retain(|other| other.login.id.as_deref() != own);
        all
    }

    /// The same with the one that the session has.
    pub fn logins(&self, session: &str, agent: Agent) -> Vec<Other> {
        let computer = self.on(session).map_or(HERE.to_string(), |(computer, _)| computer);
        self.by_room(&computer, self.accounts_for(session, agent), agent)
    }

    /// Those of a device, for a new task there.
    pub fn logins_on(&self, computer: &str, agent: Agent) -> Vec<Other> {
        self.by_room(computer, self.accounts_on(computer, agent), agent)
    }

    /// What a new task on a device takes instead of the account chosen last, and why. Only looks at what is in memory.
    pub fn instead_on(&self, computer: &str, agent: Agent, last: Option<&str>) -> Option<(String, Login)> {
        let mut logins = self.accounts_on(computer, agent);
        logins.retain(|login| !login.empty);
        instead(logins, held(&self.left).get(computer).map_or(&[], |left| left), agent, last, live::now())
    }

    fn by_room(&self, computer: &str, mut logins: Vec<Login>, agent: Agent) -> Vec<Other> {
        logins.retain(|login| !login.empty);
        by_room(logins, held(&self.left).get(computer).map_or(&[], |left| left), agent, live::now())
    }

    /// Only for an agent with several accounts: one that nothing was sent to says it nowhere else. Asks also whose an account
    /// is that nobody asked yet. Only when the person looks. Takes seconds, and returns whether somebody was asked.
    pub fn ask_limits(&self) -> bool {
        let several = |agent| Some((agent, self.accounts(agent))).filter(|(_, logins)| logins.len() > 1);
        let all = self.may_read().into_iter().filter_map(several);
        let all = all.flat_map(|(agent, logins)| logins.into_iter().map(move |login| (agent, login)));
        let (new, all): (Vec<_>, Vec<_>) = all.partition(|(_, login)| login.whose == Whose::NotAsked);
        std::thread::scope(|scope| {
            for (agent, login) in &new {
                scope.spawn(|| {
                    if let Err(e) = self.signed_in(*agent, login.id.as_deref(), false) {
                        eprintln!("agentmind: {} did not say who is signed in: {}", agent.name(), hide(&e));
                    }
                });
            }
        });
        // `signed_in` asked for those of the new ones.
        let all = all.into_iter().filter(|(agent, _)| accounts::says_usage(*agent));
        let due = |(agent, login): &(Agent, Login)| {
            let (key, mut asked) = (login.id.as_deref().unwrap_or(agent.name()), held(&ASKED));
            let due = !login.empty && asked.get(key).is_none_or(|last| last.elapsed() > GOOD);
            if due {
                asked.insert(key.into(), Instant::now());
            }
            due
        };
        let due: Vec<_> = all.filter(due).collect();
        let asked = !due.is_empty() || !new.is_empty();
        std::thread::scope(|scope| {
            for (agent, login) in &due {
                scope.spawn(|| {
                    if let Err(e) = self.ask_limit(*agent, login.id.as_deref()) {
                        eprintln!("agentmind: {} did not say what is left: {}", agent.name(), hide(&e));
                    }
                });
            }
        });
        if asked
            && let Ok(graph) = self.graph()
            && let Ok(left) = self.subscriptions_on(&graph.adder().conn, None)
        {
            held(&self.left).insert(HERE.into(), left);
        }
        asked
    }

    pub(super) fn ask_limit(&self, agent: Agent, id: Option<&str>) -> Reply<()> {
        let account = self.account(agent, id)?;
        let answer = accounts::usage(agent, account.as_ref().map(|account| &*account.folder)).map_err(text)?;
        usage::answered(&mut self.graph()?.adder().conn, agent, account, &answer).map_err(text)
    }

    /// What the last overview knew of the limits of this computer and the connected ones that are online. Asks nobody and
    /// reads no file, so the window's thread can call it.
    pub fn known_left(&self) -> Vec<Allowance> {
        held(&self.left).values().flatten().cloned().collect()
    }

    /// By the number of the computer, as in `usage`.
    pub fn subscriptions(&self) -> Reply<Vec<(i64, Allowance)>> {
        let store = self.graph()?.adder();
        let computers = store.computers().map_err(text)?;
        let mut left: Vec<_> =
            self.subscriptions_on(&store.conn, None)?.into_iter().map(|left| (usage_by_time::HERE, left)).collect();
        for near in self.team.near() {
            if let Some((n, _)) = computers.iter().find(|(_, (id, _))| *id == near.peer.id) {
                left.extend(
                    self.subscriptions_on(&store.conn, Some(&near.peer.id))?.into_iter().map(|left| (*n, left)),
                );
            }
        }
        Ok(left)
    }

    /// `computer` is None for this one. Nothing of another one while that is offline.
    pub(super) fn subscriptions_on(&self, conn: &Connection, computer: Option<&str>) -> Reply<Vec<Allowance>> {
        let limits = match computer {
            None => usage::limits(conn).map_err(text)?,
            Some(id) => {
                let near = self.team.one(id).filter(|near| near.link.online());
                near.map(|near| near.live.limits.into_iter().take(100).map(Limit::checked).collect())
                    .unwrap_or_default()
            }
        };
        let logins = |agent| (agent, self.accounts_on(computer.unwrap_or(HERE), agent));
        read(conn, limits, &Agent::ALL.map(logins)).map_err(text)
    }
}

fn by_room(logins: Vec<Login>, left: &[Allowance], agent: Agent, now: i64) -> Vec<Other> {
    let mut all: Vec<_> = logins
        .into_iter()
        .map(|login| {
            let room = room(left, agent, login.id.as_deref(), now);
            let full = room.as_ref().and_then(|(full, _)| full.clone());
            // One that nobody knows anything about comes after those that surely have something left.
            let used = room.map_or(100, |(_, used)| used);
            (full.as_ref().map(|(until, _)| *until), used, Other { login, full: full.map(|(_, at)| at) })
        })
        .collect();
    all.sort_by_key(|(full, used, _)| (*full, *used));
    all.into_iter().map(|(.., other)| other).collect()
}

/// Of the account `id`, as in `Login::id`: until when it is full, and the most used in percent of its running limits. None
/// where nothing is known.
fn room(left: &[Allowance], agent: Agent, id: Option<&str>, now: i64) -> Option<(Option<(i64, String)>, i64)> {
    let own = |left: &&Allowance| {
        left.agent == agent && left.account.as_ref().is_some_and(|account| account.id.as_deref() == id)
    };
    let windows = &left.iter().find(own)?.windows;
    let runs = |span: &&Span| span.minutes > 0 && span.until.as_ref().is_none_or(|(until, _)| *until > now);
    let running = || windows.iter().filter(runs);
    let full = running().filter(|span| span.used >= Some(100)).filter_map(|span| span.until.clone()).max();
    Some((full, running().filter_map(|span| span.used).max().unwrap_or(0)))
}

/// The account that a new task takes instead of `last`, as in `Login::id`, when that has less than a tenth left and another
/// has more, with the line that says why. Nothing where nothing is known.
fn instead(
    logins: Vec<Login>,
    left: &[Allowance],
    agent: Agent,
    last: Option<&str>,
    now: i64,
) -> Option<(String, Login)> {
    let left_of = |id: Option<&str>| room(left, agent, id, now).map(|(_, used)| 100 - used.min(100));
    let had = left_of(last).filter(|had| *had < 10)?;
    // Not the title: two accounts of one person have the same.
    let was = logins.iter().find(|login| login.id.as_deref() == last)?.name.clone();
    let best = by_room(logins, left, agent, now).into_iter().next()?.login;
    left_of(best.id.as_deref()).filter(|has| *has > had)?;
    Some((format!("{was} has {had}% left, so {} is chosen", best.name), best))
}

/// `limits` are sorted by agent and account, and `known` has the accounts of the same computer.
fn read(conn: &Connection, limits: Vec<Limit>, known: &[(Agent, Vec<Login>)]) -> Result<Vec<Allowance>> {
    let now = live::now();
    let mut clock = conn.prepare_cached("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')")?;
    let mut all: Vec<Allowance> = Vec::new();
    for limit in limits {
        let of = Agent::named(&limit.agent).map(|agent| (agent, None));
        let is = |login: &&Login| login.id.as_deref() == Some(&*limit.agent);
        let added = || known.iter().find_map(|(agent, all)| Some((*agent, all.iter().find(is)?.id.as_deref())));
        let Some((agent, id)) = of.or_else(added) else { continue };
        // With only one nobody has to know which one it is.
        let logins = known.iter().find(|(known, all)| *known == agent && all.len() > 1);
        let account = logins.and_then(|(_, all)| all.iter().find(|login| login.id.as_deref() == id)).cloned();
        let until = limit
            .until
            .map(|until| Ok::<_, rusqlite::Error>((until, clock.query_row([until], |r| r.get(0))?)))
            .transpose()?;
        let window = Span { minutes: limit.minutes, used: (!limit.is_over(now)).then_some(limit.used as i64), until };
        match all.last_mut().filter(|left| left.agent == agent && left.account == account) {
            Some(left) => left.windows.push(window),
            None => all.push(Allowance { agent, account, at: limit.at, windows: vec![window] }),
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_with_the_most_left_goes_on() {
        let login = |id: &str| Login { id: Some(id.into()), name: id.into(), ..Login::default() };
        let has = |id: &str, windows: &[(i64, i64, i64)]| Allowance {
            agent: Agent::Claude,
            account: Some(login(id)),
            at: 0,
            windows: windows
                .iter()
                .map(|&(minutes, used, until)| Span {
                    minutes,
                    used: Some(used),
                    until: (until > 0).then(|| (until, until.to_string())),
                })
                .collect(),
        };
        let left = [
            has("later", &[(300, 100, 2000), (10_080, 100, 9000)]),
            has("soon", &[(300, 100, 1500), (10_080, 8, 9000)]),
            has("half", &[(300, 3, 2000), (10_080, 49, 9000)]),
            has("anew", &[(300, 100, 900), (10_080, 20, 9000)]),
            // Its agent did not say when it begins anew.
            has("endless", &[(10_080, 60, 0)]),
            // Money that is used up stops no subscription.
            has("money", &[(300, 1, 2000), (0, 120, 9000)]),
        ];
        let logins = ["later", "soon", "unknown", "endless", "half", "anew", "money"].map(login).to_vec();
        let all = by_room(logins, &left, Agent::Claude, 1000);
        let all: Vec<_> = all.iter().map(|other| (&*other.login.name, other.full.as_deref())).collect();
        let free = ["money", "anew", "half", "endless", "unknown"].map(|name| (name, None));
        assert_eq!(all, [&free[..], &[("soon", Some("1500")), ("later", Some("9000"))]].concat());
    }

    #[test]
    fn a_new_task_leaves_an_account_with_less_than_a_tenth_left() {
        let login =
            |id: Option<&str>, name: &str| Login { id: id.map(Into::into), name: name.into(), ..Login::default() };
        let has = |id: Option<&str>, name: &str, used: i64| Allowance {
            agent: Agent::Codex,
            account: Some(login(id, name)),
            at: 0,
            windows: vec![Span { minutes: 300, used: Some(used), until: Some((2000, "2000".into())) }],
        };
        let logins = vec![login(None, "Ana Lee"), login(Some("team"), "Acme team"), login(Some("spare"), "Spare")];
        let left = [has(None, "Ana Lee", 96), has(Some("team"), "Acme team", 30), has(Some("spare"), "Spare", 91)];
        let instead = |last, left: &[Allowance]| instead(logins.clone(), left, Agent::Codex, last, 1000);
        let (why, login) = instead(None, &left).unwrap();
        assert_eq!((&*why, login.id.as_deref()), ("Ana Lee has 4% left, so Acme team is chosen", Some("team")));
        assert_eq!(instead(Some("team"), &left), None, "enough left");
        assert_eq!(instead(Some("spare"), &left).unwrap().1.id.as_deref(), Some("team"));
        assert_eq!(instead(None, &left[..1]), None, "nothing known of the others");
        assert_eq!(instead(None, &[]), None, "nothing known");
    }
}
