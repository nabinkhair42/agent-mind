//! What is left of the subscriptions, on this computer and on the person's other ones.

use super::accounts::Accounts;
use super::{App, Login, Reply, hide, text};
use crate::graph::Agent;
use agentmind::live;
use agentmind::store::held;
use agentmind::usage::{self, Limit};
use agentmind::usage_by_time::HERE;
use agentmind_messaging::accounts;
use rusqlite::{Connection, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How much of the subscription of an agent is used, as it said it last.
#[derive(Clone, PartialEq, Debug)]
pub struct Allowance {
    pub agent: Agent,
    /// Whose it is, when the agent has several accounts on this computer.
    pub account: Option<Login>,
    /// When that was, in seconds since 1970.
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

/// One window of a subscription.
#[derive(Clone, PartialEq, Debug)]
pub struct Span {
    /// How long it is. 0 for a limit of money.
    pub minutes: i64,
    /// In percent. None when it began anew since then.
    pub used: Option<i64>,
    /// When it begins anew, or did: in seconds since 1970, and the local time as `2026-01-31 14:05`.
    pub until: Option<(i64, String)>,
}

/// How long an answer is good for. Asking often can end a login.
pub(super) const GOOD: Duration = Duration::from_secs(5 * 60);
/// When each account was asked, by its id or the name of its agent.
pub(super) static ASKED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

impl App {
    /// Where an agent has several accounts, asks its own program what is left of each: one that nothing was sent to says it
    /// nowhere else. Only when the person looks. Takes seconds, and returns whether somebody was asked.
    pub fn ask_limits(&self) -> bool {
        let several = |agent| Some((agent, self.accounts(agent))).filter(|(_, logins)| logins.len() > 1);
        let all = [Agent::Claude, Agent::Codex].into_iter().filter_map(several);
        let all = all.flat_map(|(agent, logins)| logins.into_iter().map(move |login| (agent, login)));
        let due = |(agent, login): &(Agent, Login)| {
            let (key, mut asked) = (login.id.as_deref().unwrap_or(agent.name()), held(&ASKED));
            let due = !login.empty && asked.get(key).is_none_or(|last| last.elapsed() > GOOD);
            if due {
                asked.insert(key.into(), Instant::now());
            }
            due
        };
        let due: Vec<_> = all.filter(due).collect();
        std::thread::scope(|scope| {
            for (agent, login) in &due {
                scope.spawn(|| {
                    if let Err(e) = self.ask_limit(*agent, login.id.as_deref()) {
                        eprintln!("agentmind: {} did not say what is left: {}", agent.name(), hide(&e));
                    }
                });
            }
        });
        !due.is_empty()
    }

    fn ask_limit(&self, agent: Agent, id: Option<&str>) -> Reply<()> {
        let account = self.account(agent, id)?;
        let answer = accounts::usage(agent, account.as_ref().map(|account| &*account.folder)).map_err(text)?;
        usage::answered(&mut self.graph()?.adder().conn, agent, account, &answer).map_err(text)
    }

    /// By the number of the computer, as in `usage`. A teammate's never comes here.
    pub fn subscriptions(&self) -> Reply<Vec<(i64, Allowance)>> {
        let store = self.graph()?.adder();
        let computers = store.computers().map_err(text)?;
        let mut left: Vec<_> = self.subscriptions_on(&store.conn, None)?.into_iter().map(|left| (HERE, left)).collect();
        for near in self.team.near() {
            if let Some((n, _)) = computers.iter().find(|(_, (id, _))| *id == near.peer.id) {
                left.extend(
                    self.subscriptions_on(&store.conn, Some(&near.peer.id))?.into_iter().map(|left| (*n, left)),
                );
            }
        }
        Ok(left)
    }

    /// `computer` is None for this one. Another one tells this only when the person there called this computer their own,
    /// and here it counts only when the person says the same.
    pub(super) fn subscriptions_on(&self, conn: &Connection, computer: Option<&str>) -> Reply<Vec<Allowance>> {
        let limits = match computer {
            None => usage::limits(conn).map_err(text)?,
            Some(id) => {
                let near =
                    self.team.near().into_iter().find(|near| near.peer.id == id && near.mine && near.link.online());
                near.map(|near| near.live.limits.into_iter().take(20).map(Limit::checked).collect()).unwrap_or_default()
            }
        };
        // Those of another computer never name an account.
        let known = computer.is_none().then(|| held(&self.accounts));
        read(conn, limits, known.as_deref()).map_err(text)
    }
}

/// `limits` are by agent and account.
fn read(conn: &Connection, limits: Vec<Limit>, known: Option<&Accounts>) -> Result<Vec<Allowance>> {
    let now = live::now();
    let mut clock = conn.prepare_cached("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')")?;
    let mut all: Vec<Allowance> = Vec::new();
    for limit in limits {
        let of = Agent::named(&limit.agent).map(|agent| (agent, None));
        let added = || known?.account(&limit.agent).map(|account| (account.agent, Some(&*account.id)));
        let Some((agent, id)) = of.or_else(added) else { continue };
        let account = known.and_then(|known| known.login(agent, id));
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
