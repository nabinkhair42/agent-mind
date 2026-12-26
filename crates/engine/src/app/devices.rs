//! The computers of the team, and the agents and the name of this one.

use super::{AgentState, App, Computer, HERE, Invited, Link, Looking, Reach, Reply, THIS_COMPUTER, hide, text};
use crate::graph::Agent;
use crate::start::{VERSION, newer};
use agentmind_messaging as messaging;
use agentmind_sync::{Near, self as sync};
use std::path::Path;

impl App {
    /// This computer first, then the team. Only looks at what is in memory, so the window's thread can call it.
    pub fn computers(&self) -> Vec<Computer> {
        let here = Computer { id: HERE.into(), name: THIS_COMPUTER.into(), synced_at: String::new(), online: true, mine: true };
        let team = self.team.near().into_iter();
        let team = team.map(|Near { peer, link, mine, .. }| Computer {
            id: peer.id,
            name: peer.name,
            synced_at: peer.synced_at,
            online: link.online(),
            mine,
        });
        std::iter::once(here).chain(team).collect()
    }

    /// How this computer stands with one of the others. Only looks at what is in memory, like `computers`.
    pub fn link(&self, computer: &str) -> Link {
        if computer == HERE {
            return Link::Online;
        }
        self.team.near().into_iter().find(|near| near.peer.id == computer).map_or(Link::Connecting, |near| near.link)
    }

    /// What is older on another computer than here, as a sentence. Only looks at what is in memory, like `computers`.
    pub fn older(&self, computer: &str) -> Option<String> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(older)
    }

    /// Whether other computers can find this one. Only looks at what is in memory, like `computers`.
    pub fn reach(&self) -> Reach {
        self.team.reach()
    }

    /// Makes an invite that lets one computer join within ten minutes, while this engine runs. Without internet this takes
    /// 10 seconds, and `only_nearby` says what the invite cannot do.
    pub fn invite(&self) -> Reply<String> {
        self.team.change(async |team| team.invite().await)
    }

    /// What became of an invite made here.
    pub fn invited(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.invited(invite).await)
    }

    /// Ends an invite made here, and tells what became of it: a computer can have joined with it a moment ago.
    pub fn cancel_invite(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.cancel(invite).await)
    }

    /// Joins the team of the computer that made the invite, and returns that computer's name. Also brings two computers of
    /// a team together again that could not find each other.
    pub fn join(&self, invite: &str) -> Reply<String> {
        self.team.change(async |team| team.join(invite).await)
    }

    /// Looks for computers on the same network, and shows them this one, until the answer is dropped or ten minutes are over.
    pub fn look_nearby(&self) -> Reply<Looking> {
        self.team.with(async |team| team.look_nearby().await)
    }

    /// The name that everyone on the network sees meanwhile.
    pub fn nearby_name(&self) -> Reply<String> {
        self.name().map(|name| sync::shown_name(&name))
    }

    /// Breaks the connection to a computer until `reconnect`. It stays in the team, and what it sent stays here.
    pub fn disconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.disconnect(computer).await)
    }

    pub fn reconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.reconnect(computer).await)
    }

    /// Says that another computer belongs to the person here, or not any more. What it sends then counts as typed here.
    pub fn set_mine(&self, computer: &str, mine: bool) -> Reply<()> {
        self.team.change(async |team| team.set_mine(computer, mine).await)
    }

    /// Removes a computer from the whole team for good. What it already has cannot be taken back.
    pub fn remove(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.remove(computer).await)
    }

    /// What this computer has of an agent. Can take 10 seconds, but asks the agent's program at most every 5 seconds.
    pub fn agent(&self, agent: Agent) -> AgentState {
        let restart = self.agents.live().values().any(|s| s.agent == agent.name() && !s.can_send);
        match agentmind_messaging::agent(agent, restart && agent == Agent::Claude) {
            AgentState::Failed(why) => AgentState::Failed(hide(&why)),
            state => state,
        }
    }

    /// The agents that have worked on another computer, so they are installed there.
    pub fn agents_at(&self, computer: &str) -> Vec<Agent> {
        self.team.near().iter().filter(|near| near.peer.id == computer).flat_map(|near| near.live.agents.iter().filter_map(|name| Agent::named(name))).collect()
    }

    /// Adds AgentMind's add-on to Claude Code, or switches it on. Only after the person's click, because it changes their
    /// settings. `place` is as in `messaging::add_mod`. Returns when the open sessions have it, or after 15 seconds.
    pub fn add_claude_mod(&self, place: Option<(&Path, &Path)>) -> Reply<()> {
        messaging::add_mod(place).map_err(|e| hide(&text(e)))?;
        for _ in 0..10 {
            self.agents.wake();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if !self.agents.live().values().any(|s| s.agent == Agent::Claude.name() && !s.can_send) {
                break;
            }
        }
        Ok(())
    }

    /// As `messaging::move_mod`. Nothing to say when it fails: Settings show what the add-on needs.
    pub fn move_claude_mod(&self, folder: &Path, program: &Path) {
        let _ = messaging::move_mod(&self.folders.data, folder, program);
        self.renew_claude_mods();
        self.agents.wake();
    }

    /// As `messaging::renew_mods`. It writes a few small files, and without it only a stop and a choice of the model wait for
    /// the next start of those sessions.
    pub fn renew_claude_mods(&self) {
        let _ = messaging::renew_mods(&self.folders.data);
    }

    pub fn remove_claude_mod(&self) -> Reply<()> {
        let done = messaging::remove_mod().map_err(|e| hide(&text(e)));
        self.agents.wake();
        done
    }

    /// The name teammates see for this computer.
    pub fn name(&self) -> Reply<String> {
        let first = sync::first_name();
        sync::name(&self.graph()?.store(), first).map_err(text)
    }

    pub fn set_name(&self, name: &str) -> Reply<()> {
        sync::set_name(&self.graph()?.store(), name).map_err(text)?;
        self.team.tell();
        Ok(())
    }
}

/// A computer that has said what it does, but not its version, has one from before versions were told.
pub(super) fn older(near: &Near) -> Option<String> {
    let version = &near.live.version;
    match version.is_empty() {
        true => (near.link.online() && near.live.lists_and_moves).then(|| "It has an older AgentMind".into()),
        false => newer(VERSION, version).then(|| format!("It has the older AgentMind {version}")),
    }
}

/// Why a computer that is online does not know what the next prompt box asks.
pub(super) fn too_old(near: &Near) -> Option<String> {
    let old = near.link.online() && !near.live.lists_and_moves;
    old.then(|| format!("{} has an older AgentMind that cannot do this yet. Update it there first.", near.peer.name))
}
