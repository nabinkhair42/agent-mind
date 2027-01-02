use super::work::shown_path;
use super::{AgentState, App, Computer, HERE, Invited, Link, Looking, Reach, Reply, THIS_COMPUTER, hide, text};
use crate::graph::Agent;
use crate::start::{VERSION, newer};
use agentmind::team::Shared;
use agentmind_messaging as messaging;
use agentmind_sync::{self as sync, Near};
use std::path::Path;

impl App {
    /// This one first. Only looks at what is in memory, so the window's thread can call it.
    pub fn computers(&self) -> Vec<Computer> {
        let here = Computer { id: HERE.into(), name: THIS_COMPUTER.into(), synced_at: String::new(), online: true };
        let team = self.team.near().into_iter();
        let team = team.map(|Near { peer, link, .. }| Computer {
            id: peer.id,
            name: peer.name,
            synced_at: peer.synced_at,
            online: link.online(),
        });
        std::iter::once(here).chain(team).collect()
    }

    /// Only looks at what is in memory, like `computers`.
    pub fn link(&self, computer: &str) -> Link {
        if computer == HERE {
            return Link::Online;
        }
        self.team.one(computer).map_or(Link::Connecting, |near| near.link)
    }

    /// As a sentence. Only looks at what is in memory, like `computers`.
    pub fn older(&self, computer: &str) -> Option<String> {
        self.team.one(computer).as_ref().and_then(older)
    }

    /// Only looks at what is in memory, like `computers`.
    pub fn reach(&self) -> Reach {
        self.team.reach()
    }

    /// For one computer, within ten minutes, while this engine runs. Without internet this takes 10 seconds, and
    /// `only_nearby` says what the invite cannot do.
    pub fn invite(&self) -> Reply<String> {
        self.team.change(async |team| team.invite().await)
    }

    pub fn invited(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.invited(invite).await)
    }

    /// A computer can have joined with it a moment ago, and the answer says so.
    pub fn cancel_invite(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.cancel(invite).await)
    }

    /// Returns the name of the computer that made it. Also brings two computers of a team together again that could not
    /// find each other.
    pub fn join(&self, invite: &str) -> Reply<String> {
        self.team.change(async |team| team.join(invite).await)
    }

    /// Also shows them this one, until the answer is dropped or ten minutes are over.
    pub fn look_nearby(&self) -> Reply<Looking> {
        self.team.with(async |team| team.look_nearby().await)
    }

    /// The name that everyone on the network sees meanwhile.
    pub fn nearby_name(&self) -> Reply<String> {
        self.name().map(|name| sync::shown_name(&name))
    }

    /// It stays in the team, and what it sent stays here.
    pub fn disconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.disconnect(computer).await)
    }

    pub fn reconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.reconnect(computer).await)
    }

    /// From the whole team and for good. What it already has cannot be taken back.
    pub fn remove(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.remove(computer).await)
    }

    /// What a connected computer gets of this one: everything, or only some projects (ADR 0055). None until its person
    /// chose, which gets nothing: one that was connected before there was a choice gets everything.
    pub fn sharing(&self, computer: &str) -> Reply<Option<Shared>> {
        let store = self.graph()?.store();
        let sql = "SELECT EXISTS (SELECT 1 FROM share WHERE computer = ?1)";
        let chosen: bool = store.conn.query_row(sql, [computer], |r| r.get(0)).map_err(text)?;
        Ok(chosen.then(|| store.shared_with(computer)))
    }

    /// The other one gets nothing of this one, only as long as it says so. Only looks at what is in memory, like
    /// `computers`.
    pub fn shares_nothing_here(&self, computer: &str) -> bool {
        self.team.one(computer).is_some_and(|near| near.link.online() && near.live.nothing_yet)
    }

    /// Only after a click of the person, also right after connecting. A project that it gets now arrives with its
    /// history. What it has already stays there, also after a project is taken away (ADR 0004).
    pub fn share(&self, computer: &str, shared: &Shared) -> Reply<()> {
        self.graph()?.store().share_with(computer, shared).map_err(text)?;
        self.team.tell();
        Ok(())
    }

    /// The projects of this computer's own sessions to choose from: the id for `share` and the name.
    pub fn own_projects(&self) -> Reply<Vec<(String, String)>> {
        let projects = self.graph()?.store().own_projects().map_err(text)?;
        Ok(projects.into_iter().map(|(id, name)| (id, hide(&name))).collect())
    }

    /// Can take 10 seconds, but asks the agent's program at most every 5 seconds.
    pub fn agent(&self, agent: Agent) -> AgentState {
        let restart = self.agents.keeper.live().values().any(|s| s.agent == agent.name() && !s.can_send);
        match agentmind_messaging::agent(&self.folders.data, agent, restart && agent == Agent::Claude) {
            AgentState::Failed(why) => AgentState::Failed(hide(&why)),
            state => state,
        }
    }

    /// The newest version that its maker published, asked at most every six hours. Can take ten seconds.
    pub fn newest_agent(&self, agent: Agent) -> Option<String> {
        messaging::newest(agent)
    }

    /// Reads the disk and may ask the person's shell.
    pub fn how_to_update(&self, agent: Agent) -> messaging::HowToUpdate {
        messaging::how_to_update(agent)
    }

    /// An older copy than the one that AgentMind runs, as its version and its folder: the terminal may start that one.
    /// Asks the copies, so never on the window's thread.
    pub fn older_copy(&self, agent: Agent) -> Option<(String, String)> {
        let copies = messaging::programs(agent);
        let runs = copies.runs?.version?;
        copies.others.into_iter().find_map(|copy| {
            let version = copy.version.filter(|version| messaging::behind_newest(version, &runs))?;
            Some((version, shown_path(&copy.file.parent()?.to_string_lossy())))
        })
    }

    /// Only after a click of the person. First lets go of `resting`, sessions that AgentMind runs and that wait for
    /// nothing, because no program of the agent may run while it is replaced: Windows refuses that, and a Mac would mix two
    /// versions. Neither where the new version goes into a folder of its own. Can take ten minutes.
    pub fn update_agent(
        &self,
        agent: Agent,
        resting: &[String],
    ) -> Result<messaging::UpdateRan, messaging::UpdateFailed> {
        let failed = |why: String| messaging::UpdateFailed { why, said: String::new(), command: None };
        let beside = matches!(messaging::how_to_update(agent), messaging::HowToUpdate::Beside(_));
        let live = self.agents.keeper.live();
        if !beside && live.values().any(|s| s.agent == agent.name() && s.busy == Some(true)) {
            return Err(failed("Wait until its sessions are done.".into()));
        }
        for session in resting.iter().filter(|_| !beside) {
            self.let_go(session, false).map_err(failed)?;
        }
        let done = messaging::update_agent(agent).map_err(|e| messaging::UpdateFailed {
            why: hide(&e.why),
            said: hide(&e.said),
            command: e.command,
        });
        self.agents.wake();
        done
    }

    /// Only after the person's click, because it changes their settings. `place` is as in `messaging::add_mod`. Returns
    /// when the open sessions have it, or after 15 seconds.
    pub fn add_claude_mod(&self, place: Option<(&Path, &Path)>) -> Reply<()> {
        messaging::add_mod(&self.folders.data, place).map_err(|e| hide(&text(e)))?;
        for _ in 0..10 {
            self.agents.wake();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if !self.agents.keeper.live().values().any(|s| s.agent == Agent::Claude.name() && !s.can_send) {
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

    /// Without it only a stop and a choice of the model wait for the next start of those sessions.
    pub fn renew_claude_mods(&self) {
        let _ = messaging::renew_mods(&self.folders.data);
    }

    pub fn remove_claude_mod(&self) -> Reply<()> {
        let done = messaging::remove_mod(&self.folders.data).map_err(|e| hide(&text(e)));
        self.agents.wake();
        done
    }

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

pub(super) fn outdated(name: &str) -> String {
    format!("{name} has an older AgentMind that cannot show this. Update it there.")
}

pub(super) fn cannot(name: &str) -> String {
    format!("{name} has an older AgentMind that cannot do this from here. Update it there.")
}

/// One before 0.9.0 shows it only to a device that its person calls their own.
pub(super) fn not_shown(near: &Near) -> Option<String> {
    (near.link.online() && near.live.shows != Some(true)).then(|| outdated(&near.peer.name))
}

pub(super) fn too_old(near: &Near) -> Option<String> {
    let old = near.link.online() && !near.live.lists_and_moves;
    old.then(|| format!("{} has an older AgentMind that cannot do this yet. Update it there first.", near.peer.name))
}
